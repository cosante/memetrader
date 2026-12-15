//! Pure decisions: from decoded chain state to the actions a tick takes.
//! No I/O here, so every rule is checked on the host.

use devpool_client::damm_v2::DammPoolView;
use devpool_client::dbc::DbcPoolView;
use devpool_client::{DevPoolAccount, MilestonePlanAccount};
use solana_sdk::pubkey::Pubkey;

/// Thresholds so the keeper never spends more in fees than it moves.
#[derive(Debug, Clone, Copy)]
pub struct Thresholds {
    /// Sweep the ecosystem share once at least this much is owed.
    pub min_sweep_lamports: u64,
    /// Post a new holder root once at least this much is unallocated.
    pub min_root_lamports: u64,
    /// Harvest Meteora DBC creator fees once at least this much is
    /// claimable (covers the fee plus the WSOL account round trip).
    pub min_harvest_lamports: u64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            min_sweep_lamports: 10_000_000,
            min_root_lamports: 1_000_000,
            min_harvest_lamports: 5_000_000,
        }
    }
}

/// One pool as the keeper sees it in a tick.
#[derive(Debug, Clone)]
pub struct PoolView {
    pub pool: DevPoolAccount,
    pub vault_lamports: u64,
    /// The attached DBC pool and the mint's token program, when attached.
    pub dbc: Option<(DbcPoolView, Pubkey)>,
    /// Graduated launches: DAMM v2 positions whose NFT the creator PDA
    /// holds. Filled only when the DBC pool is migrated.
    pub damm_positions: Vec<DammTarget>,
    /// Whether the DAMM harvest cadence for this pool has elapsed (kept by
    /// the keeper: DAMM only settles pending fees on position updates, so
    /// there is no on-chain amount to threshold on).
    pub damm_due: bool,
    /// Lamports sitting in the pump.fun creator-vault PDA for this
    /// launch's own `dbc-creator` PDA identity, fetched only when no DBC
    /// pool is attached and the launch is locked (`dbc` is `None` and
    /// `pool.committed_lock_amount > 0`) — a locked launch with no DBC
    /// pool is a `pad=pump_fun` one. A raw lamport balance, not a decoded
    /// fee field (pump.fun's creator-vault has no backing account
    /// struct), so it is a slight overestimate of what a harvest actually
    /// pays out (it includes the account's own rent-exempt reserve); fine
    /// as a crank-worth-it threshold, same role `dbc.creator_quote_fee`
    /// plays for the DBC path.
    pub pump_vault_lamports: Option<u64>,
    /// The pool's proof-of-shipping plan, when the dev set one.
    pub milestones: Option<MilestonePlanAccount>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DammTarget {
    pub damm_pool: Pubkey,
    pub pool: DammPoolView,
    pub nft_mint: Pubkey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    SweepEcosystem { owed: u64 },
    SnapshotHolders { unallocated: u64 },
    /// A posted holder root's 24h dispute window passed.
    ActivateRoot,
    HarvestDbc { claimable: u64 },
    HarvestDammV2 { target: DammTarget },
    HarvestPumpFees { claimable: u64 },
    /// The plan's deadline passed with milestones unshipped: credit
    /// holders the gated share (permissionless).
    ExpireMilestones { forfeitable: u64 },
}

/// The gated part of the dev bucket no attested milestone unlocked
/// (mirrors the program's `math::milestone_forfeitable`).
pub fn milestone_forfeitable(total: u64, plan: &MilestonePlanAccount) -> u64 {
    if plan.count == 0 {
        return 0;
    }
    let gated = ((total as u128) * (plan.gated_bps.min(10_000) as u128) / 10_000) as u64;
    let unlocked = ((gated as u128) * (plan.attested().min(plan.count) as u128) / (plan.count as u128)) as u64;
    gated - unlocked
}

pub fn decide(view: &PoolView, t: &Thresholds, now: i64) -> Vec<Action> {
    let p = &view.pool;
    let mut actions = Vec::new();
    // Harvest first: fresh fees land under the current state (dev bucket,
    // or holders if already forfeited) before anything else runs.
    if let Some((dbc, _)) = &view.dbc {
        if dbc.creator_quote_fee >= t.min_harvest_lamports {
            actions.push(Action::HarvestDbc {
                claimable: dbc.creator_quote_fee,
            });
        }
        if dbc.is_migrated && view.damm_due {
            actions.extend(
                view.damm_positions
                    .iter()
                    .cloned()
                    .map(|target| Action::HarvestDammV2 { target }),
            );
        }
    }
    if let Some(claimable) = view.pump_vault_lamports {
        if claimable >= t.min_harvest_lamports {
            actions.push(Action::HarvestPumpFees { claimable });
        }
    }
    let spendable = view.vault_lamports.saturating_sub(p.vault_reserve);
    let owed = p.ecosystem_owed();
    if owed >= t.min_sweep_lamports && spendable > 0 {
        actions.push(Action::SweepEcosystem { owed });
    }
    if let Some(plan) = &view.milestones {
        if !p.forfeited && now > plan.deadline {
            let forfeitable = milestone_forfeitable(p.total_deposited, plan);
            if forfeitable.saturating_sub(plan.credited_to_holders) >= t.min_root_lamports {
                actions.push(Action::ExpireMilestones { forfeitable });
            }
        }
    }
    // The dev's committed tokens sit in the program's escrow, so a dump
    // is the dev's own `exit_lock`: nothing to crank. Once a forfeit is
    // on-chain the holder share is snapshotted.
    // One root at a time: while one waits out its window, posting again
    // would restart the clock, so the next snapshot waits for activation.
    if let Some(at) = p.pending_root_activates_at() {
        if now >= at {
            actions.push(Action::ActivateRoot);
        }
    } else if p.holder_unallocated() >= t.min_root_lamports {
        // Forfeits, expired milestone plans and executed dump reports all
        // credit holders; any credit not yet in a root gets a snapshot.
        actions.push(Action::SnapshotHolders {
            unallocated: p.holder_unallocated(),
        });
    }
    actions
}

/// Off-curve owners are program accounts (bonding curve, AMM vaults, LP
/// lockers), not people, so they are left out of holder snapshots.
pub fn is_person_wallet(owner: &Pubkey) -> bool {
    owner.is_on_curve()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(forfeited: bool) -> DevPoolAccount {
        DevPoolAccount {
            mint: Pubkey::new_unique(),
            dev: Pubkey::new_unique(),
            bump: 0,
            vault_bump: 0,
            vesting_start: 0,
            vesting_duration_secs: 100,
            committed_lock_amount: 1_000,
            allowed_sell_bps: 1_000,
            total_deposited: 0,
            claimed_lamports: 0,
            forfeited,
            forfeited_at: 0,
            holder_pool_lamports: 0,
            holder_pool_total: 0,
            ecosystem_treasury: Pubkey::new_unique(),
            ecosystem_bps: 1_000,
            ecosystem_accrued: 0,
            ecosystem_swept: 0,
            vault_reserve: 890_880,
            escrow: Pubkey::new_unique(),
            holder_root: [0; 32],
            holder_root_total: 0,
            holder_root_seq: 0,
            dbc_pool: Pubkey::default(),
            released_tokens: 0,
            pending_root: [0; 32],
            pending_root_total: 0,
            pending_root_at: 0,
        }
    }

    #[test]
    fn live_pool_below_thresholds_does_nothing() {
        let view = PoolView {
            pool: pool(false),
            vault_lamports: 0,
            dbc: None,
            damm_positions: vec![],
            damm_due: false,
            pump_vault_lamports: None,
            milestones: None,
        };
        assert!(decide(&view, &Thresholds::default(), 0).is_empty());
    }

    #[test]
    fn pump_fees_harvest_respects_the_threshold() {
        let p = pool(false);
        let mut view = PoolView {
            pool: p,
            vault_lamports: 0,
            dbc: None,
            damm_positions: vec![],
            damm_due: false,
            pump_vault_lamports: Some(4_999_999),
            milestones: None,
        };
        assert!(
            decide(&view, &Thresholds::default(), 0).is_empty(),
            "below the min_harvest_lamports threshold"
        );
        view.pump_vault_lamports = Some(5_000_000);
        assert_eq!(
            decide(&view, &Thresholds::default(), 0),
            vec![Action::HarvestPumpFees {
                claimable: 5_000_000
            }]
        );
    }

    #[test]
    fn sweep_and_snapshot_respect_thresholds() {
        let mut p = pool(true);
        p.ecosystem_accrued = 20_000_000;
        p.holder_pool_total = 5_000_000;
        let view = PoolView {
            pool: p,
            vault_lamports: 30_000_000,
            dbc: None,
            damm_positions: vec![],
            damm_due: false,
            pump_vault_lamports: None,
            milestones: None,
        };
        assert_eq!(
            decide(&view, &Thresholds::default(), 0),
            vec![
                Action::SweepEcosystem { owed: 20_000_000 },
                Action::SnapshotHolders {
                    unallocated: 5_000_000
                },
            ]
        );
    }

    #[test]
    fn graduated_pool_harvests_each_position_only_when_due() {
        let p = pool(false);
        let dbc = DbcPoolView {
            creator: Pubkey::new_unique(),
            base_mint: p.mint,
            base_vault: Pubkey::new_unique(),
            quote_vault: Pubkey::new_unique(),
            creator_quote_fee: 0,
            is_migrated: true,
            config: Pubkey::new_unique(),
            quote_reserve: 0,
            sqrt_price: 0,
        };
        let target = DammTarget {
            damm_pool: Pubkey::new_unique(),
            pool: DammPoolView {
                token_a_mint: p.mint,
                token_b_mint: Pubkey::new_unique(),
                token_a_vault: Pubkey::new_unique(),
                token_b_vault: Pubkey::new_unique(),
            },
            nft_mint: Pubkey::new_unique(),
        };
        let mut view = PoolView {
            pool: p,
            vault_lamports: 0,
            dbc: Some((dbc, Pubkey::new_unique())),
            damm_positions: vec![target.clone()],
            damm_due: false,
            pump_vault_lamports: None,
            milestones: None,
        };
        assert!(decide(&view, &Thresholds::default(), 0).is_empty());
        view.damm_due = true;
        assert_eq!(
            decide(&view, &Thresholds::default(), 0),
            vec![Action::HarvestDammV2 { target }]
        );
    }

    #[test]
    fn pending_root_blocks_new_snapshots_until_activated() {
        let mut p = pool(true);
        p.holder_pool_total = 5_000_000;
        p.pending_root = [7; 32];
        p.pending_root_at = 1_000;
        let view = PoolView {
            pool: p,
            vault_lamports: 0,
            dbc: None,
            damm_positions: vec![],
            damm_due: false,
            pump_vault_lamports: None,
            milestones: None,
        };
        let t = Thresholds::default();
        assert!(decide(&view, &t, 1_000 + 3_600).is_empty());
        assert_eq!(
            decide(&view, &t, 1_000 + DevPoolAccount::HOLDER_ROOT_DELAY_SECS),
            vec![Action::ActivateRoot]
        );
    }

    #[test]
    fn expired_plan_credits_holders_then_snapshots() {
        let mut pool = pool(false);
        pool.total_deposited = 9_000_000_000;
        let plan = MilestonePlanAccount {
            pool: Pubkey::new_unique(),
            gated_bps: 4_000,
            count: 4,
            attested_mask: 0b0001,
            deadline: 100,
            plan_hash: [0; 32],
            evidence: [[0; 32]; 8],
            credited_to_holders: 0,
            bump: 0,
        };
        let mut view = PoolView {
            pool,
            vault_lamports: 10_000_000_000,
            dbc: None,
            damm_positions: Vec::new(),
            damm_due: false,
            pump_vault_lamports: None,
            milestones: Some(plan),
        };
        let t = Thresholds::default();
        assert!(decide(&view, &t, 100).is_empty(), "not before the deadline");
        assert_eq!(
            decide(&view, &t, 101),
            vec![Action::ExpireMilestones { forfeitable: 2_700_000_000 }]
        );
        // Credited on chain: nothing more to expire, the credit is snapshotted.
        view.milestones.as_mut().unwrap().credited_to_holders = 2_700_000_000;
        view.pool.holder_pool_total = 2_700_000_000;
        assert_eq!(
            decide(&view, &t, 101),
            vec![Action::SnapshotHolders { unallocated: 2_700_000_000 }]
        );
    }
}
