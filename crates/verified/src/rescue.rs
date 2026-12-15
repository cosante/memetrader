//! Rescue flow for holders of a coin that already rugged **outside**
//! Parabolic (owner 2026-12-15, item 4).
//!
//! `claims::check_mint`'s own output stops at "not launched on
//! Parabolic" for a coin like this — real, but a dead end: nothing in
//! this workspace ever gave its holders a path forward. This module
//! gives them one, reusing what already exists instead of inventing a
//! parallel system:
//!
//! 1. [`rug_verdict`]: RugCheck's public report
//!    (`parabolic_venues::rugcheck`) plus the creator wallet's funding
//!    history (`crate::funding_graph`, unchanged) for the outside mint.
//! 2. [`holder_snapshot`]: who holds the outside mint right now, read the
//!    same way [`parabolic_index::ingest`] rebuilds a *tracked* launch's
//!    holders when `getProgramAccounts` is refused — from
//!    pre/postTokenBalances on its own recent transactions
//!    (`parabolic_index::tx::parse_transaction`) — pointed at the
//!    outside mint instead of a Parabolic launch.
//! 3. [`build_relaunch`]: an **unsigned** instruction set — never signed,
//!    never sent by this module — that locks a legitimate team's own
//!    fresh coin the normal way ([`devpool_client::ix::build_initialize_
//!    pool`] / [`devpool_client::launch::build_lock_launch`], exactly as
//!    `parabolic_lock_launch` already does) and airdrops a share of a
//!    named rescue fund to the old coin's real holders, sized by the
//!    same basis-point cap this program already uses for the dump-report
//!    bounty (`devpool_client::MAX_BOUNTY_BPS`, mirroring `programs/
//!    dev-pool/src/math::bps_of`) — and refuses, with a reason, any
//!    wallet [`rugger_linked_set`] ties to the original rugger's funding
//!    family.
//!
//! Nothing here claims an outside coin's dump is proven beyond what
//! RugCheck and the funding graph actually show: a caller who already
//! knows a coin rugged (the usual case — holders show up with that
//! already established) gets this as supporting evidence, not as the
//! only word on it.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use solana_sdk::instruction::Instruction;
use solana_sdk::pubkey::Pubkey;
// Same deprecation this workspace already allows in `crates/devpool_client/
// src/ix.rs`/`guards.rs`: `solana_system_interface` returns a different
// `Address` type than the `Pubkey` used everywhere here.
#[allow(deprecated)]
use solana_sdk::system_instruction;

use crate::funding_graph::{self, ChainSource, FundingGraph, GraphConfig, GraphVerdict};
use devpool_client::launch::LaunchTerms;
use parabolic_venues::rugcheck;

// ---------------------------------------------------------------------
// 1. Rug verdict
// ---------------------------------------------------------------------

/// What RugCheck and the funding graph actually show about an outside
/// mint and its creator — never a guess, never silently "clean" just
/// because one of the two checks had nothing to say.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RescueVerdict {
    pub mint: String,
    /// `None` when RugCheck has no report for this mint, or the request
    /// itself failed — either way, never read as "clean".
    pub rugcheck: Option<rugcheck::Summary>,
    pub rugcheck_danger_names: Vec<String>,
    /// The pump.fun bonding-curve creator, if this mint has one.
    pub creator: Option<String>,
    pub funding: Option<FundingGraph>,
    /// The rugger's own wallet, its funders and their siblings — every
    /// wallet [`build_relaunch`] refuses a seat to.
    pub rugger_linked: Vec<String>,
    /// RugCheck flagged a "danger"-level risk on this mint.
    pub rugcheck_flags_danger: bool,
    /// The funding graph ties the creator to a serial launcher (itself
    /// or a funder/sibling).
    pub funding_flags_serial_launcher: bool,
    pub note: String,
}

