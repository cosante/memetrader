//! C++ object symbols (and the C++ source that produces them) never
//! include keystore or signer APIs.
//!
//! This crate's own `Cargo.toml` lists only `types`/`logredact` as
//! workspace dependencies — not `keystore` or `signer` — so neither
//! crate's API can be called from C++ here *at all*, by construction
//! of the dependency graph. The two checks below exist as regression
//! guards against that ever silently changing:
//!
//! - [`cpp_sources_never_mention_keystore_or_signer_apis`] runs on
//!   every build (feature on or off): a plain source-text scan of
//!   every `cpp/*.{cpp,h}` and `include/*.h` file for `#include`s or
//!   identifiers that would only appear if someone wired in a call to
//!   `keystore`'s or `signer`'s own API surface.
//! - [`compiled_object_symbols_never_mention_keystore_or_signer`] only
//!   runs under the `native` feature (there is no compiled object to
//!   inspect otherwise): a real `nm` symbol-table scan over the
//!   actual compiled `cpp/` static library.

use std::fs;
use std::path::PathBuf;

const CPP_DIRS: &[&str] = &["cpp", "include"];

// Patterns that would only appear if a `cpp/*.{cpp,h}` or
// `include/*.h` file here tried to include or call into `keystore`'s
// or `signer`'s own API surface. Deliberately matches on identifiers
// and `#include` lines, not on the bare English words "key"/"sign" —
// this crate's own doc comments legitimately say things like "never a
// key" and "the signer crate" in prose, and a bare-word scan would
// false-positive on those.
const FORBIDDEN_PATTERNS: &[&str] = &[
    "#include \"keystore",
    "#include \"signer",
    "#include <keystore",
    "#include <signer",
    "keystore::",
    "signer::",
    "SignerClient",
    "Keystore",
    "export_key(",
    "sign_transaction(",
    "load_keypair(",
    "decrypt_keystore(",
    "mnemonic_to_seed(",
];

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn cpp_and_header_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in CPP_DIRS {
        let dir_path = manifest_dir().join(dir);
        let entries = fs::read_dir(&dir_path)
            .unwrap_or_else(|e| panic!("reading {}: {e}", dir_path.display()));
        for entry in entries {
            let path = entry.expect("dir entry").path();
            let ext = path.extension().and_then(|e| e.to_str());
            if ext == Some("cpp") || ext == Some("h") {
                files.push(path);
            }
        }
    }
    files
}

#[test]
fn cpp_sources_never_mention_keystore_or_signer_apis() {
    let files = cpp_and_header_files();
    assert!(
        !files.is_empty(),
        "expected to find cpp/include sources to scan"
    );
    for path in files {
        let content = fs::read_to_string(&path).expect("read cpp/header file");
        for pattern in FORBIDDEN_PATTERNS {
            assert!(
                !content.contains(pattern),
                "{} contains forbidden pattern {pattern:?}",
                path.display()
            );
        }
    }
}

#[cfg(feature = "native")]
#[test]
fn compiled_object_symbols_never_mention_keystore_or_signer() {
    let Ok(out_dir) = std::env::var("CXX_HOTPATH_STATICLIB_DIR") else {
        eprintln!("CXX_HOTPATH_STATICLIB_DIR not set, skipping compiled-symbol scan");
        return;
    };
    if std::process::Command::new("nm")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("`nm` is not available on this machine, skipping compiled-symbol scan");
        return;
    }

    let mut archives = Vec::new();
    if let Ok(entries) = fs::read_dir(&out_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("a") {
                archives.push(path);
            }
        }
    }
    assert!(
        !archives.is_empty(),
        "expected at least one compiled static library in {out_dir}"
    );

    const FORBIDDEN_SYMBOL_SUBSTRINGS: &[&str] = &[
        "keystore",
        "signer",
        "mnemonic",
        "sign_transaction",
        "export_key",
        "private_key",
        "decrypt_keystore",
    ];

    for archive in archives {
        let output = std::process::Command::new("nm")
            .arg(&archive)
            .output()
            .unwrap_or_else(|e| panic!("running nm on {}: {e}", archive.display()));
        let symbols = String::from_utf8_lossy(&output.stdout).to_lowercase();
        for forbidden in FORBIDDEN_SYMBOL_SUBSTRINGS {
            assert!(
                !symbols.contains(forbidden),
                "{} has a symbol matching forbidden substring {forbidden:?}",
                archive.display()
            );
        }
    }
}
