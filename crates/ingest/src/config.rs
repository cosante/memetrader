//! What to subscribe to, and where from. Mirrors `rpc::config`'s convention
//! of reading well-named env vars rather than a bespoke file format, and
//! taking an explicit `(String, String)` iterator in the parser so tests
//! never have to mutate real process env vars.

use std::time::Duration;

use types::Venue;

use crate::backoff::BackoffConfig;
use crate::error::{IngestError, IngestResult};

/// One program id this run watches, paired with the venue it belongs to
/// — needed because a log-only notification (`wss.rs`'s `logsSubscribe`)
/// carries no account list, only log text, so there is no other way to
/// recover "which venue was this" than looking the invoked program id up
/// against a table the owner configured. Hardcoding well-known mainnet
/// program ids into this crate was deliberately avoided: get them wrong
/// and `filter.rs` silently drops everything, or (worse) silently keeps
/// the wrong venue's frames — the owner states them explicitly instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramWatch {
    pub program_id: String,
    pub venue: Venue,
}

/// One specific account (a known bonding-curve or pool account) this run
/// watches directly, independent of which program owns it. Carries the
/// mint it trades explicitly, set by whoever configured the watch — a
/// bonding-curve/pool account's raw data does not reliably carry its own
/// mint back out without a real IDL-level decode (`decode`, FP-11, not
/// built yet and not a dependency of this crate), so `ingest` never
/// guesses it from bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountWatch {
    pub account: String,
    pub mint: types::Mint,
    pub venue: Venue,
}

/// Programs, accounts, and copy-trade ("mentorship") wallets this ingest
/// run should watch. `programs`/`accounts`' base58 ids are the same shape
/// `policy::VenueAllowlist::program_ids` already uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subscription {
    pub programs: Vec<ProgramWatch>,
    pub accounts: Vec<AccountWatch>,
    /// Wallets to copy-trade-watch ("mentorship" wallets): any transaction
    /// touching one of these is kept as long as the program it actually
    /// invoked is also one of `programs` (`filter.rs` never keeps an
    /// unsupported venue just because a mentorship wallet was involved).
    pub mentorship_wallets: Vec<String>,
}

impl Subscription {
    pub fn new(
        programs: impl IntoIterator<Item = ProgramWatch>,
        accounts: impl IntoIterator<Item = AccountWatch>,
        mentorship_wallets: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            programs: programs.into_iter().collect(),
            accounts: accounts.into_iter().collect(),
            mentorship_wallets: mentorship_wallets.into_iter().collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.programs.is_empty() && self.accounts.is_empty() && self.mentorship_wallets.is_empty()
    }

    /// The venue a given program id was configured under, if any — the
    /// lookup `wss.rs`/`geyser.rs` use to tag a frame whose venue is not
    /// otherwise known.
    pub fn venue_for_program(&self, program_id: &str) -> Option<Venue> {
        self.programs
            .iter()
            .find(|p| p.program_id == program_id)
            .map(|p| p.venue)
    }

    /// The mint a given watched account was configured for, if any — the
    /// only way `ingest` ever resolves a [`crate::normalize::LogFrame`]'s
    /// mint (see that type's docs): a program-wide watch alone never
    /// resolves a mint, only a specific per-account watch does.
    pub fn mint_for_account(&self, account: &str) -> Option<types::Mint> {
        self.accounts
            .iter()
            .find(|a| a.account == account)
            .map(|a| a.mint)
    }

    /// Every program/account id this run should ask a transport to
    /// subscribe to via `logsSubscribe`'s one-pubkey-per-request
    /// `mentions` filter, in a stable order: programs, then accounts,
    /// then mentorship wallets.
    pub fn watch_ids(&self) -> Vec<String> {
        self.programs
            .iter()
            .map(|p| p.program_id.clone())
            .chain(self.accounts.iter().map(|a| a.account.clone()))
            .chain(self.mentorship_wallets.iter().cloned())
            .collect()
    }
}

/// Everything one ingest run needs: what to subscribe to, which transport
/// endpoints are configured, and the reconnect/poll timing. `grpc_endpoint`
/// is only ever read when the `grpc` feature is compiled in — leaving it
/// unset with `grpc` enabled just means the gRPC path is skipped in favor
/// of WSS, the same "paid gRPC is opt-in" story the README tells.
#[derive(Debug, Clone)]
pub struct IngestConfig {
    pub subscription: Subscription,
    pub grpc_endpoint: Option<String>,
    pub grpc_x_token: Option<String>,
    pub ws_url: Option<String>,
    pub poll_interval: Duration,
    pub backoff: BackoffConfig,
}

