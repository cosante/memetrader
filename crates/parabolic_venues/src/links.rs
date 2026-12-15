//! Token and wallet links for the venues meme-coin traders use. Pure: no
//! network calls, so the API can put them on every launch and dev row.
//!
//! Checked 2026-12-14 on a live pump.fun mint: pump.fun coin/profile,
//! BullX, Terminal (Padre) and Jupiter pages answer 200; GMGN's pattern
//! is from docs.gmgn.ai ("Referral link"); DexScreener page URLs come
//! from its own API. Axiom and Photon pages sit behind a bot challenge
//! and publish no pattern, so their links carry `verified: false`.
//! Uxento and J7Tracker have no public token pages at all: Uxento opens
//! tokens in the terminal each user picks (Axiom by default) and
//! J7Tracker is an app with an account-only API, so they get no link;
//! they reach Parabolic launches through Telegram/X tracking instead
//! (see `trackers`). A venue whose
//! page takes the pool address gets it when the caller knows it and
//! falls back to its mint-search page otherwise. Devnet: none of these
//! terminals index devnet, so a devnet mint gets only the explorer and
//! Meteora devnet links.
//!
//! **Fomo** (`fomo.so`), added 2026-12-15: `verified: false`, not
//! `true`. Live-checked just now (and three more times minutes apart, no
//! fluke): `fomo.so/` (root) answers HTTP 200, but every single deeper
//! path tried — `/solana/<mint>`, `/token/<mint>`, `/about`, even a
//! nonexistent junk path — gets "Empty reply from server" (curl exit 52)
//! over both HTTP/1.1 and HTTP/2, with or without a browser User-Agent.
//! That rules out a bad mint or a bot wall (those answer 403/404, not a
//! dropped connection) and points at the site's own routing/edge being
//! broken for anything but `/` right now. Full write-up:
//! `docs/VENUE-RESEARCH-2026-12-15.md`. Re-check before ever flipping
//! this to `verified: true` — don't trust a stale "it was live" note.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cluster {
    Mainnet,
    Devnet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Trading terminal (Axiom, GMGN, BullX, Photon, Terminal).
    Terminal,
    /// Charts and pool data (DexScreener, Birdeye).
    Chart,
    /// Swap aggregator (Jupiter).
    Swap,
    /// Launchpad page (pump.fun, Meteora).
    Launchpad,
    /// Block explorer (Solscan, Solana Explorer).
    Explorer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VenueLink {
    pub venue: &'static str,
    pub kind: Kind,
    pub url: String,
    /// The pattern was confirmed (HTTP 200 on a real token, or the
    /// venue's own docs). False: the venue publishes no pattern and its
    /// pages refuse automated checks, so this is a best-known form.
    pub verified: bool,
}

/// Solana's chain id in BullX URLs (`chainId=1399811149`).
const BULLX_SOLANA: &str = "1399811149";

/// Rough base58 check: 32-44 chars from the base58 alphabet. Anything
/// else is refused so a link can never carry an injected path or query.
pub fn is_address(s: &str) -> bool {
    (32..=44).contains(&s.len()) && bs58::decode(s).into_vec().is_ok_and(|b| b.len() == 32)
}

fn link(venue: &'static str, kind: Kind, url: String) -> VenueLink {
    VenueLink { venue, kind, url, verified: true }
}

fn unverified(venue: &'static str, kind: Kind, url: String) -> VenueLink {
    VenueLink { venue, kind, url, verified: false }
}