/// RugCheck's report plus the creator wallet's funding-graph history for
/// an outside mint. Mainnet, read-only: no signer, no transaction.
pub async fn rug_verdict(
    http: &reqwest::Client,
    src: &funding_graph::HistoryRpc,
    mint: &Pubkey,
    graph_cfg: &GraphConfig,
) -> Result<RescueVerdict> {
    let mint_s = mint.to_string();
    let rugcheck = rugcheck::summary(http, &mint_s).await.unwrap_or(None);
    let rugcheck_danger_names: Vec<String> = rugcheck
        .as_ref()
        .map(|s| s.dangers().map(|r| r.name.clone()).collect())
        .unwrap_or_default();
    let rugcheck_flags_danger = !rugcheck_danger_names.is_empty();

    let creator = funding_graph::pump_creator(&src.archive, mint)
        .await
        .unwrap_or(None);
    let funding = match creator {
        Some(c) => Some(funding_graph::build(src, &c, graph_cfg).await?),
        None => None,
    };
    let rugger_linked: Vec<String> = funding
        .as_ref()
        .map(|f| rugger_linked_set(f).into_iter().collect())
        .unwrap_or_default();
    let funding_flags_serial_launcher = funding
        .as_ref()
        .is_some_and(|f| f.verdict == GraphVerdict::LinkedSerialLauncher);

    let note = match (rugcheck_flags_danger, funding_flags_serial_launcher, &creator) {
        (true, true, _) => "RugCheck flags a danger-level risk and the creator's funding family includes a serial launcher".to_string(),
        (true, false, _) => "RugCheck flags a danger-level risk; the creator's funding family shows no serial launcher".to_string(),
        (false, true, _) => "the creator's funding family includes a serial launcher; RugCheck shows no danger-level risk".to_string(),
        (false, false, Some(_)) => "neither RugCheck nor the funding graph flags this mint or its creator; a human-reported dump is still real evidence this does not see".to_string(),
        (false, false, None) => "no pump.fun bonding-curve creator found for this mint; RugCheck shows no danger-level risk".to_string(),
    };

    Ok(RescueVerdict {
        mint: mint_s,
        rugcheck,
        rugcheck_danger_names,
        creator: creator.map(|c| c.to_string()),
        funding,
        rugger_linked,
        rugcheck_flags_danger,
        funding_flags_serial_launcher,
        note,
    })
}

/// The rugger's own wallet plus every funder and sibling its funding
/// graph names — the set [`build_relaunch`] refuses a seat to.
pub fn rugger_linked_set(graph: &FundingGraph) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    set.insert(graph.wallet.clone());
    for f in &graph.funders {
        set.insert(f.funder.clone());
        for s in &f.siblings {
            set.insert(s.wallet.clone());
        }
    }
    set
}

