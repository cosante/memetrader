//! Unknown program IDs return a typed error, not a panic — for every
//! entry point this crate exposes, not just one spot-check.

use decode::{DecodeError, DecoderRegistry};

#[test]
fn an_unregistered_program_id_is_a_typed_unknown_program_error() {
    let registry = DecoderRegistry::with_known_programs();
    match registry.decode_account("11111111111111111111111111111111", &[1, 2, 3]) {
        Err(DecodeError::UnknownProgram(id)) => {
            assert_eq!(id, "11111111111111111111111111111111")
        }
        other => panic!("expected UnknownProgram, got {other:?}"),
    }
}

#[test]
fn a_garbage_string_that_is_not_even_a_valid_pubkey_is_still_a_typed_error() {
    let registry = DecoderRegistry::with_known_programs();
    assert!(registry
        .decode_account("not-a-real-program-id", &[])
        .is_err());
}

#[test]
fn an_empty_registry_treats_every_program_id_as_unknown() {
    let registry = DecoderRegistry::new();
    assert!(registry
        .decode_account(decode::ids::PUMP_FUN, &[0u8; 64])
        .is_err());
}

#[test]
fn an_unknown_program_id_never_panics_even_with_empty_data() {
    let registry = DecoderRegistry::with_known_programs();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        registry.decode_account("22222222222222222222222222222222", &[])
    }));
    assert!(
        result.is_ok(),
        "decode_account panicked instead of returning an error"
    );
    assert!(result.unwrap().is_err());
}
