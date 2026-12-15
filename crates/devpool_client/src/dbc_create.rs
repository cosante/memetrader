//! "Create the coin": Meteora DBC `initialize_virtual_pool_with_spl_token`
//! on a partner config, plus the dev's first buy (`swap`, exact in, SOL
//! quote), as one dev-signed instruction list. The coin is then locked
//! with `launch::build_lock_launch`, which hands the creator role to the
//! `dbc-creator` PDA (DBC's `creator` must sign the create, and a PDA
//! cannot sign a top-level transaction, so the hand-over is a second step).
//!
//! Meteora's program is called as deployed; layouts are hand-encoded from
//! its account contexts (see ADR 0001). Accounts in context order, then
//! the `#[event_cpi]` pair (event authority, program).

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;
#[allow(deprecated)]
use solana_sdk::{system_instruction, system_program};

use crate::dbc::{
    associated_token_address, create_ata_idempotent, dbc_event_authority, dbc_pool_authority,
    dbc_program_id, NATIVE_MINT,
};
use crate::pda::SPL_TOKEN_PROGRAM_ID;

pub const INITIALIZE_VIRTUAL_POOL_WITH_SPL_TOKEN_DISCRIMINATOR: [u8; 8] =
    [140, 85, 215, 176, 102, 54, 104, 79];
pub const SWAP_DISCRIMINATOR: [u8; 8] = [248, 198, 158, 145, 225, 117, 135, 200];
pub const SWAP2_DISCRIMINATOR: [u8; 8] = [65, 75, 63, 76, 235, 91, 91, 136];
/// DBC `SwapMode::PartialFill`: fills up to the graduation price and
/// leaves the rest of the input with the buyer.
const SWAP_MODE_PARTIAL_FILL: u8 = 1;
pub const METADATA_PROGRAM_ID: &str = "metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s";

/// Metaplex limits (`MAX_NAME_LENGTH`, `MAX_SYMBOL_LENGTH`, `MAX_URI_LENGTH`).
pub const MAX_NAME_LEN: usize = 32;
pub const MAX_SYMBOL_LEN: usize = 10;
pub const MAX_URI_LEN: usize = 200;

pub const POOL_CONFIG_DISCRIMINATOR: [u8; 8] = [26, 108, 14, 123, 116, 230, 129, 43];
pub const POOL_CONFIG_LEN: usize = 8 + 1040;
const CFG_OFF_QUOTE_MINT: usize = 8;
const CFG_OFF_FEE_CLAIMER: usize = 40;
const CFG_OFF_COLLECT_FEE_MODE: usize = 232;
const CFG_OFF_MIGRATION_OPTION: usize = 233;
const CFG_OFF_TOKEN_DECIMAL: usize = 235;
const CFG_OFF_TOKEN_TYPE: usize = 237;
const CFG_OFF_CREATOR_FEE_PCT: usize = 245;
const CFG_OFF_MIGRATION_QUOTE_THRESHOLD: usize = 264;

/// DBC `MigrationOption::DammV2`; `MeteoraDamm` (0) is refused for new pools.
pub const MIGRATION_DAMM_V2: u8 = 1;
/// DBC `CollectFeeMode::QuoteToken`: every trading fee is taken in SOL.
pub const COLLECT_FEE_QUOTE: u8 = 0;
/// DBC `TokenType::SplToken`.
pub const TOKEN_TYPE_SPL: u8 = 0;

fn key(s: &str) -> Pubkey {
    s.parse().expect("static program id")
}

pub fn metadata_program_id() -> Pubkey {
    key(METADATA_PROGRAM_ID)
}

pub fn mint_metadata_pda(mint: &Pubkey) -> Pubkey {
    let mpl = metadata_program_id();
    Pubkey::find_program_address(&[b"metadata", mpl.as_ref(), mint.as_ref()], &mpl).0
}

/// DBC pool PDA: `["pool", config, max(base, quote), min(base, quote)]`.
pub fn dbc_pool_pda(config: &Pubkey, base_mint: &Pubkey, quote_mint: &Pubkey) -> Pubkey {
    let (hi, lo) = if base_mint > quote_mint {
        (base_mint, quote_mint)
    } else {
        (quote_mint, base_mint)
    };
    Pubkey::find_program_address(
        &[b"pool", config.as_ref(), hi.as_ref(), lo.as_ref()],
        &dbc_program_id(),
    )
    .0
}

pub fn dbc_vault_pda(mint: &Pubkey, pool: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[b"token_vault", mint.as_ref(), pool.as_ref()],
        &dbc_program_id(),
    )
    .0
}