// ---------------------------------------------------------------------
// 2. Holder snapshot
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HolderBalance {
    pub owner: String,
    pub amount: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HolderSnapshot {
    pub mint: String,
    pub holders: Vec<HolderBalance>,
    pub signatures_scanned: usize,
    pub transactions_read: usize,
    pub truncated: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SnapshotConfig {
    /// Successful signatures of the mint read before stopping; this is a
    /// recent window, never a claim of full history (an old, heavily
    /// traded mint says so in `truncated`).
    pub max_signatures: usize,
    pub max_pages: usize,
}

impl Default for SnapshotConfig {
    fn default() -> Self {
        Self {
            max_signatures: 300,
            max_pages: 6,
        }
    }
}

/// Who holds `mint` right now, read the same way `parabolic_index::
/// ingest` rebuilds a tracked launch's holders when `getProgramAccounts`
/// is refused: every `postTokenBalances` row of the mint's own recent
/// transactions (`parabolic_index::tx::parse_transaction`), taking the
/// highest-slot balance seen per token account, then summed per owner.
/// The two program ids `parse_transaction` also decodes dev-pool/DBC
/// events against are irrelevant here (an outside mint's transactions
/// never contain Parabolic's own program logs); only its
/// `token_balances` field is used.
pub async fn holder_snapshot(
    src: &dyn ChainSource,
    mint: &Pubkey,
    cfg: &SnapshotConfig,
) -> Result<HolderSnapshot> {
    let mint_s = mint.to_string();
    let mut truncated = Vec::new();
    // account -> (slot, owner, amount); keep the highest-slot row.
    let mut per_account: BTreeMap<String, (u64, String, u64)> = BTreeMap::new();
    let mut before: Option<String> = None;
    let mut scanned = 0usize;
    let mut reads = 0usize;
    let unused_program = devpool_client::program_id();

    'paging: for _ in 0..cfg.max_pages {
        let page = src.signatures(mint, before.as_deref()).await?;
        if page.is_empty() {
            break;
        }
        let full = page.len() >= 1000;
        before = page.last().map(|r| r.signature.clone());
        for row in &page {
            if scanned >= cfg.max_signatures {
                break 'paging;
            }
            scanned += 1;
            if row.failed {
                continue;
            }
            let tx = match src.transaction(&row.signature).await {
                Ok(Some(tx)) => tx,
                Ok(None) => continue,
                Err(e) => {
                    truncated.push(format!("unread transaction {}: {e}", row.signature));
                    continue;
                }
            };
            reads += 1;
            let Some(parsed) =
                parabolic_index::tx::parse_transaction(&tx, &unused_program, &unused_program)
            else {
                continue;
            };
            let slot = parsed.slot;
            for b in &parsed.token_balances {
                if b.mint != mint_s {
                    continue;
                }
                per_account
                    .entry(b.account.clone())
                    .and_modify(|e| {
                        if slot >= e.0 {
                            *e = (slot, b.owner.clone(), b.amount);
                        }
                    })
                    .or_insert((slot, b.owner.clone(), b.amount));
            }
        }
        if !full {
            break;
        }
    }
    if scanned >= cfg.max_signatures {
        truncated.push(format!(
            "stopped after {} signatures; this is a recent window, not full history",
            cfg.max_signatures
        ));
    }

    let mut by_owner: BTreeMap<String, u64> = BTreeMap::new();
    for (_, owner, amount) in per_account.values() {
        by_owner
            .entry(owner.clone())
            .and_modify(|v| *v = v.saturating_add(*amount))
            .or_insert(*amount);
    }
    let holders: Vec<HolderBalance> = by_owner
        .into_iter()
        .filter(|(_, amount)| *amount > 0)
        .map(|(owner, amount)| HolderBalance { owner, amount })
        .collect();

    Ok(HolderSnapshot {
        mint: mint_s,
        holders,
        signatures_scanned: scanned,
        transactions_read: reads,
        truncated,
    })
}

// ---------------------------------------------------------------------
// Combined read (what `parabolic_rescue_check` returns)
// ---------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RescueCheck {
    pub mint: String,
    pub verdict: RescueVerdict,
    pub snapshot: HolderSnapshot,
}

pub async fn rescue_check(
    http: &reqwest::Client,
    src: &funding_graph::HistoryRpc,
    mint: &Pubkey,
    graph_cfg: &GraphConfig,
    snapshot_cfg: &SnapshotConfig,
) -> Result<RescueCheck> {
    let verdict = rug_verdict(http, src, mint, graph_cfg).await?;
    let snapshot = holder_snapshot(src, mint, snapshot_cfg).await?;
    Ok(RescueCheck {
        mint: mint.to_string(),
        verdict,
        snapshot,
    })
}

// ---------------------------------------------------------------------
// 3. Relaunch + airdrop builder (unsigned; never sent by this module)
// ---------------------------------------------------------------------