/// Every venue page for one token. `pair` is the pool address when known
/// (DBC pool on the curve, DAMM v2 pool after graduation).
pub fn token_links(mint: &str, pair: Option<&str>, cluster: Cluster) -> Vec<VenueLink> {
    if !is_address(mint) {
        return Vec::new();
    }
    let pair = pair.filter(|p| is_address(p));
    if cluster == Cluster::Devnet {
        let mut v = vec![
            link("Solana Explorer", Kind::Explorer, format!("https://explorer.solana.com/address/{mint}?cluster=devnet")),
            link("Solscan", Kind::Explorer, format!("https://solscan.io/token/{mint}?cluster=devnet")),
        ];
        if let Some(p) = pair {
            v.push(link("Solana Explorer (pool)", Kind::Explorer, format!("https://explorer.solana.com/address/{p}?cluster=devnet")));
        }
        return v;
    }
    let mut v = vec![
        unverified("Axiom", Kind::Terminal, format!("https://axiom.trade/meme/{}", pair.unwrap_or(mint))),
        link("GMGN", Kind::Terminal, format!("https://gmgn.ai/sol/token/{mint}")),
        link("BullX", Kind::Terminal, format!("https://neo.bullx.io/terminal?chainId={BULLX_SOLANA}&address={mint}")),
        link("Terminal (Padre)", Kind::Terminal, format!("https://trade.padre.gg/trade/solana/{mint}")),
        unverified("Photon", Kind::Terminal, format!("https://photon-sol.tinyastro.io/en/lp/{}", pair.unwrap_or(mint))),
        link("DexScreener", Kind::Chart, format!("https://dexscreener.com/solana/{}", pair.unwrap_or(mint))),
        link("Jupiter", Kind::Swap, format!("https://jup.ag/tokens/{mint}")),
        link("Solscan", Kind::Explorer, format!("https://solscan.io/token/{mint}")),
        // `verified: false` — see this module's doc comment: fomo.so's
        // own server drops every deeper path right now, root only.
        unverified("Fomo", Kind::Terminal, format!("https://fomo.so/solana/{mint}")),
    ];
    if mint.ends_with("pump") {
        v.push(link("pump.fun", Kind::Launchpad, format!("https://pump.fun/coin/{mint}")));
    }
    v
}

/// The API's shortcut: mainnet trade links for a mint, no pool known.
pub fn trade_links(mint: &str) -> Vec<VenueLink> {
    token_links(mint, None, Cluster::Mainnet)
}

/// Venue pages for a wallet (a dev's history, or a holder).
pub fn wallet_links(wallet: &str, cluster: Cluster) -> Vec<VenueLink> {
    if !is_address(wallet) {
        return Vec::new();
    }
    if cluster == Cluster::Devnet {
        return vec![link(
            "Solana Explorer",
            Kind::Explorer,
            format!("https://explorer.solana.com/address/{wallet}?cluster=devnet"),
        )];
    }
    vec![
        link("pump.fun", Kind::Launchpad, format!("https://pump.fun/profile/{wallet}")),
        link("GMGN", Kind::Terminal, format!("https://gmgn.ai/sol/address/{wallet}")),
        link("Solscan", Kind::Explorer, format!("https://solscan.io/account/{wallet}")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINT: &str = "F5anrHMTavFPakAUZEPyBcrRAUELuegDhYeq6vAhpump";
    const PAIR: &str = "AVkMmuuV6uVz7XwcRLxutL4MFHQY26i78kqHNSZtpULi";

    #[test]
    fn mainnet_links_cover_the_terminals() {
        let v = token_links(MINT, Some(PAIR), Cluster::Mainnet);
        for venue in ["Axiom", "GMGN", "BullX", "Terminal (Padre)", "DexScreener", "Jupiter", "pump.fun", "Fomo"] {
            assert!(v.iter().any(|l| l.venue == venue), "missing {venue}");
        }
        assert!(v.iter().any(|l| l.url == format!("https://axiom.trade/meme/{PAIR}") && !l.verified));
        assert!(!v.iter().any(|l| l.venue == "Uxento" || l.venue == "J7Tracker"));
        // Fomo: `verified: false` — live-reconfirmed 2026-12-15, every
        // non-root path on fomo.so drops the connection (see this
        // module's doc comment); never flip this without re-checking.
        assert!(v.iter().any(|l| l.venue == "Fomo" && !l.verified));
    }

    #[test]
    fn non_pump_mint_gets_no_pump_page() {
        let v = trade_links("6v2YHhMFVmiFx5syLcUpdb2ydevcPShCoHTNLGbB1zoY");
        assert!(!v.iter().any(|l| l.venue == "pump.fun"));
    }

    #[test]
    fn devnet_gets_explorers_only() {
        let v = token_links("6v2YHhMFVmiFx5syLcUpdb2ydevcPShCoHTNLGbB1zoY", None, Cluster::Devnet);
        assert!(v.iter().all(|l| l.kind == Kind::Explorer));
    }

    #[test]
    fn junk_input_yields_nothing() {
        assert!(trade_links("x/../../evil?a=b").is_empty());
        assert!(wallet_links("notakey", Cluster::Mainnet).is_empty());
    }
}
