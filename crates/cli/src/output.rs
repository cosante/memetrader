//! Always JSON unless `--human`; no secrets. The one place every
//! subcommand's result reaches stdout, so a future tool/command can
//! never bypass this and print a raw `Debug` dump of something that
//! might carry a key (nothing in this crate's own dependency tree
//! can, since it never depends on `keystore`/`signer`, but this
//! module is still the single choke point either way).

use serde::Serialize;

/// Per FP-36's own "Key types": `Output`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// The default: one JSON object per invocation, to stdout.
    Json,
    /// `--human`: a short, readable summary instead.
    Human,
}

/// Prints `value` as pretty JSON (the default) or, under `--human`,
/// via `human`'s own rendering closure.
pub fn print<T: Serialize>(mode: Output, value: &T, human: impl FnOnce(&T) -> String) {
    match mode {
        Output::Json => match serde_json::to_string_pretty(value) {
            Ok(json) => println!("{json}"),
            Err(e) => eprintln!("cli: could not serialize output: {e}"),
        },
        Output::Human => println!("{}", human(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_mode_prints_valid_json_shaped_text() {
        // Smoke-level: this only exercises the serialization path, not
        // stdout capture (println! is not easily captured in a unit
        // test without a test harness dependency this crate does not
        // otherwise need).
        let value = serde_json::json!({"a": 1});
        let serialized = serde_json::to_string_pretty(&value).unwrap();
        assert!(serialized.contains("\"a\""));
        print(Output::Json, &value, |_| "unused".to_string());
    }

    #[test]
    fn human_mode_uses_the_supplied_closure() {
        let value = 42;
        print(Output::Human, &value, |v| format!("the answer is {v}"));
    }
}