/// The fields of a DBC `PoolConfig` the create step depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DbcConfigView {
    pub quote_mint: Pubkey,
    pub fee_claimer: Pubkey,
    pub collect_fee_mode: u8,
    pub migration_option: u8,
    pub token_decimal: u8,
    pub token_type: u8,
    /// Share of the trading fee that goes to the pool creator, in percent.
    pub creator_trading_fee_pct: u8,
    /// SOL (lamports) the curve raises before graduation.
    pub migration_quote_threshold: u64,
}

impl DbcConfigView {
    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() < POOL_CONFIG_LEN || data[..8] != POOL_CONFIG_DISCRIMINATOR {
            return None;
        }
        let k = |o: usize| Pubkey::try_from(&data[o..o + 32]).ok();
        Some(Self {
            quote_mint: k(CFG_OFF_QUOTE_MINT)?,
            fee_claimer: k(CFG_OFF_FEE_CLAIMER)?,
            collect_fee_mode: data[CFG_OFF_COLLECT_FEE_MODE],
            migration_option: data[CFG_OFF_MIGRATION_OPTION],
            token_decimal: data[CFG_OFF_TOKEN_DECIMAL],
            token_type: data[CFG_OFF_TOKEN_TYPE],
            creator_trading_fee_pct: data[CFG_OFF_CREATOR_FEE_PCT],
            migration_quote_threshold: u64::from_le_bytes(
                data[CFG_OFF_MIGRATION_QUOTE_THRESHOLD..CFG_OFF_MIGRATION_QUOTE_THRESHOLD + 8]
                    .try_into()
                    .ok()?,
            ),
        })
    }

    /// A config a verified launch may use: SOL quote (the creator fee is
    /// harvested as SOL), SPL base (Token-2022 is refused by dev-pool),
    /// graduation to DAMM v2 (the route `harvest_damm_v2_fees` follows),
    /// fees taken in SOL and a creator share above zero (otherwise the
    /// dev has nothing to vest and holders nothing to inherit).
    pub fn check_launchable(&self) -> Result<(), CreateError> {
        if self.quote_mint != key(NATIVE_MINT) {
            return Err(CreateError::QuoteNotSol);
        }
        if self.collect_fee_mode != COLLECT_FEE_QUOTE {
            return Err(CreateError::FeesNotInSol);
        }
        if self.creator_trading_fee_pct == 0 {
            return Err(CreateError::NoCreatorFee);
        }
        if self.token_type != TOKEN_TYPE_SPL {
            return Err(CreateError::NotSplToken);
        }
        if self.migration_option != MIGRATION_DAMM_V2 {
            return Err(CreateError::NotDammV2);
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CreateError {
    #[error("name must be 1..={MAX_NAME_LEN} bytes")]
    BadName,
    #[error("symbol must be 1..={MAX_SYMBOL_LEN} bytes")]
    BadSymbol,
    #[error("uri must be at most {MAX_URI_LEN} bytes")]
    BadUri,
    #[error("the DBC config's quote mint is not SOL")]
    QuoteNotSol,
    #[error("the DBC config does not create SPL Token mints")]
    NotSplToken,
    #[error("the DBC config does not graduate to DAMM v2")]
    NotDammV2,
    #[error("the DBC config takes fees in the traded token, not SOL")]
    FeesNotInSol,
    #[error("the DBC config gives the creator no share of trading fees")]
    NoCreatorFee,
}

/// Coin metadata, written by DBC into a Metaplex metadata account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoinMeta {
    pub name: String,
    pub symbol: String,
    pub uri: String,
}

impl CoinMeta {
    pub fn validate(&self) -> Result<(), CreateError> {
        if self.name.is_empty() || self.name.len() > MAX_NAME_LEN {
            return Err(CreateError::BadName);
        }
        if self.symbol.is_empty() || self.symbol.len() > MAX_SYMBOL_LEN {
            return Err(CreateError::BadSymbol);
        }
        if self.uri.len() > MAX_URI_LEN {
            return Err(CreateError::BadUri);
        }
        Ok(())
    }

    /// Borsh `InitializePoolParameters { name, symbol, uri }`.
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.name.len() + self.symbol.len() + self.uri.len());
        for s in [&self.name, &self.symbol, &self.uri] {
            out.extend_from_slice(&(s.len() as u32).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
        }
        out
    }
}

