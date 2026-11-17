//! Composes compute-budget + ATA + venue instructions (+ an optional
//! memo) into one unsigned [`BuiltTx`], in a fixed, tested order:
//! compute budget first, then ATA create-idempotent, then the venue's
//! own trade instructions, then an optional memo last.

use solana_sdk::hash::Hash;
use solana_sdk::instruction::Instruction;
use solana_sdk::message::Message;
use solana_sdk::pubkey::Pubkey;

use crate::budget::{self, PriorityFeePlan};

/// One account appearing in a built transaction, with a short,
/// human/agent-readable reason it is there — `tests/no_hidden_fee_sink.rs`
/// asserts every account in a composed [`BuiltTx`] has one of these, so a
/// future venue module that forgets to explain a fee-sink account fails a
/// test, not a real send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRole {
    pub pubkey: Pubkey,
    pub role: &'static str,
}

impl AccountRole {
    pub fn new(pubkey: Pubkey, role: &'static str) -> Self {
        Self { pubkey, role }
    }
}

/// A venue builder's output: the instruction(s) it needs, plus an
/// explanation for every account they reference.
#[derive(Debug, Clone, Default)]
pub struct IxBundle {
    pub instructions: Vec<Instruction>,
    pub accounts_explained: Vec<AccountRole>,
}

impl IxBundle {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn extend(&mut self, other: IxBundle) {
        self.instructions.extend(other.instructions);
        self.accounts_explained.extend(other.accounts_explained);
    }

    /// `true` iff every account referenced by `self.instructions` also
    /// appears (at least once) in `self.accounts_explained` — the
    /// invariant `tests/no_hidden_fee_sink.rs` checks on the final
    /// composed [`BuiltTx`].
    pub fn every_account_is_explained(&self) -> bool {
        self.instructions.iter().all(|ix| {
            ix.accounts
                .iter()
                .all(|a| self.accounts_explained.iter().any(|r| r.pubkey == a.pubkey))
                && self
                    .accounts_explained
                    .iter()
                    .any(|r| r.pubkey == ix.program_id)
        })
    }
}

/// An unsigned transaction: a fee payer plus an ordered instruction list,
/// ready to be compiled against a recent blockhash and handed to
/// `signer::protocol::SignRequest` by whatever crate owns the actual
/// signing step. `ix` never signs this itself.
#[derive(Debug, Clone)]
pub struct BuiltTx {
    pub payer: Pubkey,
    pub instructions: Vec<Instruction>,
    pub accounts_explained: Vec<AccountRole>,
}

impl BuiltTx {
    /// Distinct, base58-encoded program ids this transaction references,
    /// in first-seen order — exactly the shape `signer::protocol::
    /// SignRequest::referenced_programs` expects, without this crate
    /// depending on `signer` to say so.
    pub fn referenced_programs(&self) -> Vec<String> {
        let mut seen = Vec::new();
        for ix in &self.instructions {
            let id = ix.program_id.to_string();
            if !seen.contains(&id) {
                seen.push(id);
            }
        }
        seen
    }

    /// Compiles this transaction's instructions into a legacy `Message`
    /// against `recent_blockhash` — a pure, no-I/O step; fetching a real
    /// blockhash (via `rpc::BlockhashCache`) is the caller's job.
    pub fn compile_message(&self, recent_blockhash: Hash) -> Message {
        let mut message = Message::new(&self.instructions, Some(&self.payer));
        message.recent_blockhash = recent_blockhash;
        message
    }

    pub fn every_account_is_explained(&self) -> bool {
        self.instructions.iter().all(|ix| {
            ix.accounts
                .iter()
                .all(|a| self.accounts_explained.iter().any(|r| r.pubkey == a.pubkey))
                && self
                    .accounts_explained
                    .iter()
                    .any(|r| r.pubkey == ix.program_id)
        })
    }
}