impl IngestConfig {
    pub fn new(subscription: Subscription) -> Self {
        Self {
            subscription,
            grpc_endpoint: None,
            grpc_x_token: None,
            ws_url: None,
            poll_interval: Duration::from_secs(5),
            backoff: BackoffConfig::default(),
        }
    }

    pub fn with_grpc_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.grpc_endpoint = Some(endpoint.into());
        self
    }

    pub fn with_grpc_x_token(mut self, token: impl Into<String>) -> Self {
        self.grpc_x_token = Some(token.into());
        self
    }

    pub fn with_ws_url(mut self, url: impl Into<String>) -> Self {
        self.ws_url = Some(url.into());
        self
    }

    pub fn with_poll_interval(mut self, interval: Duration) -> Self {
        self.poll_interval = interval;
        self
    }

    /// Nothing to ingest and nowhere to ingest it from is always a config
    /// error — fail fast instead of a transport silently idling forever.
    pub fn validate(&self) -> IngestResult<()> {
        if self.subscription.is_empty() {
            return Err(IngestError::config(
                "subscription has no programs, accounts, or mentorship wallets",
            ));
        }
        if self.grpc_endpoint.is_none() && self.ws_url.is_none() {
            return Err(IngestError::config(
                "no transport configured: set INGEST_GRPC_URL (feature `grpc`) or INGEST_WS_URL",
            ));
        }
        Ok(())
    }
}

const PROGRAMS_VAR: &str = "INGEST_PROGRAMS";
const ACCOUNTS_VAR: &str = "INGEST_ACCOUNTS";
const MENTORSHIP_WALLETS_VAR: &str = "INGEST_MENTORSHIP_WALLETS";
const GRPC_URL_VAR: &str = "INGEST_GRPC_URL";
const GRPC_X_TOKEN_VAR: &str = "INGEST_GRPC_X_TOKEN";
const WS_URL_VAR: &str = "INGEST_WS_URL";

