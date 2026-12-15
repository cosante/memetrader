//! What the market's own tools say about a Parabolic launch, side by side
//! with what Parabolic's chain state says, and every place they disagree.
//!
//! A holder decides on Axiom or Uxento, not on our page, and those
//! terminals read the same facts Jupiter and DexScreener expose: the dev
//! wallet, the launchpad label, the dev's mint count, the pools. If the
//! market shows a different dev, an extra pool or a dev with 50 mints,
//! the verified badge alone would mislead; this module says so.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{dexscreener, jupiter, links, rugcheck};

/// Jupiter `audit.devMints` at or above this marks a serial launcher,
/// the same bar as `verified::funding_graph`'s `serial_min_total`.
pub const SERIAL_DEV_MINTS: u64 = 5;
/// Below this share of organic 24h volume (Jupiter's split), the volume a
/// terminal shows is mostly bots or wash loops.
pub const MIN_ORGANIC_SHARE: f64 = 0.10;
/// Volume under this (USD, 24h) is too thin for the organic share to mean much.
pub const ORGANIC_MIN_VOLUME_USD: f64 = 1_000.0;
/// Top-10 holders above this share of supply (Jupiter `topHoldersPercentage`).
pub const MAX_TOP_HOLDERS_PCT: f64 = 50.0;
/// Dev wallet above this share of supply (Jupiter `devBalancePercentage`).
pub const MAX_DEV_BALANCE_PCT: f64 = 10.0;

/// What Parabolic's own chain state says (from the dev pool account).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Expected {
    pub mint: String,
    /// The verified dev who locked the launch.
    pub dev: Option<String>,
    /// Wallets that may legitimately show as "dev" on a venue: the
    /// deployer and the dev pool's creator PDA, which takes over the DBC
    /// pool creator role at lock time.
    pub dev_aliases: Vec<String>,
    /// The Meteora DBC pool and, after graduation, the DAMM v2 pool.
    pub pools: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub severity: Severity,
    pub source: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Market data contradicts the verified record: a holder should look.
    Warn,
    /// Neutral context.
    Info,
}

#[derive(Debug, Clone, Serialize)]
pub struct CrossCheck {
    pub mint: String,
    pub jupiter: Option<jupiter::JupToken>,
    pub pools: Vec<dexscreener::Pair>,
    /// RugCheck's risk report, as traders see it on rugcheck.xyz.
    pub rugcheck: Option<rugcheck::Summary>,
    pub findings: Vec<Finding>,
    pub links: Vec<links::VenueLink>,
    /// Sources that could not be read, and why (never treated as "clean").
    pub unavailable: Vec<String>,
}

impl CrossCheck {
    pub fn warnings(&self) -> usize {
        self.findings.iter().filter(|f| f.severity == Severity::Warn).count()
    }
}

fn warn(source: &str, text: String) -> Finding {
    Finding { severity: Severity::Warn, source: source.into(), text }
}
fn info(source: &str, text: String) -> Finding {
    Finding { severity: Severity::Info, source: source.into(), text }
}

