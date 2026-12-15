//! PDA derivation for every account the dev-pool program owns. Seeds
//! mirror the `seeds = [...]` constraints in `programs/dev-pool/src/lib.rs`.

use solana_sdk::pubkey::Pubkey;

/// The devnet program id (`declare_id!` in `programs/dev-pool/src/lib.rs`).
pub fn program_id() -> Pubkey {
    "Eq1f6F7aKvUci5fzQtwXMLCUrV194XeT4ubvdEUXsMg7"
        .parse()
        .expect("hardcoded program id must parse")
}

pub const SPL_TOKEN_PROGRAM_ID: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub const SPL_TOKEN_2022_PROGRAM_ID: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

/// BPF upgradeable loader; owns the program's `ProgramData` account, which
/// `init_config` reads to check the caller is the upgrade authority.
pub fn bpf_loader_upgradeable_id() -> Pubkey {
    "BPFLoaderUpgradeab1e11111111111111111111111"
        .parse()
        .expect("hardcoded loader id must parse")
}

pub fn program_data_pda() -> (Pubkey, u8) {
    Pubkey::find_program_address(&[program_id().as_ref()], &bpf_loader_upgradeable_id())
}

pub fn config_pda() -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"config"], &program_id())
}

pub fn verified_dev_pda(dev: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"verified", dev.as_ref()], &program_id())
}

pub fn dev_pool_pda(mint: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"dev-pool", mint.as_ref()], &program_id())
}

pub fn vault_pda(mint: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"dev-pool-vault", mint.as_ref()], &program_id())
}

/// Token account holding the dev's committed tokens; its token authority
/// is the pool PDA.
pub fn escrow_pda(mint: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"escrow", mint.as_ref()], &program_id())
}

/// An admin-approved ecosystem-share destination (program default or a
/// chapter's `pool_wallet`); see `state::TreasuryRegistration`.
pub fn treasury_registration_pda(treasury: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"treasury", treasury.as_ref()], &program_id())
}

pub fn holder_receipt_pda(dev_pool: &Pubkey, holder: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[b"holder-receipt", dev_pool.as_ref(), holder.as_ref()],
        &program_id(),
    )
}
