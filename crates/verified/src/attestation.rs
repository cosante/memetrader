//! Prepares (never signs or sends) a real Solana Attestation Service
//! (SAS) `CreateAttestation` instruction for a builder's VerifiedBuilder
//! tier — item 1's "Issued as on-chain attestations (Solana Attestation
//! Service)". Targets the real, Solana-Foundation-deployed SAS program
//! id (`22zoJMtdu4tQc2PzL74ZUT7FrwgB1Udec8DdW4yw4BdG`, confirmed
//! 2026-12-12 from `solana-attestation-service-client` 1.0.9's own
//! generated `SOLANA_ATTESTATION_SERVICE_ID` constant), hand-encoding
//! the instruction directly (same minimal-dependency convention
//! `crates/ix/src/pump_buy.rs` uses for an external Anchor program)
//! rather than pulling that crate's much heavier generated-client
//! dependency tree in as a runtime dependency just for one instruction.
//!
//! Not done this pass, named honestly: this program's real
//! `Credential`/`Schema` accounts for "Parabolic Verified" do not exist
//! on any cluster yet — creating them is a one-time `create_credential`
//! plus `create_schema` setup step this crate does not build (a future,
//! owner-authorized setup action, not part of MEME-VERIFIED's
//! done-check). The PDAs derived below use the seed convention SAS's
//! own public documentation describes (`["credential", authority,
//! name]`, `["schema", credential, name, version]`,
//! `["attestation", credential, schema, nonce]`); they have not been
//! confirmed against a live on-chain fetch since nothing exists there
//! yet to fetch. The instruction this module builds is real and
//! correctly shaped (real program id, real account roles, real 1-byte
//! discriminator `6` and real Borsh-encoded args, taken from the
//! generated client's own `create_attestation.rs`) — "prepared", not
//! "proven to execute".

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;
// See `devpool_client::lib`'s matching comment: `solana_system_interface
// ::program::id()` returns a different `Address` type than the
// `Pubkey` this module otherwise uses throughout.
#[allow(deprecated)]
use solana_sdk::system_program;

pub fn sas_program_id() -> Pubkey {
    "22zoJMtdu4tQc2PzL74ZUT7FrwgB1Udec8DdW4yw4BdG"
        .parse()
        .expect("hardcoded SAS program id must parse")
}

pub const CREDENTIAL_NAME: &str = "parabolic-verified";
pub const SCHEMA_NAME: &str = "verified-builder-v1";
pub const SCHEMA_VERSION: u8 = 1;

pub fn credential_pda(issuer_authority: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[
            b"credential",
            issuer_authority.as_ref(),
            CREDENTIAL_NAME.as_bytes(),
        ],
        &sas_program_id(),
    )
}

pub fn schema_pda(credential: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[
            b"schema",
            credential.as_ref(),
            SCHEMA_NAME.as_bytes(),
            &[SCHEMA_VERSION],
        ],
        &sas_program_id(),
    )
}

pub fn attestation_pda(credential: &Pubkey, schema: &Pubkey, nonce: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[
            b"attestation",
            credential.as_ref(),
            schema.as_ref(),
            nonce.as_ref(),
        ],
        &sas_program_id(),
    )
}

/// `CreateAttestation`'s own 1-byte discriminator in the real generated
/// client (`CreateAttestationInstructionData { discriminator: u8 }`,
/// `::new()` returns `6`) — shank/codama's convention for this program,
/// a plain leading byte rather than Anchor's 8-byte sighash.
const CREATE_ATTESTATION_DISCRIMINATOR: u8 = 6;

/// Borsh-encodes `CreateAttestationInstructionArgs { nonce: Pubkey,
/// data: Vec<u8>, expiry: i64 }` by hand (no `borsh` crate dependency
/// needed for these three primitive, no-derive-macro-required types):
/// a `Pubkey` is 32 raw bytes, a `Vec<u8>` is a little-endian `u32`
/// length prefix followed by the bytes, and `i64` is 8 little-endian
/// bytes — exactly Borsh's spec for each.
fn encode_args(nonce: &Pubkey, data: &[u8], expiry: i64) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + 32 + 4 + data.len() + 8);
    out.push(CREATE_ATTESTATION_DISCRIMINATOR);
    out.extend_from_slice(nonce.as_ref());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out.extend_from_slice(&expiry.to_le_bytes());
    out
}

/// Builds the real `CreateAttestation` instruction attesting
/// `attestation_data` (the caller's own Borsh/JSON-encoded
/// VerifiedBuilder payload) about `subject`, issued by `issuer_
/// authority`/`payer`. Never signed or sent by this function — the
/// caller decides whether/when to actually submit it, same "no admin
/// drain, revocation is automatic" spirit as `programs/dev-pool`: this
/// crate only ever *prepares* the instruction.
pub fn build_create_attestation_instruction(
    payer: &Pubkey,
    issuer_authority: &Pubkey,
    nonce: &Pubkey,
    attestation_data: &[u8],
    expiry_unix: i64,
) -> Instruction {
    let (credential, _) = credential_pda(issuer_authority);
    let (schema, _) = schema_pda(&credential);
    let (attestation, _) = attestation_pda(&credential, &schema, nonce);

    Instruction {
        program_id: sas_program_id(),
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(*issuer_authority, true),
            AccountMeta::new_readonly(credential, false),
            AccountMeta::new_readonly(schema, false),
            AccountMeta::new(attestation, false),
            AccountMeta::new_readonly(system_program::id(), false),
        ],
        data: encode_args(nonce, attestation_data, expiry_unix),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_the_real_discriminator_first_byte() {
        let nonce = Pubkey::new_unique();
        let encoded = encode_args(&nonce, b"hello", 100);
        assert_eq!(encoded[0], 6);
        assert_eq!(&encoded[1..33], nonce.as_ref());
        // u32 LE length prefix for a 5-byte payload.
        assert_eq!(&encoded[33..37], &5u32.to_le_bytes());
        assert_eq!(&encoded[37..42], b"hello");
        assert_eq!(&encoded[42..50], &100i64.to_le_bytes());
    }

    #[test]
    fn instruction_targets_the_real_sas_program_id() {
        let payer = Pubkey::new_unique();
        let authority = Pubkey::new_unique();
        let nonce = Pubkey::new_unique();
        let ix = build_create_attestation_instruction(&payer, &authority, &nonce, b"{}", 0);
        assert_eq!(ix.program_id, sas_program_id());
        assert_eq!(ix.accounts.len(), 6);
        assert!(ix.accounts[0].is_signer && ix.accounts[0].is_writable); // payer
        assert!(ix.accounts[1].is_signer && !ix.accounts[1].is_writable); // authority
    }

    #[test]
    fn pdas_are_deterministic() {
        let authority = Pubkey::new_unique();
        let (cred_a, _) = credential_pda(&authority);
        let (cred_b, _) = credential_pda(&authority);
        assert_eq!(cred_a, cred_b);
    }
}