/// Pure comparison, so it is tested on recorded payloads.
pub fn compare(exp: &Expected, jup: Option<&jupiter::JupToken>, pools: &[dexscreener::Pair]) -> Vec<Finding> {
    let mut out = Vec::new();
    match jup {
        None => out.push(info("jupiter", "not indexed yet (no trades on mainnet, or a devnet mint)".into())),
        Some(t) => {
            let known: Vec<&str> = exp.dev.iter().map(String::as_str).chain(exp.dev_aliases.iter().map(String::as_str)).collect();
            match (&t.dev, known.is_empty()) {
                (Some(d), false) if !known.contains(&d.as_str()) => out.push(warn(
                    "jupiter",
                    format!("terminals show dev {d}, not the verified dev {}", exp.dev.as_deref().unwrap_or("?")),
                )),
                (Some(d), _) => out.push(info("jupiter", format!("dev shown as {d}"))),
                (None, _) => out.push(info("jupiter", "no dev wallet shown".into())),
            }
            if let Some(n) = t.audit.as_ref().and_then(|a| a.dev_mints) {
                if n >= SERIAL_DEV_MINTS {
                    out.push(warn("jupiter", format!("the dev shown has minted {n} coins (serial launcher)")));
                } else {
                    out.push(info("jupiter", format!("the dev shown has minted {n} coin(s)")));
                }
            }
            if let Some((vol, share)) = t.stats_24h.as_ref().and_then(jupiter::Stats::organic_share) {
                let text = format!("{:.1}% of ${vol:.0} 24h volume is organic", share * 100.0);
                if vol >= ORGANIC_MIN_VOLUME_USD && share < MIN_ORGANIC_SHARE {
                    out.push(warn("jupiter", format!("{text}: the rest scores as bot or wash trading")));
                } else {
                    out.push(info("jupiter", text));
                }
            }
            if let Some(a) = &t.audit {
                if let Some(p) = a.top_holders_percentage.filter(|p| *p > MAX_TOP_HOLDERS_PCT) {
                    out.push(warn("jupiter", format!("top holders own {p:.1}% of supply")));
                }
                if let Some(p) = a.dev_balance_percentage.filter(|p| *p > MAX_DEV_BALANCE_PCT) {
                    out.push(warn("jupiter", format!("the dev shown still holds {p:.1}% of supply")));
                }
                if a.mint_authority_disabled == Some(false) {
                    out.push(warn("jupiter", "mint authority is still enabled: supply can grow".into()));
                }
                if a.freeze_authority_disabled == Some(false) {
                    out.push(warn("jupiter", "freeze authority is still enabled: holders can be frozen".into()));
                }
            }
            out.push(info(
                "jupiter",
                format!("launchpad label: {}", t.launchpad.as_deref().unwrap_or("none")),
            ));
        }
    }
    let outside: Vec<&dexscreener::Pair> = pools
        .iter()
        .filter(|p| !exp.pools.is_empty() && !exp.pools.contains(&p.pair_address))
        .collect();
    for p in &outside {
        out.push(warn(
            "dexscreener",
            format!(
                "also trades in a pool Parabolic does not track: {} {} (${:.0} liquidity); fees there skip the dev pool",
                p.dex_id,
                p.pair_address,
                p.liquidity_usd()
            ),
        ));
    }
    if exp.pools.is_empty() {
        out.push(info("dexscreener", format!("{} pool(s); no Parabolic pool list to compare", pools.len())));
    } else if !pools.is_empty() && outside.is_empty() {
        out.push(info("dexscreener", format!("{} pool(s), all tracked by Parabolic", pools.len())));
    }
    out
}

/// RugCheck's view: each "danger" risk is a warning, the score, the
/// other risks and the locked-LP share are context.
pub fn rug_findings(mint: &str, rug: Option<&rugcheck::Summary>) -> Vec<Finding> {
    let Some(r) = rug else {
        return vec![info("rugcheck", "no report for this mint yet".into())];
    };
    let mut out: Vec<Finding> = r
        .dangers()
        .map(|d| warn("rugcheck", format!("danger: {} ({})", d.name, d.description)))
        .collect();
    let others: Vec<&str> = r.risks.iter().filter(|x| x.level != "danger").map(|x| x.name.as_str()).collect();
    out.push(info(
        "rugcheck",
        format!(
            "score {}{}; {}; LP locked {}; {}",
            r.score,
            r.score_normalised.map_or(String::new(), |n| format!(" ({n}/100 normalised)")),
            if others.is_empty() { "no other risks".to_string() } else { format!("other risks: {}", others.join(", ")) },
            r.lp_locked_pct.map_or("unknown".into(), |p| format!("{p:.1}%")),
            rugcheck::Summary::url(mint)
        ),
    ));
    out
}