/// Largest share of the named rescue fund an airdrop may use — the same
/// cap and math this program already applies to a confirmed dump
/// report's bounty (`devpool_client::MAX_BOUNTY_BPS`, mirroring
/// `programs/dev-pool/src/math::{MAX_BOUNTY_BPS, bps_of}`): a rescue
/// airdrop is sized like a bounty, not invented from nothing.
pub const MAX_AIRDROP_BPS: u16 = devpool_client::MAX_BOUNTY_BPS;

/// `bps` of `amount`, rounded down. Mirrors `programs/dev-pool/src/
/// math::bps_of` byte for byte (same convention `devpool_keeper::merkle`
/// already uses for mirroring the program's own `merkle.rs`).
pub fn bps_of(amount: u64, bps: u16) -> u64 {
    (u128::from(amount) * u128::from(bps.min(10_000)) / 10_000) as u64
}

/// The lock step of a brand-new, legitimate relaunch: reuses the exact
/// instructions `parabolic_lock_launch` already builds for any verified
/// launch (`devpool_client::launch::build_lock_launch` on Meteora DBC,
/// plain `build_initialize_pool` on pump.fun — pump.fun names this
/// program's PDA as creator at create time, so there is no separate
/// creator transfer to lock). This is not a new on-chain mechanism: it is this
/// program's one real "verified launch" lock, pointed at the team doing
/// the rescuing.
#[derive(Debug, Clone)]
pub struct RelaunchLock {
    pub pad: devpool_client::Pad,
    pub new_dev: Pubkey,
    pub new_mint: Pubkey,
    pub new_dev_token_account: Pubkey,
    /// Required when `pad` is `MeteoraDbc`.
    pub dbc_pool: Option<Pubkey>,
    /// Required when `pad` is `MeteoraDbc`.
    pub dbc_config: Option<Pubkey>,
    pub terms: LaunchTerms,
}

