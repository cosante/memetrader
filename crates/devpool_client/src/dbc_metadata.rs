//! Meteora DBC's on-chain identity records: `PartnerMetadata` (one per
//! partner fee claimer: the launchpad's name, website and logo) and
//! `VirtualPoolMetadata` (one per pool). Terminals, aggregators and
//! dashboards that read DBC launches find the launchpad's name here
//! instead of showing a bare config address.
//!
//! Layout and accounts follow MeteoraAg/dynamic-bonding-curve
//! (`instructions/partner/ix_create_partner_metadata.rs`,
//! `instructions/creator/ix_create_virtual_pool_metadata.rs`): both are
//! `#[event_cpi]`, so the event authority and the program close the
//! account list. Each record can be created once (`init`).

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;
#[allow(deprecated)]
use solana_sdk::system_program;

use crate::dbc::{dbc_event_authority, dbc_program_id};

/// `sha256("global:create_partner_metadata")[..8]`.
pub const CREATE_PARTNER_METADATA_DISCRIMINATOR: [u8; 8] = [192, 168, 234, 191, 188, 226, 227, 255];
/// `sha256("global:create_virtual_pool_metadata")[..8]`.
pub const CREATE_VIRTUAL_POOL_METADATA_DISCRIMINATOR: [u8; 8] = [45, 97, 187, 103, 254, 109, 124, 134];
/// `sha256("account:PartnerMetadata")[..8]`.
pub const PARTNER_METADATA_ACCOUNT_DISCRIMINATOR: [u8; 8] = [68, 68, 130, 19, 16, 209, 98, 156];
/// `sha256("account:VirtualPoolMetadata")[..8]`.
pub const VIRTUAL_POOL_METADATA_ACCOUNT_DISCRIMINATOR: [u8; 8] = [217, 37, 82, 250, 43, 47, 228, 254];

/// Longest field accepted here, so a record stays small and readable.
pub const MAX_FIELD: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub website: String,
    pub logo: String,
}

impl Identity {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("name is empty".into());
        }
        for (k, v) in [("name", &self.name), ("website", &self.website), ("logo", &self.logo)] {
            if v.len() > MAX_FIELD {
                return Err(format!("{k} is over {MAX_FIELD} bytes"));
            }
            if k != "name" && !v.is_empty() && !v.starts_with("https://") {
                return Err(format!("{k} must be an https:// URL or empty"));
            }
        }
        Ok(())
    }

    /// Borsh: `padding [u8; 96]`, then three `String`s (u32 length + bytes).
    fn encode(&self, discriminator: [u8; 8]) -> Vec<u8> {
        let mut d = discriminator.to_vec();
        d.extend_from_slice(&[0u8; 96]);
        for s in [&self.name, &self.website, &self.logo] {
            d.extend_from_slice(&(s.len() as u32).to_le_bytes());
            d.extend_from_slice(s.as_bytes());
        }
        d
    }

    /// Reads a `PartnerMetadata` or `VirtualPoolMetadata` account:
    /// discriminator, a 32-byte key, 96 bytes padding, three strings.
    pub fn decode(data: &[u8]) -> Option<(Pubkey, Self)> {
        let disc: [u8; 8] = data.get(..8)?.try_into().ok()?;
        if disc != PARTNER_METADATA_ACCOUNT_DISCRIMINATOR && disc != VIRTUAL_POOL_METADATA_ACCOUNT_DISCRIMINATOR {
            return None;
        }
        let key = Pubkey::new_from_array(data.get(8..40)?.try_into().ok()?);
        let mut off = 40 + 96;
        let mut next = || -> Option<String> {
            let len = u32::from_le_bytes(data.get(off..off + 4)?.try_into().ok()?) as usize;
            let s = std::str::from_utf8(data.get(off + 4..off + 4 + len)?).ok()?.to_string();
            off += 4 + len;
            Some(s)
        };
        Some((key, Identity { name: next()?, website: next()?, logo: next()? }))
    }
}

pub fn partner_metadata_pda(fee_claimer: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"partner_metadata", fee_claimer.as_ref()], &dbc_program_id())
}

pub fn virtual_pool_metadata_pda(pool: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"virtual_pool_metadata", pool.as_ref()], &dbc_program_id())
}

/// The launchpad's identity, keyed by the partner config's fee claimer
/// (who must sign: at mainnet the Superteam chapter account).
pub fn build_create_partner_metadata(payer: &Pubkey, fee_claimer: &Pubkey, id: &Identity) -> Instruction {
    Instruction {
        program_id: dbc_program_id(),
        accounts: vec![
            AccountMeta::new(partner_metadata_pda(fee_claimer).0, false),
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(*fee_claimer, true),
            AccountMeta::new_readonly(system_program::id(), false),
            AccountMeta::new_readonly(dbc_event_authority(), false),
            AccountMeta::new_readonly(dbc_program_id(), false),
        ],
        data: id.encode(CREATE_PARTNER_METADATA_DISCRIMINATOR),
    }
}

/// One launch's identity on its DBC pool; the pool creator signs. After
/// a Parabolic lock the creator role belongs to the dev pool's creator
/// PDA, so this is written before `lock_launch`.
pub fn build_create_virtual_pool_metadata(
    payer: &Pubkey,
    creator: &Pubkey,
    pool: &Pubkey,
    id: &Identity,
) -> Instruction {
    Instruction {
        program_id: dbc_program_id(),
        accounts: vec![
            AccountMeta::new_readonly(*pool, false),
            AccountMeta::new(virtual_pool_metadata_pda(pool).0, false),
            AccountMeta::new_readonly(*creator, true),
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(system_program::id(), false),
            AccountMeta::new_readonly(dbc_event_authority(), false),
            AccountMeta::new_readonly(dbc_program_id(), false),
        ],
        data: id.encode(CREATE_VIRTUAL_POOL_METADATA_DISCRIMINATOR),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn disc(s: &str) -> [u8; 8] {
        Sha256::digest(s.as_bytes())[..8].try_into().unwrap()
    }

    #[test]
    fn discriminators_match_anchor() {
        assert_eq!(disc("global:create_partner_metadata"), CREATE_PARTNER_METADATA_DISCRIMINATOR);
        assert_eq!(disc("global:create_virtual_pool_metadata"), CREATE_VIRTUAL_POOL_METADATA_DISCRIMINATOR);
        assert_eq!(disc("account:PartnerMetadata"), PARTNER_METADATA_ACCOUNT_DISCRIMINATOR);
        assert_eq!(disc("account:VirtualPoolMetadata"), VIRTUAL_POOL_METADATA_ACCOUNT_DISCRIMINATOR);
    }

    #[test]
    fn encode_then_decode_round_trips() {
        let id = Identity { name: "Parabolic".into(), website: String::new(), logo: String::new() };
        let claimer = Pubkey::new_unique();
        let ix = id.encode(CREATE_PARTNER_METADATA_DISCRIMINATOR);
        let mut account = PARTNER_METADATA_ACCOUNT_DISCRIMINATOR.to_vec();
        account.extend_from_slice(claimer.as_ref());
        account.extend_from_slice(&ix[8..]);
        assert_eq!(Identity::decode(&account), Some((claimer, id)));
    }

    #[test]
    fn rejects_bad_fields() {
        let bad = Identity { name: "x".into(), website: "javascript:alert(1)".into(), logo: String::new() };
        assert!(bad.validate().is_err());
        let empty = Identity { name: " ".into(), website: String::new(), logo: String::new() };
        assert!(empty.validate().is_err());
    }
}