/// Read Jupiter, DexScreener and RugCheck (all public, no key) and compare.
pub async fn run(http: &reqwest::Client, exp: &Expected) -> Result<CrossCheck> {
    let (jup, dex, rug) = tokio::join!(
        jupiter::token(http, &exp.mint),
        dexscreener::pairs(http, &exp.mint),
        rugcheck::summary(http, &exp.mint)
    );
    let mut unavailable = Vec::new();
    let jup = jup.unwrap_or_else(|e| {
        unavailable.push(format!("jupiter: {e:#}"));
        None
    });
    let pools = dex.unwrap_or_else(|e| {
        unavailable.push(format!("dexscreener: {e:#}"));
        Vec::new()
    });
    let rug = match rug {
        Ok(r) => Some(r),
        Err(e) => {
            unavailable.push(format!("rugcheck: {e:#}"));
            None
        }
    };
    let pair = pools.first().map(|p| p.pair_address.clone()).or_else(|| exp.pools.first().cloned());
    let mut findings = compare(exp, jup.as_ref(), &pools);
    if let Some(r) = &rug {
        findings.extend(rug_findings(&exp.mint, r.as_ref()));
    }
    Ok(CrossCheck {
        mint: exp.mint.clone(),
        rugcheck: rug.flatten(),
        findings,
        links: links::token_links(&exp.mint, pair.as_deref(), links::Cluster::Mainnet),
        jupiter: jup,
        pools,
        unavailable,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jup(dev: &str, mints: u64) -> jupiter::JupToken {
        jupiter::JupToken {
            id: "M".into(),
            dev: Some(dev.into()),
            launchpad: Some("met-dbc".into()),
            audit: Some(jupiter::Audit { dev_mints: Some(mints), ..Default::default() }),
            ..Default::default()
        }
    }

    fn pair(addr: &str) -> dexscreener::Pair {
        dexscreener::Pair { pair_address: addr.into(), dex_id: "meteora".into(), ..Default::default() }
    }

    #[test]
    fn clean_launch_has_no_warnings() {
        let exp = Expected { mint: "M".into(), dev: Some("D".into()), dev_aliases: vec![], pools: vec!["P".into()] };
        let f = compare(&exp, Some(&jup("D", 1)), &[pair("P")]);
        assert!(f.iter().all(|f| f.severity == Severity::Info), "{f:?}");
    }

    #[test]
    fn creator_pda_counts_as_the_dev() {
        let exp = Expected { mint: "M".into(), dev: Some("D".into()), dev_aliases: vec!["PDA".into()], pools: vec![] };
        let f = compare(&exp, Some(&jup("PDA", 1)), &[]);
        assert!(f.iter().all(|f| f.severity == Severity::Info), "{f:?}");
    }

    #[test]
    fn other_dev_serial_mints_and_stray_pool_all_warn() {
        let exp = Expected { mint: "M".into(), dev: Some("D".into()), dev_aliases: vec![], pools: vec!["P".into()] };
        let f = compare(&exp, Some(&jup("X", 57)), &[pair("P"), pair("Q")]);
        let w: Vec<_> = f.iter().filter(|f| f.severity == Severity::Warn).collect();
        assert_eq!(w.len(), 3, "{f:?}");
    }

    #[test]
    fn wash_volume_and_concentration_warn() {
        let exp = Expected { mint: "M".into(), dev: Some("D".into()), ..Default::default() };
        let mut t = jup("D", 1);
        // Live shape 2026-12-14: $24.3k volume, $335 organic.
        t.stats_24h = Some(jupiter::Stats {
            buy_volume: Some(13051.4),
            sell_volume: Some(11201.9),
            buy_organic_volume: Some(183.9),
            sell_organic_volume: Some(151.1),
            ..Default::default()
        });
        t.audit = Some(jupiter::Audit {
            dev_mints: Some(1),
            top_holders_percentage: Some(62.0),
            dev_balance_percentage: Some(0.1),
            ..Default::default()
        });
        let w: Vec<_> = compare(&exp, Some(&t), &[]).into_iter().filter(|f| f.severity == Severity::Warn).collect();
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].text.starts_with("1.4% of $24253"), "{w:?}");
    }

    #[test]
    fn rugcheck_danger_warns_and_the_rest_is_context() {
        let r = rugcheck::Summary {
            risks: vec![
                rugcheck::Risk { name: "Freeze Authority still enabled".into(), level: "danger".into(), ..Default::default() },
                rugcheck::Risk { name: "Mutable metadata".into(), level: "warn".into(), ..Default::default() },
            ],
            score: 5101,
            lp_locked_pct: Some(0.0),
            ..Default::default()
        };
        let f = rug_findings("M", Some(&r));
        assert_eq!(f.iter().filter(|f| f.severity == Severity::Warn).count(), 1, "{f:?}");
        assert!(f.last().unwrap().text.contains("Mutable metadata"));
        assert_eq!(rug_findings("M", None)[0].severity, Severity::Info);
    }

    #[test]
    fn unindexed_is_info_not_clean_or_dirty() {
        let exp = Expected { mint: "M".into(), ..Default::default() };
        let f = compare(&exp, None, &[]);
        assert_eq!(f.len(), 2);
        assert!(f.iter().all(|f| f.severity == Severity::Info));
        assert_eq!(f[0].severity, Severity::Info);
    }
}