pub fn build_lock_instructions(lock: &RelaunchLock) -> Result<Vec<Instruction>> {
    match lock.pad {
        devpool_client::Pad::MeteoraDbc => {
            let dbc_pool = lock
                .dbc_pool
                .ok_or_else(|| anyhow!("dbc_pool is required for pad=meteora_dbc"))?;
            let dbc_config = lock
                .dbc_config
                .ok_or_else(|| anyhow!("dbc_config is required for pad=meteora_dbc"))?;
            Ok(devpool_client::launch::build_lock_launch(
                &lock.new_dev,
                &lock.new_mint,
                &lock.new_dev_token_account,
                &dbc_pool,
                &dbc_config,
                &lock.terms,
            )?)
        }
        devpool_client::Pad::PumpFun => Ok(vec![devpool_client::build_initialize_pool(
            &lock.new_dev,
            &lock.new_mint,
            &lock.new_dev_token_account,
            lock.terms.vesting_duration_secs,
            lock.terms.allowed_sell_bps,
            &lock.terms.ecosystem_treasury,
        )]),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirdropLine {
    pub holder: String,
    pub balance: u64,
    pub lamports: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefusedParticipant {
    pub wallet: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AirdropPlan {
    pub rescue_fund: String,
    pub rescue_fund_lamports: u64,
    pub airdrop_bps: u16,
    pub airdrop_total_lamports: u64,
    /// Pro-rata by the old coin's balance, largest first.
    pub lines: Vec<AirdropLine>,
    /// Never silently dropped: every excluded holder with its reason.
    pub refused: Vec<RefusedParticipant>,
}

/// Plain `system_program::transfer` instructions from `rescue_fund` to
/// each eligible old-coin holder, pro rata by balance, total capped at
/// `airdrop_bps` (itself capped at [`MAX_AIRDROP_BPS`]) of
/// `rescue_fund_lamports`. A wallet in `rugger_linked` is excluded with a
/// reason, never silently dropped. The on-chain cumulative-merkle holder
/// claim this program uses after a real forfeit
/// (`build_post_holder_root`) is not reused here: that path requires
/// `DevPool.forfeited` or an already-credited `holder_pool_total`, which
/// a *brand-new* relaunch pool has neither of — a plain, auditable
/// transfer list is the honest mechanism for seeding one from outside
/// money, not a workaround dressed up as the merkle path.
pub fn build_airdrop(
    rescue_fund: &Pubkey,
    rescue_fund_lamports: u64,
    airdrop_bps: u16,
    holders: &[HolderBalance],
    rugger_linked: &BTreeSet<String>,
    min_balance: u64,
) -> (AirdropPlan, Vec<Instruction>) {
    let bps = airdrop_bps.min(MAX_AIRDROP_BPS);
    let total = bps_of(rescue_fund_lamports, bps);

    let mut eligible: Vec<&HolderBalance> = Vec::new();
    let mut refused = Vec::new();
    for h in holders {
        if h.amount < min_balance {
            continue;
        }
        if rugger_linked.contains(&h.owner) {
            refused.push(RefusedParticipant {
                wallet: h.owner.clone(),
                reason: "linked to the rugger's funding family (funder, sibling, or the rugger itself)".into(),
            });
            continue;
        }
        eligible.push(h);
    }
    eligible.sort_by(|a, b| b.amount.cmp(&a.amount).then_with(|| a.owner.cmp(&b.owner)));

    let supply: u128 = eligible.iter().map(|h| u128::from(h.amount)).sum();
    let mut lines = Vec::new();
    let mut ixs = Vec::new();
    for h in &eligible {
        if supply == 0 {
            break;
        }
        let lamports = (u128::from(total) * u128::from(h.amount) / supply) as u64;
        if lamports == 0 {
            continue;
        }
        let Ok(to) = h.owner.parse::<Pubkey>() else {
            refused.push(RefusedParticipant {
                wallet: h.owner.clone(),
                reason: "owner is not a valid Solana address".into(),
            });
            continue;
        };
        ixs.push(system_instruction::transfer(rescue_fund, &to, lamports));
        lines.push(AirdropLine {
            holder: h.owner.clone(),
            balance: h.amount,
            lamports,
        });
    }

    let plan = AirdropPlan {
        rescue_fund: rescue_fund.to_string(),
        rescue_fund_lamports,
        airdrop_bps: bps,
        airdrop_total_lamports: total,
        lines,
        refused,
    };
    (plan, ixs)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelaunchBuild {
    pub new_mint: String,
    pub pad: String,
    pub lock_instructions: usize,
    pub airdrop: AirdropPlan,
    pub total_instructions: usize,
}

/// The full unsigned relaunch: lock the new team's coin, then airdrop
/// old holders (rugger-linked wallets refused). Never signs, never
/// sends; the caller (`parabolic_rescue_relaunch_build`) hands the
/// result to whoever will actually sign each half.
pub fn build_relaunch(
    lock: &RelaunchLock,
    rescue_fund: &Pubkey,
    rescue_fund_lamports: u64,
    airdrop_bps: u16,
    holders: &[HolderBalance],
    rugger_linked: &BTreeSet<String>,
    min_balance: u64,
) -> Result<(RelaunchBuild, Vec<Instruction>)> {
    let lock_ixs = build_lock_instructions(lock)?;
    let (airdrop, airdrop_ixs) = build_airdrop(
        rescue_fund,
        rescue_fund_lamports,
        airdrop_bps,
        holders,
        rugger_linked,
        min_balance,
    );
    let mut ixs = lock_ixs.clone();
    ixs.extend(airdrop_ixs);
    let build = RelaunchBuild {
        new_mint: lock.new_mint.to_string(),
        pad: lock.pad.as_str().to_string(),
        lock_instructions: lock_ixs.len(),
        airdrop,
        total_instructions: ixs.len(),
    };
    Ok((build, ixs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use risk::serial_launch_gate::SerialLaunchSummary;
    use serde_json::Value as Json;
    use std::collections::HashMap;

    // ---- bps_of mirrors the program's own golden vector ----

    #[test]
    fn bps_of_matches_program_math_golden_vector() {
        // programs/dev-pool/src/math.rs's own test: bps_of(1_000,
        // MAX_BOUNTY_BPS) == 100, with MAX_BOUNTY_BPS == 1_000 (10%).
        assert_eq!(bps_of(1_000, MAX_AIRDROP_BPS), 100);
        assert_eq!(MAX_AIRDROP_BPS, 1_000);
    }

    fn key(n: u8) -> Pubkey {
        Pubkey::new_from_array([n; 32])
    }

    fn graph_with(wallet: Pubkey, funder: Pubkey, sibling: Pubkey) -> FundingGraph {
        use crate::funding_graph::{FunderNode, LaunchHistory, Sibling, TransferEdge};
        let edge = TransferEdge {
            from: funder.to_string(),
            to: wallet.to_string(),
            lamports: 1,
            signature: "sig1".into(),
            slot: 1,
            block_time: Some(1),
        };
        let sib_edge = TransferEdge {
            from: funder.to_string(),
            to: sibling.to_string(),
            lamports: 1,
            signature: "sig2".into(),
            slot: 2,
            block_time: Some(2),
        };
        FundingGraph {
            wallet: wallet.to_string(),
            history: Some(LaunchHistory {
                wallet: wallet.to_string(),
                summary: None,
                flags: vec![],
            }),
            funders: vec![FunderNode {
                funder: funder.to_string(),
                edge,
                hub: false,
                hub_reason: None,
                history: None,
                siblings: vec![Sibling {
                    wallet: sibling.to_string(),
                    edge: sib_edge,
                    history: None,
                }],
            }],
            verdict: GraphVerdict::NoLinkedLaunches,
            linked_launchers: vec![],
            linked_serial: vec![],
            transactions_read: 2,
            truncated: vec![],
            note: "test".into(),
        }
    }

    #[test]
    fn rugger_linked_set_names_the_rugger_its_funder_and_its_sibling() {
        let (rugger, funder, sibling) = (key(1), key(2), key(3));
        let graph = graph_with(rugger, funder, sibling);
        let set = rugger_linked_set(&graph);
        assert_eq!(set.len(), 3);
        assert!(set.contains(&rugger.to_string()));
        assert!(set.contains(&funder.to_string()));
        assert!(set.contains(&sibling.to_string()));
    }

    #[test]
    fn airdrop_caps_total_at_the_bounty_bps_and_splits_pro_rata() {
        let fund = key(9);
        let (clean_a, clean_b) = (key(10), key(11));
        let holders = vec![
            HolderBalance { owner: clean_a.to_string(), amount: 300 },
            HolderBalance { owner: clean_b.to_string(), amount: 100 },
        ];
        let (plan, ixs) = build_airdrop(&fund, 10_000_000_000, 1_000, &holders, &BTreeSet::new(), 0);
        // 10% of 10 SOL = 1 SOL = 1_000_000_000 lamports, split 3:1.
        assert_eq!(plan.airdrop_total_lamports, 1_000_000_000);
        assert_eq!(plan.lines.len(), 2);
        assert_eq!(plan.lines[0].holder, clean_a.to_string());
        assert_eq!(plan.lines[0].lamports, 750_000_000);
        assert_eq!(plan.lines[1].lamports, 250_000_000);
        assert!(plan.refused.is_empty());
        assert_eq!(ixs.len(), 2);
        for ix in &ixs {
            assert_eq!(ix.program_id, solana_sdk::system_program::id());
        }
    }

    #[test]
    fn airdrop_caps_requested_bps_at_the_program_max_not_whatever_the_caller_asks() {
        let fund = key(9);
        let holders = vec![HolderBalance { owner: key(10).to_string(), amount: 1 }];
        let (plan, _) = build_airdrop(&fund, 1_000_000_000, 5_000, &holders, &BTreeSet::new(), 0);
        assert_eq!(plan.airdrop_bps, MAX_AIRDROP_BPS);
        assert_eq!(plan.airdrop_total_lamports, bps_of(1_000_000_000, MAX_AIRDROP_BPS));
    }

    #[test]
    fn a_rugger_linked_holder_is_refused_with_a_reason_not_silently_dropped() {
        let fund = key(9);
        let (clean, linked) = (key(10), key(11));
        let holders = vec![
            HolderBalance { owner: clean.to_string(), amount: 100 },
            HolderBalance { owner: linked.to_string(), amount: 100 },
        ];
        let mut rugger_linked = BTreeSet::new();
        rugger_linked.insert(linked.to_string());
        let (plan, ixs) = build_airdrop(&fund, 1_000_000_000, 1_000, &holders, &rugger_linked, 0);
        assert_eq!(plan.lines.len(), 1);
        assert_eq!(plan.lines[0].holder, clean.to_string());
        assert_eq!(plan.refused.len(), 1);
        assert_eq!(plan.refused[0].wallet, linked.to_string());
        assert!(plan.refused[0].reason.contains("rugger"));
        assert_eq!(ixs.len(), 1);
        // The refused wallet never receives a transfer instruction.
        assert!(ixs.iter().all(|ix| ix.accounts[1].pubkey != linked));
    }

    #[test]
    fn build_lock_instructions_refuses_dbc_pad_without_pool_or_config() {
        let lock = RelaunchLock {
            pad: devpool_client::Pad::MeteoraDbc,
            new_dev: key(1),
            new_mint: key(2),
            new_dev_token_account: key(3),
            dbc_pool: None,
            dbc_config: None,
            terms: LaunchTerms {
                vesting_duration_secs: 90 * 86_400,
                allowed_sell_bps: 1_000,
                ecosystem_treasury: key(4),
            },
        };
        assert!(build_lock_instructions(&lock).is_err());
    }

    #[test]
    fn build_lock_instructions_on_pump_fun_is_a_single_initialize_pool() {
        let lock = RelaunchLock {
            pad: devpool_client::Pad::PumpFun,
            new_dev: key(1),
            new_mint: key(2),
            new_dev_token_account: key(3),
            dbc_pool: None,
            dbc_config: None,
            terms: LaunchTerms {
                vesting_duration_secs: 90 * 86_400,
                allowed_sell_bps: 1_000,
                ecosystem_treasury: key(4),
            },
        };
        let ixs = build_lock_instructions(&lock).unwrap();
        assert_eq!(ixs.len(), 1);
        assert_eq!(ixs[0].data[..8], devpool_client::INITIALIZE_POOL_DISCRIMINATOR);
    }

    #[test]
    fn build_relaunch_combines_lock_and_airdrop_instructions() {
        let lock = RelaunchLock {
            pad: devpool_client::Pad::PumpFun,
            new_dev: key(1),
            new_mint: key(2),
            new_dev_token_account: key(3),
            dbc_pool: None,
            dbc_config: None,
            terms: LaunchTerms {
                vesting_duration_secs: 90 * 86_400,
                allowed_sell_bps: 1_000,
                ecosystem_treasury: key(4),
            },
        };
        let holders = vec![HolderBalance { owner: key(10).to_string(), amount: 100 }];
        let (build, ixs) = build_relaunch(
            &lock,
            &key(9),
            1_000_000_000,
            1_000,
            &holders,
            &BTreeSet::new(),
            0,
        )
        .unwrap();
        assert_eq!(build.lock_instructions, 1);
        assert_eq!(build.airdrop.lines.len(), 1);
        assert_eq!(build.total_instructions, 2);
        assert_eq!(ixs.len(), 2);
    }

    // ---- holder_snapshot: a fake ChainSource with real
    // pre/postTokenBalances shaped transactions ----

    #[derive(Default)]
    struct FakeHolders {
        sigs: HashMap<String, Vec<rpc::history::SignatureRow>>,
        txs: HashMap<String, Json>,
    }

    impl FakeHolders {
        /// One tx moving `amount` of `mint` into `account` (owned by
        /// `owner`), at `slot`.
        fn balance_tx(&mut self, sig: &str, mint: &Pubkey, account: Pubkey, owner: Pubkey, amount: u64, slot: u64) {
            let tx = serde_json::json!({
                "slot": slot,
                "blockTime": slot as i64,
                "transaction": {
                    "signatures": [sig],
                    "message": { "accountKeys": [account.to_string(), owner.to_string(), mint.to_string()] }
                },
                "meta": {
                    "err": null,
                    "innerInstructions": [],
                    "logMessages": [],
                    "preTokenBalances": [],
                    "postTokenBalances": [{
                        "accountIndex": 0,
                        "mint": mint.to_string(),
                        "owner": owner.to_string(),
                        "uiTokenAmount": { "amount": amount.to_string() }
                    }]
                }
            });
            self.txs.insert(sig.to_string(), tx);
            let rows = self.sigs.entry(mint.to_string()).or_default();
            rows.push(rpc::history::SignatureRow {
                signature: sig.into(),
                slot,
                block_time: Some(slot as i64),
                failed: false,
            });
            rows.sort_by_key(|r| std::cmp::Reverse(r.slot));
        }
    }

    #[async_trait]
    impl ChainSource for FakeHolders {
        async fn signatures(
            &self,
            address: &Pubkey,
            before: Option<&str>,
        ) -> anyhow::Result<Vec<rpc::history::SignatureRow>> {
            let rows = self.sigs.get(&address.to_string()).cloned().unwrap_or_default();
            let start = match before {
                Some(b) => rows.iter().position(|r| r.signature == b).map_or(rows.len(), |i| i + 1),
                None => 0,
            };
            Ok(rows[start..].to_vec())
        }
        async fn transaction(&self, signature: &str) -> anyhow::Result<Option<Json>> {
            Ok(self.txs.get(signature).cloned())
        }
        async fn launch_history(&self, wallet: &Pubkey) -> crate::funding_graph::LaunchHistory {
            crate::funding_graph::LaunchHistory {
                wallet: wallet.to_string(),
                summary: Some(SerialLaunchSummary {
                    launches_in_window: 0,
                    total_curves: 0,
                    migrated_curves: 0,
                    migrated_ratio: None,
                }),
                flags: vec![],
            }
        }
    }

    #[tokio::test]
    async fn holder_snapshot_reads_the_latest_balance_per_account_and_sums_by_owner() {
        let mint = key(1);
        let (account_a, owner_a) = (key(2), key(3));
        let mut fake = FakeHolders::default();
        // Two txs touch the same account: the later slot's balance wins,
        // not a sum of both.
        fake.balance_tx("sig-old", &mint, account_a, owner_a, 500, 10);
        fake.balance_tx("sig-new", &mint, account_a, owner_a, 300, 20);
        let snap = holder_snapshot(&fake, &mint, &SnapshotConfig::default()).await.unwrap();
        assert_eq!(snap.holders.len(), 1);
        assert_eq!(snap.holders[0].owner, owner_a.to_string());
        assert_eq!(snap.holders[0].amount, 300);
        assert_eq!(snap.transactions_read, 2);
    }

    #[tokio::test]
    async fn holder_snapshot_sums_two_accounts_of_the_same_owner() {
        let mint = key(1);
        let (account_a, account_b, owner) = (key(2), key(3), key(4));
        let mut fake = FakeHolders::default();
        fake.balance_tx("sig-a", &mint, account_a, owner, 100, 1);
        fake.balance_tx("sig-b", &mint, account_b, owner, 50, 2);
        let snap = holder_snapshot(&fake, &mint, &SnapshotConfig::default()).await.unwrap();
        assert_eq!(snap.holders.len(), 1);
        assert_eq!(snap.holders[0].amount, 150);
    }
}
