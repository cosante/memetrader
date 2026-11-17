//! Build script for `cxx_hotpath`.
//!
//! With the `native` cargo feature off (the default — see this crate's
//! `Cargo.toml`), this script does nothing at all: no C++ source is
//! compiled, no C++ compiler is invoked, and nothing is linked. That is
//! what lets `cargo build/test/clippy` run across the whole workspace
//! with no C++ toolchain available.
//!
//! With `native` on, this script runs `cxx_build::bridge` over
//! `src/bridge.rs`'s `#[cxx::bridge]` module, compiles every `cpp/*.cpp`
//! file listed below against `include/` and `cpp/` as include
//! directories, and links the result into this crate as a static
//! library. `cxx_build` also emits the real `cargo:rerun-if-changed`
//! lines for the bridge file itself; the explicit lines below cover the
//! plain C++ sources and headers, which `cxx_build` does not know about
//! on its own.

use std::env;

const CPP_SOURCES: &[&str] = &[
    "cpp/util.cpp",
    "cpp/leader_cache.cpp",
    "cpp/tpu_quic_send.cpp",
    "cpp/shred_decode.cpp",
    "cpp/tick_batch_simd.cpp",
];

const WATCH_FILES: &[&str] = &[
    "include/hotpath.h",
    "cpp/util.h",
    "cpp/util.cpp",
    "cpp/leader_cache.h",
    "cpp/leader_cache.cpp",
    "cpp/tpu_quic_send.h",
    "cpp/tpu_quic_send.cpp",
    "cpp/shred_decode.h",
    "cpp/shred_decode.cpp",
    "cpp/tick_batch_simd.h",
    "cpp/tick_batch_simd.cpp",
];

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");

    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        // `native` feature is off: nothing to compile or link. This is
        // the default build, and the one every other crate's
        // `cargo build/test/clippy --workspace` run exercises.
        return;
    }

    let mut build = cxx_build::bridge("src/bridge.rs");
    build
        .include("include")
        .include("cpp")
        .flag_if_supported("-std=c++17")
        .flag_if_supported("-Wall")
        .flag_if_supported("-Wextra");
    for src in CPP_SOURCES {
        build.file(src);
    }
    build.compile("cxx_hotpath_cpp");

    for file in WATCH_FILES {
        println!("cargo:rerun-if-changed={file}");
    }

    // Exposes the compiled static library's path to this crate's own
    // integration tests (see `tests/no_secret_symbols.rs`), which, only
    // under the `native` feature, run a real `nm`/`objdump` symbol scan
    // over the actual compiled object — not just a source-text grep.
    if let Ok(out_dir) = env::var("OUT_DIR") {
        println!("cargo:rustc-env=CXX_HOTPATH_STATICLIB_DIR={out_dir}");
    }
}