/// DBC `initialize_virtual_pool_with_spl_token`. `base_mint` is a fresh
/// keypair that must co-sign; `creator` is the dev (handed to the PDA by
/// the lock step); `payer` funds rent and the partner's creation fee.
pub fn build_initialize_virtual_pool(
    config: &Pubkey,
    creator: &Pubkey,
    payer: &Pubkey,
    base_mint: &Pubkey,
    meta: &CoinMeta,
) -> Result<Instruction, CreateError> {
    meta.validate()?;
    let quote = key(NATIVE_MINT);
    let spl = key(SPL_TOKEN_PROGRAM_ID);
    let pool = dbc_pool_pda(config, base_mint, &quote);
    let mut data = INITIALIZE_VIRTUAL_POOL_WITH_SPL_TOKEN_DISCRIMINATOR.to_vec();
    data.extend(meta.encode());
    Ok(Instruction {
        program_id: dbc_program_id(),
        accounts: vec![
            AccountMeta::new_readonly(*config, false),
            AccountMeta::new_readonly(dbc_pool_authority(), false),
            AccountMeta::new_readonly(*creator, true),
            AccountMeta::new(*base_mint, true),
            AccountMeta::new_readonly(quote, false),
            AccountMeta::new(pool, false),
            AccountMeta::new(dbc_vault_pda(base_mint, &pool), false),
            AccountMeta::new(dbc_vault_pda(&quote, &pool), false),
            AccountMeta::new(mint_metadata_pda(base_mint), false),
            AccountMeta::new_readonly(metadata_program_id(), false),
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(spl, false),
            AccountMeta::new_readonly(spl, false),
            AccountMeta::new_readonly(system_program::id(), false),
            AccountMeta::new_readonly(dbc_event_authority(), false),
            AccountMeta::new_readonly(dbc_program_id(), false),
        ],
        data,
    })
}

/// DBC `swap` (exact in), SOL -> base, no referral (the optional account
/// is passed as the program id, Anchor's `None`). `in_create_tx`: this is
/// the dev's buy in the pool-creation transaction; the instructions sysvar
/// is passed so a config with `enable_first_swap_with_min_fee` charges it
/// the floor fee instead of the anti-sniper fee.
pub fn build_buy(
    config: &Pubkey,
    buyer: &Pubkey,
    base_mint: &Pubkey,
    lamports_in: u64,
    min_tokens_out: u64,
    in_create_tx: bool,
) -> Instruction {
    let quote = key(NATIVE_MINT);
    let spl = key(SPL_TOKEN_PROGRAM_ID);
    let pool = dbc_pool_pda(config, base_mint, &quote);
    let mut data = SWAP_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&lamports_in.to_le_bytes());
    data.extend_from_slice(&min_tokens_out.to_le_bytes());
    Instruction {
        program_id: dbc_program_id(),
        accounts: vec![
            AccountMeta::new_readonly(dbc_pool_authority(), false),
            AccountMeta::new_readonly(*config, false),
            AccountMeta::new(pool, false),
            AccountMeta::new(associated_token_address(buyer, &quote, &spl), false),
            AccountMeta::new(associated_token_address(buyer, base_mint, &spl), false),
            AccountMeta::new(dbc_vault_pda(base_mint, &pool), false),
            AccountMeta::new(dbc_vault_pda(&quote, &pool), false),
            AccountMeta::new_readonly(*base_mint, false),
            AccountMeta::new_readonly(quote, false),
            AccountMeta::new_readonly(*buyer, true),
            AccountMeta::new_readonly(spl, false),
            AccountMeta::new_readonly(spl, false),
            AccountMeta::new_readonly(dbc_program_id(), false),
            AccountMeta::new_readonly(dbc_event_authority(), false),
            AccountMeta::new_readonly(dbc_program_id(), false),
        ]
        .into_iter()
        .chain(
            in_create_tx
                .then(|| AccountMeta::new_readonly(solana_sdk::sysvar::instructions::id(), false)),
        )
        .collect(),
        data,
    }
}

/// DBC `swap2` in partial-fill mode: the buy that completes the curve.
/// An exact-in buy past the graduation price is refused by DBC; this one
/// fills up to it and refunds the unused SOL.
pub fn build_buy_up_to(
    config: &Pubkey,
    buyer: &Pubkey,
    base_mint: &Pubkey,
    max_lamports_in: u64,
    min_tokens_out: u64,
) -> Instruction {
    let mut ix = build_buy(
        config,
        buyer,
        base_mint,
        max_lamports_in,
        min_tokens_out,
        false,
    );
    ix.data[..8].copy_from_slice(&SWAP2_DISCRIMINATOR);
    ix.data.push(SWAP_MODE_PARTIAL_FILL);
    ix
}