/// Composes one [`BuiltTx`]: `[compute budget ixs] + [ata ixs] + [venue
/// ixs] + [optional memo]`, in that fixed order.
pub fn build(
    payer: Pubkey,
    priority_fee: PriorityFeePlan,
    ata_ixs: Vec<Instruction>,
    ata_roles: Vec<AccountRole>,
    venue: IxBundle,
    memo: Option<Instruction>,
    memo_role: Option<AccountRole>,
) -> BuiltTx {
    let mut instructions = budget::build(priority_fee);
    let mut accounts_explained = vec![AccountRole::new(
        compute_budget_program(),
        "Compute budget program",
    )];

    instructions.extend(ata_ixs);
    accounts_explained.extend(ata_roles);

    instructions.extend(venue.instructions);
    accounts_explained.extend(venue.accounts_explained);

    if let Some(memo_ix) = memo {
        instructions.push(memo_ix);
        if let Some(role) = memo_role {
            accounts_explained.push(role);
        }
    }

    BuiltTx {
        payer,
        instructions,
        accounts_explained,
    }
}

fn compute_budget_program() -> Pubkey {
    use std::str::FromStr;
    Pubkey::from_str(crate::ids::COMPUTE_BUDGET_PROGRAM)
        .expect("COMPUTE_BUDGET_PROGRAM is a valid pubkey")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ata;
    use crate::budget::PriorityFeePlan;

    #[test]
    fn budget_instructions_come_first() {
        let payer = Pubkey::new_unique();
        let mint = Pubkey::new_unique();
        let token_program = Pubkey::new_unique();
        let ata_ix = ata::build_create_idempotent(&payer, &payer, &mint, &token_program);
        let venue_ix = Instruction {
            program_id: Pubkey::new_unique(),
            accounts: vec![],
            data: vec![9, 9, 9],
        };
        let built = build(
            payer,
            PriorityFeePlan::capped(100_000, 1_000, 10_000).unwrap(),
            vec![ata_ix.clone()],
            vec![AccountRole::new(ata_ix.accounts[1].pubkey, "ata")],
            IxBundle {
                instructions: vec![venue_ix.clone()],
                accounts_explained: vec![AccountRole::new(venue_ix.program_id, "venue program")],
            },
            None,
            None,
        );

        assert_eq!(built.instructions.len(), 4);
        // discriminator 2 == SetComputeUnitLimit, 3 == SetComputeUnitPrice
        assert_eq!(built.instructions[0].data[0], 2);
        assert_eq!(built.instructions[1].data[0], 3);
        // then ATA create-idempotent (discriminator 1), then the venue ix.
        assert_eq!(built.instructions[2].data, vec![1]);
        assert_eq!(built.instructions[3].data, vec![9, 9, 9]);
    }

    #[test]
    fn ata_instruction_is_the_real_idempotent_variant() {
        let payer = Pubkey::new_unique();
        let mint = Pubkey::new_unique();
        let token_program = Pubkey::new_unique();
        let ata_ix = ata::build_create_idempotent(&payer, &payer, &mint, &token_program);
        // discriminator 1 == CreateIdempotent (0 would be the
        // non-idempotent `Create`, which can fail if the account exists).
        assert_eq!(ata_ix.data, vec![1]);
    }

    #[test]
    fn compile_message_sets_the_requested_blockhash() {
        let payer = Pubkey::new_unique();
        let built = BuiltTx {
            payer,
            instructions: vec![Instruction {
                program_id: Pubkey::new_unique(),
                accounts: vec![],
                data: vec![],
            }],
            accounts_explained: vec![],
        };
        let blockhash = Hash::new_unique();
        let message = built.compile_message(blockhash);
        assert_eq!(message.recent_blockhash, blockhash);
    }

    #[test]
    fn referenced_programs_is_deduplicated_and_in_order() {
        let p1 = Pubkey::new_unique();
        let p2 = Pubkey::new_unique();
        let built = BuiltTx {
            payer: Pubkey::new_unique(),
            instructions: vec![
                Instruction {
                    program_id: p1,
                    accounts: vec![],
                    data: vec![],
                },
                Instruction {
                    program_id: p2,
                    accounts: vec![],
                    data: vec![],
                },
                Instruction {
                    program_id: p1,
                    accounts: vec![],
                    data: vec![],
                },
            ],
            accounts_explained: vec![],
        };
        assert_eq!(
            built.referenced_programs(),
            vec![p1.to_string(), p2.to_string()]
        );
    }
}
