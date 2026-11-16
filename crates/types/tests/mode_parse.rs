use types::{Mode, Venue};

#[test]
fn mode_round_trips_through_display_and_parse() {
    for mode in Mode::ALL {
        let s = mode.to_string();
        let parsed: Mode = s.parse().expect("mode string should parse back");
        assert_eq!(parsed, mode);
    }
}

#[test]
fn mode_default_is_paper_never_live() {
    assert_eq!(Mode::default(), Mode::Paper);
}

#[test]
fn only_live_mode_permits_live_send() {
    assert!(!Mode::Replay.permits_live_send());
    assert!(!Mode::Paper.permits_live_send());
    assert!(Mode::Live.permits_live_send());
}

#[test]
fn mode_rejects_unknown_variant() {
    assert!("yolo".parse::<Mode>().is_err());
}

#[test]
fn venue_round_trips_and_classifies_apex_omni() {
    let venue: Venue = "apex_omni".parse().unwrap();
    assert_eq!(venue, Venue::ApexOmni);
    assert!(venue.is_perp_venue());
    assert!(!venue.is_spot_dex());

    for v in [
        Venue::Pump,
        Venue::PumpSwap,
        Venue::Jupiter,
        Venue::Raydium,
        Venue::Meteora,
    ] {
        assert!(v.is_spot_dex());
        assert!(!v.is_perp_venue());
    }
}

#[test]
fn venue_rejects_unknown_variant() {
    assert!("apex_terminal".parse::<Venue>().is_err());
}
