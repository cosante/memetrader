//! Private terminal hosts (Axiom, Padre, Photon, BullX, Fomo) are never
//! on this crate's default HTTP/WS allowlist — they are only ever
//! reached through [`venues::links`]'s plain, non-executing deep links.

use venues::links::Terminal;
use venues::{is_default_allowed_host, VenueConfig, DEFAULT_HOST_ALLOWLIST};

#[test]
fn no_private_terminal_host_appears_in_the_default_allowlist() {
    let private_hosts: Vec<&str> = Terminal::ALL.iter().map(|t| t.host()).collect();
    for host in &private_hosts {
        assert!(
            !DEFAULT_HOST_ALLOWLIST.contains(host),
            "{host} is a private terminal host and must never be on the default allowlist"
        );
        assert!(!is_default_allowed_host(host));
    }
}

#[test]
fn a_venue_config_pointed_at_a_private_terminal_host_is_flagged_as_not_default_allowed() {
    for terminal in Terminal::ALL {
        let url = url::Url::parse(&format!("https://{}", terminal.host())).unwrap();
        let config = VenueConfig::new(types::Venue::Other, url);
        assert!(
            !config.host_is_default_allowed(),
            "{terminal:?}'s host must not be reported as default-allowed"
        );
    }
}

#[test]
fn every_official_spot_and_perp_venue_host_this_crate_knows_about_is_allowed() {
    for host in [
        "pump.fun",
        "api.jup.ag",
        "api.raydium.io",
        "api.meteora.ag",
        "api.omni.apex.exchange",
    ] {
        assert!(
            is_default_allowed_host(host),
            "{host} should be on the default allowlist"
        );
    }
}
