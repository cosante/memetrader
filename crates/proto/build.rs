//! Compiles the `.proto` files under the workspace-root `protos/` tree
//! into Rust, via `tonic-build` (which wraps `prost-build`). Re-runs
//! whenever a `.proto` file changes. See `protos/README.md` for the
//! source tree and `src/lib.rs` for where the generated modules land.

use std::path::{Path, PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = crate_dir
        .parent() // crates/
        .and_then(Path::parent) // workspace root
        .expect("crates/proto has two parent directories: crates/ and the workspace root")
        .to_path_buf();
    let protos_dir = workspace_root.join("protos");

    let protos = [
        protos_dir.join("internal/events.proto"),
        protos_dir.join("vendor/jito/bundle.proto"),
        protos_dir.join("vendor/yellowstone/extras.proto"),
    ];

    for proto in &protos {
        println!("cargo:rerun-if-changed={}", proto.display());
    }
    // Catches a renamed/added/removed file under the tree even before a
    // new path is added to the list above.
    println!("cargo:rerun-if-changed={}", protos_dir.display());

    // No `.proto` file here defines a `service`, so client/server codegen
    // is switched off — this crate only wants the message structs.
    tonic_build::configure()
        .build_server(false)
        .build_client(false)
        .compile_protos(&protos, &[protos_dir])?;

    Ok(())
}