fn sync_native(account: &Pubkey) -> Instruction {
    Instruction {
        program_id: key(SPL_TOKEN_PROGRAM_ID),
        accounts: vec![AccountMeta::new(*account, false)],
        data: vec![17],
    }
}

fn close_account(account: &Pubkey, destination: &Pubkey, owner: &Pubkey) -> Instruction {
    Instruction {
        program_id: key(SPL_TOKEN_PROGRAM_ID),
        accounts: vec![
            AccountMeta::new(*account, false),
            AccountMeta::new(*destination, false),
            AccountMeta::new_readonly(*owner, true),
        ],
        data: vec![9],
    }
}

/// The whole create transaction, signed by the dev and the new mint:
/// create the pool, then (if `first_buy_lamports > 0`) wrap SOL, buy,
/// and close the WSOL account. Returns the DBC pool address with it.
pub fn build_create_launch(
    config: &Pubkey,
    dev: &Pubkey,
    base_mint: &Pubkey,
    meta: &CoinMeta,
    first_buy_lamports: u64,
    min_tokens_out: u64,
) -> Result<(Pubkey, Vec<Instruction>), CreateError> {
    let quote = key(NATIVE_MINT);
    let spl = key(SPL_TOKEN_PROGRAM_ID);
    let pool = dbc_pool_pda(config, base_mint, &quote);
    let mut ixs = vec![build_initialize_virtual_pool(
        config, dev, dev, base_mint, meta,
    )?];
    if first_buy_lamports > 0 {
        let wsol = associated_token_address(dev, &quote, &spl);
        ixs.extend([
            create_ata_idempotent(dev, dev, &quote, &spl),
            create_ata_idempotent(dev, dev, base_mint, &spl),
            system_instruction::transfer(dev, &wsol, first_buy_lamports),
            sync_native(&wsol),
            build_buy(
                config,
                dev,
                base_mint,
                first_buy_lamports,
                min_tokens_out,
                true,
            ),
            close_account(&wsol, dev, dev),
        ]);
    }
    Ok((pool, ixs))
}

/// A buy on the curve after launch: wrap SOL, swap exact-in, unwrap.
pub fn build_buy_tx(
    config: &Pubkey,
    buyer: &Pubkey,
    base_mint: &Pubkey,
    lamports_in: u64,
    min_tokens_out: u64,
) -> Vec<Instruction> {
    let quote = key(NATIVE_MINT);
    let spl = key(SPL_TOKEN_PROGRAM_ID);
    let wsol = associated_token_address(buyer, &quote, &spl);
    vec![
        create_ata_idempotent(buyer, buyer, &quote, &spl),
        create_ata_idempotent(buyer, buyer, base_mint, &spl),
        system_instruction::transfer(buyer, &wsol, lamports_in),
        sync_native(&wsol),
        build_buy(config, buyer, base_mint, lamports_in, min_tokens_out, false),
        close_account(&wsol, buyer, buyer),
    ]
}

