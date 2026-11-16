use types::{Lamports, UsdMicros};

#[test]
fn lamports_checked_add_overflows_cleanly_instead_of_wrapping() {
    let near_max = Lamports(u64::MAX - 1);
    let result = near_max.checked_add(Lamports(10));
    assert!(result.is_err(), "adding past u64::MAX must error, not wrap");
}

#[test]
fn lamports_checked_sub_errors_on_underflow() {
    let small = Lamports(5);
    let result = small.checked_sub(Lamports(10));
    assert!(
        result.is_err(),
        "subtracting past zero must error, not wrap"
    );
}

#[test]
fn lamports_sol_round_trip_is_exact_at_whole_sol() {
    let one_sol = Lamports::from_sol(1.0).unwrap();
    assert_eq!(one_sol.0, Lamports::PER_SOL);
    assert_eq!(one_sol.as_sol(), 1.0);
}

#[test]
fn lamports_from_sol_rejects_negative() {
    assert!(Lamports::from_sol(-0.01).is_err());
}

#[test]
fn usd_micros_checked_add_overflows_cleanly() {
    let near_max = UsdMicros(i64::MAX - 1);
    let result = near_max.checked_add(UsdMicros(10));
    assert!(result.is_err(), "adding past i64::MAX must error, not wrap");
}

#[test]
fn usd_micros_default_spendguard_caps_match_decisions_md() {
    // plans/ss-2026-11-15/DECISIONS.md item 4: 0.01 SOL/trade, 0.1 SOL
    // daily loss, owner to confirm. This test pins the arithmetic, not the
    // policy value itself (that lives in `policy`/`POLICY.md`).
    let per_trade = Lamports::from_sol(0.01).unwrap();
    let daily_loss = Lamports::from_sol(0.1).unwrap();
    assert_eq!(per_trade.0, 10_000_000);
    assert_eq!(daily_loss.0, 100_000_000);
}
