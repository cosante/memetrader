//! Deep-link builders for third-party terminal UIs (Axiom, Padre,
//! Photon, BullX, Fomo, ...). These are plain `https://` URL strings a
//! dashboard or report can show the owner so they can open a mint in a
//! familiar UI with one click — nothing here ever opens a session,
//! holds a cookie, signs a request, or wraps that terminal's private
//! API. See this crate's own `README.md`: a deep link is a convenience
//! for a human, never an execution path for an agent, and these hosts
//! are deliberately absent from [`crate::DEFAULT_HOST_ALLOWLIST`].

use types::Mint;

/// One third-party terminal this crate knows a public deep-link shape
/// for. Adding a new terminal here never grants this crate (or any
/// caller) access to that terminal's private API or a session on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Terminal {
    Axiom,
    Padre,
    Photon,
    BullX,
    Fomo,
}

impl Terminal {
    pub const ALL: [Terminal; 5] = [
        Terminal::Axiom,
        Terminal::Padre,
        Terminal::Photon,
        Terminal::BullX,
        Terminal::Fomo,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Terminal::Axiom => "axiom",
            Terminal::Padre => "padre",
            Terminal::Photon => "photon",
            Terminal::BullX => "bullx",
            Terminal::Fomo => "fomo",
        }
    }

    /// The host this terminal's deep link points at — also the exact
    /// host [`crate::DEFAULT_HOST_ALLOWLIST`] must never contain, since
    /// this crate never calls any of these hosts over HTTP/WS, only
    /// builds a URL a human may open.
    pub fn host(self) -> &'static str {
        match self {
            Terminal::Axiom => "axiom.trade",
            Terminal::Padre => "trade.padre.gg",
            Terminal::Photon => "photon-sol.tinyastro.io",
            Terminal::BullX => "neo.bullx.io",
            Terminal::Fomo => "fomo.so",
        }
    }

    /// A plain `https://` URL a human can open in a browser to look at
    /// `mint` on this terminal. No API key, no session, no POST, no
    /// execution of any kind.
    pub fn deep_link(self, mint: &Mint) -> String {
        let pubkey = mint.pubkey;
        match self {
            Terminal::Axiom => format!("https://axiom.trade/meme/{pubkey}"),
            Terminal::Padre => format!("https://trade.padre.gg/trade/solana/{pubkey}"),
            Terminal::Photon => format!("https://photon-sol.tinyastro.io/en/lp/{pubkey}"),
            Terminal::BullX => {
                format!("https://neo.bullx.io/terminal?chainId=1399811149&address={pubkey}")
            }
            Terminal::Fomo => format!("https://fomo.so/solana/{pubkey}"),
        }
    }
}

/// Every known terminal's deep link for `mint`, in [`Terminal::ALL`]'s
/// stable order — the exact shape a dashboard/report hands straight to
/// a "view on" button row.
pub fn all_deep_links(mint: &Mint) -> Vec<(Terminal, String)> {
    Terminal::ALL
        .into_iter()
        .map(|terminal| (terminal, terminal.deep_link(mint)))
        .collect()
}

#[cfg(test)]
mod tests {
    use solana_sdk::signature::{Keypair, Signer};

    use super::*;

    fn fixture_mint() -> Mint {
        Mint::legacy(Keypair::new().pubkey())
    }

    #[test]
    fn every_terminal_deep_link_is_https_and_contains_the_mint_pubkey() {
        let mint = fixture_mint();
        for terminal in Terminal::ALL {
            let link = terminal.deep_link(&mint);
            assert!(link.starts_with("https://"), "{terminal:?}: {link}");
            assert!(
                link.contains(&mint.pubkey.to_string()),
                "{terminal:?} link missing mint: {link}"
            );
            assert!(link.contains(terminal.host()), "{terminal:?}: {link}");
        }
    }

    #[test]
    fn all_deep_links_returns_one_entry_per_terminal_in_a_stable_order() {
        let mint = fixture_mint();
        let links = all_deep_links(&mint);
        assert_eq!(links.len(), Terminal::ALL.len());
        let names: Vec<&str> = links.iter().map(|(t, _)| t.name()).collect();
        assert_eq!(names, vec!["axiom", "padre", "photon", "bullx", "fomo"]);
    }
}