fn split_csv(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Parses `"<id>:<venue>"` entries (e.g. `"PumpProgram:pump"`), skipping
/// any entry that is malformed or names an unknown venue rather than
/// failing the whole config — one owner typo should not take down every
/// other configured id.
fn parse_id_venue_pairs(value: &str) -> Vec<(String, Venue)> {
    split_csv(value)
        .into_iter()
        .filter_map(|entry| {
            let (id, venue) = entry.split_once(':')?;
            let venue: Venue = venue.trim().parse().ok()?;
            Some((id.trim().to_string(), venue))
        })
        .collect()
}

/// Parses `"<account>|<venue>|<mint>"` entries (`|`-separated, since a
/// base58 [`types::Mint`] may itself contain a `:` for its
/// `:token_2022` suffix, which would collide with a plain `:` separator
/// here). Skips any malformed entry rather than failing the whole
/// config, same as [`parse_id_venue_pairs`].
fn parse_account_watches(value: &str) -> Vec<AccountWatch> {
    split_csv(value)
        .into_iter()
        .filter_map(|entry| {
            let mut parts = entry.splitn(3, '|');
            let account = parts.next()?.trim().to_string();
            let venue: Venue = parts.next()?.trim().parse().ok()?;
            let mint: types::Mint = parts.next()?.trim().parse().ok()?;
            Some(AccountWatch {
                account,
                mint,
                venue,
            })
        })
        .collect()
}

/// Same parsing logic [`config_from_env`] uses, but over an explicit
/// iterator of `(key, value)` pairs so tests never have to mutate real
/// process env vars (the same reason `rpc::config` does this).
pub fn config_from_pairs(pairs: impl IntoIterator<Item = (String, String)>) -> IngestConfig {
    let mut programs = Vec::new();
    let mut accounts = Vec::new();
    let mut mentorship_wallets = Vec::new();
    let mut grpc_endpoint = None;
    let mut grpc_x_token = None;
    let mut ws_url = None;

    for (key, value) in pairs {
        match key.as_str() {
            PROGRAMS_VAR => {
                programs = parse_id_venue_pairs(&value)
                    .into_iter()
                    .map(|(program_id, venue)| ProgramWatch { program_id, venue })
                    .collect();
            }
            ACCOUNTS_VAR => accounts = parse_account_watches(&value),
            MENTORSHIP_WALLETS_VAR => mentorship_wallets = split_csv(&value),
            GRPC_URL_VAR => grpc_endpoint = Some(value),
            GRPC_X_TOKEN_VAR => grpc_x_token = Some(value),
            WS_URL_VAR => ws_url = Some(value),
            _ => {}
        }
    }

    let mut config = IngestConfig::new(Subscription::new(programs, accounts, mentorship_wallets));
    config.grpc_endpoint = grpc_endpoint;
    config.grpc_x_token = grpc_x_token;
    config.ws_url = ws_url;
    config
}

/// Read `INGEST_*` from the real process environment. See the module docs
/// above: `INGEST_PROGRAMS`/`INGEST_MENTORSHIP_WALLETS` are plain or
/// `"<id>:<venue>"` CSV; `INGEST_ACCOUNTS` is `"<account>|<venue>|<mint>"`
/// CSV.
pub fn config_from_env() -> IngestConfig {
    config_from_pairs(std::env::vars())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(entries: &[(&str, &str)]) -> Vec<(String, String)> {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn test_mint() -> types::Mint {
        "11111111111111111111111111111111".parse().unwrap()
    }

    #[test]
    fn parses_id_venue_pairs_and_transport_urls() {
        let config = config_from_pairs(pairs(&[
            (PROGRAMS_VAR, "Program1:pump, Program2:raydium"),
            (
                ACCOUNTS_VAR,
                "AccountA|pump|11111111111111111111111111111111",
            ),
            (MENTORSHIP_WALLETS_VAR, "WalletX, WalletY"),
            (WS_URL_VAR, "wss://example.invalid/ws"),
        ]));

        assert_eq!(
            config.subscription.programs,
            vec![
                ProgramWatch {
                    program_id: "Program1".to_string(),
                    venue: Venue::Pump
                },
                ProgramWatch {
                    program_id: "Program2".to_string(),
                    venue: Venue::Raydium
                },
            ]
        );
        assert_eq!(
            config.subscription.accounts,
            vec![AccountWatch {
                account: "AccountA".to_string(),
                mint: test_mint(),
                venue: Venue::Pump
            }]
        );
        assert_eq!(
            config.subscription.mentorship_wallets,
            vec!["WalletX", "WalletY"]
        );
        assert_eq!(config.ws_url.as_deref(), Some("wss://example.invalid/ws"));
        assert!(config.grpc_endpoint.is_none());
        assert!(config.validate().is_ok());
        assert_eq!(
            config.subscription.venue_for_program("Program2"),
            Some(Venue::Raydium)
        );
        assert_eq!(config.subscription.venue_for_program("Unknown"), None);
        assert_eq!(
            config.subscription.mint_for_account("AccountA"),
            Some(test_mint())
        );
        assert_eq!(config.subscription.mint_for_account("Unknown"), None);
    }

    #[test]
    fn a_malformed_or_unknown_venue_entry_is_skipped_not_fatal() {
        let config = config_from_pairs(pairs(&[(
            PROGRAMS_VAR,
            "Good:pump, NoVenue, AlsoBad:not_a_real_venue",
        )]));
        assert_eq!(
            config.subscription.programs,
            vec![ProgramWatch {
                program_id: "Good".to_string(),
                venue: Venue::Pump
            }]
        );
    }

    #[test]
    fn a_malformed_account_entry_is_skipped_not_fatal() {
        let config = config_from_pairs(pairs(&[(
            ACCOUNTS_VAR,
            "Good|pump|11111111111111111111111111111111, MissingMint|pump, NoPipesAtAll",
        )]));
        assert_eq!(config.subscription.accounts.len(), 1);
        assert_eq!(config.subscription.accounts[0].account, "Good");
    }

    #[test]
    fn empty_subscription_fails_validation() {
        let config = IngestConfig::new(Subscription::default()).with_ws_url("wss://x.invalid");
        assert!(config.validate().is_err());
    }

    #[test]
    fn no_transport_configured_fails_validation() {
        let config = IngestConfig::new(Subscription::new(
            [ProgramWatch {
                program_id: "Program1".to_string(),
                venue: Venue::Pump,
            }],
            [],
            [],
        ));
        assert!(config.validate().is_err());
    }

    #[test]
    fn unrelated_vars_are_ignored() {
        let config = config_from_pairs(pairs(&[("UNRELATED_VAR", "ignored")]));
        assert!(config.subscription.is_empty());
    }

    #[test]
    fn watch_ids_covers_programs_accounts_and_wallets_in_order() {
        let subscription = Subscription::new(
            [ProgramWatch {
                program_id: "P1".to_string(),
                venue: Venue::Pump,
            }],
            [AccountWatch {
                account: "A1".to_string(),
                mint: test_mint(),
                venue: Venue::Pump,
            }],
            ["W1".to_string()],
        );
        assert_eq!(subscription.watch_ids(), vec!["P1", "A1", "W1"]);
    }
}