/// A sell on the curve: tokens in, SOL out (received as WSOL, unwrapped).
/// DBC reads the direction from the input account's mint, so this is the
/// buy instruction with input and output token accounts swapped.
pub fn build_sell_tx(
    config: &Pubkey,
    seller: &Pubkey,
    base_mint: &Pubkey,
    tokens_in: u64,
    min_lamports_out: u64,
) -> Vec<Instruction> {
    let quote = key(NATIVE_MINT);
    let spl = key(SPL_TOKEN_PROGRAM_ID);
    let wsol = associated_token_address(seller, &quote, &spl);
    let mut swap = build_buy(config, seller, base_mint, tokens_in, min_lamports_out, false);
    swap.accounts.swap(3, 4);
    vec![
        create_ata_idempotent(seller, seller, &quote, &spl),
        swap,
        close_account(&wsol, seller, seller),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn sell_swaps_input_and_output_accounts() {
        let (c, u, m) = (Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique());
        let buy = build_buy_tx(&c, &u, &m, 5, 1);
        let sell = build_sell_tx(&c, &u, &m, 5, 1);
        let (b, s) = (&buy[4], &sell[1]);
        assert_eq!(b.accounts[3].pubkey, s.accounts[4].pubkey);
        assert_eq!(b.accounts[4].pubkey, s.accounts[3].pubkey);
        assert_eq!(b.data, s.data);
    }

    fn disc(s: &str) -> [u8; 8] {
        Sha256::digest(s.as_bytes())[..8].try_into().unwrap()
    }

    #[test]
    fn discriminators_match_anchor_hashes() {
        assert_eq!(
            INITIALIZE_VIRTUAL_POOL_WITH_SPL_TOKEN_DISCRIMINATOR,
            disc("global:initialize_virtual_pool_with_spl_token")
        );
        assert_eq!(SWAP_DISCRIMINATOR, disc("global:swap"));
        assert_eq!(SWAP2_DISCRIMINATOR, disc("global:swap2"));
        assert_eq!(POOL_CONFIG_DISCRIMINATOR, disc("account:PoolConfig"));
    }

    fn meta() -> CoinMeta {
        CoinMeta {
            name: "Parabolic Test".into(),
            symbol: "PRBL".into(),
            uri: "https://example.org/m.json".into(),
        }
    }

    #[test]
    fn create_signs_with_dev_and_mint_and_buys_after() {
        let (cfg, dev, mint) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let (pool, ixs) = build_create_launch(&cfg, &dev, &mint, &meta(), 100_000_000, 1).unwrap();
        assert_eq!(ixs.len(), 7);
        let init = &ixs[0];
        assert_eq!(init.accounts.len(), 16);
        assert!(init.accounts[2].is_signer && init.accounts[3].is_signer);
        assert_eq!(init.accounts[5].pubkey, pool);
        assert_eq!(&init.data[8..12], &14u32.to_le_bytes());
        let buy = &ixs[5];
        assert_eq!(buy.data[..8], SWAP_DISCRIMINATOR);
        assert_eq!(buy.accounts[2].pubkey, pool);
        let (_, no_buy) = build_create_launch(&cfg, &dev, &mint, &meta(), 0, 0).unwrap();
        assert_eq!(no_buy.len(), 1);
    }

    #[test]
    fn longest_create_and_buy_fits_one_packet() {
        use solana_sdk::hash::Hash;
        use solana_sdk::message::Message;
        use solana_sdk::transaction::Transaction;
        let (cfg, dev, mint) = (
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
        );
        let long = CoinMeta {
            name: "n".repeat(MAX_NAME_LEN),
            symbol: "s".repeat(MAX_SYMBOL_LEN),
            uri: "u".repeat(MAX_URI_LEN),
        };
        let (_, ixs) = build_create_launch(&cfg, &dev, &mint, &long, 1, 1).unwrap();
        let tx = Transaction::new_unsigned(Message::new_with_blockhash(
            &ixs,
            Some(&dev),
            &Hash::default(),
        ));
        let size =
            tx.message_data().len() + 1 + 64 * tx.message.header.num_required_signatures as usize;
        assert!(size <= 1232, "create tx is {size} bytes");
    }

    #[test]
    fn bad_metadata_is_refused() {
        let long = CoinMeta {
            symbol: "WAYTOOLONGSYM".into(),
            ..meta()
        };
        let k = Pubkey::new_unique();
        assert_eq!(
            build_initialize_virtual_pool(&k, &k, &k, &k, &long).unwrap_err(),
            CreateError::BadSymbol
        );
    }

    #[test]
    fn config_checks_refuse_non_sol_quote() {
        let mut data = vec![0u8; POOL_CONFIG_LEN];
        data[..8].copy_from_slice(&POOL_CONFIG_DISCRIMINATOR);
        data[CFG_OFF_QUOTE_MINT..CFG_OFF_QUOTE_MINT + 32]
            .copy_from_slice(key(NATIVE_MINT).as_ref());
        data[CFG_OFF_MIGRATION_OPTION] = MIGRATION_DAMM_V2;
        let v = DbcConfigView::decode(&data).unwrap();
        assert_eq!(v.check_launchable(), Err(CreateError::NoCreatorFee));
        data[CFG_OFF_CREATOR_FEE_PCT] = 50;
        let v = DbcConfigView::decode(&data).unwrap();
        assert_eq!(v.check_launchable(), Ok(()));
        data[CFG_OFF_COLLECT_FEE_MODE] = 1;
        let v = DbcConfigView::decode(&data).unwrap();
        assert_eq!(v.check_launchable(), Err(CreateError::FeesNotInSol));
        data[CFG_OFF_COLLECT_FEE_MODE] = 0;
        data[CFG_OFF_QUOTE_MINT] ^= 1;
        let v = DbcConfigView::decode(&data).unwrap();
        assert_eq!(v.check_launchable(), Err(CreateError::QuoteNotSol));
    }
}
