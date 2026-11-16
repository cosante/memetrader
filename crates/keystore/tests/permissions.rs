//! A keystore path whose existing file is readable or writable by
//! anyone other than its owner must be refused outright, before any
//! passphrase or crypto work happens.

use keystore::{KeystoreError, KeystorePath};

fn unique_temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "memetrader-keystore-permissions-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time after epoch")
            .as_nanos()
    ))
}

#[cfg(unix)]
#[test]
fn refuses_world_readable_keystore_path() {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    let path = unique_temp_path("world-readable");
    {
        let mut f = std::fs::File::create(&path).expect("create a file at the path");
        f.write_all(b"not a real encrypted keystore blob")
            .expect("write placeholder bytes");
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))
        .expect("chmod to world-readable");

    let result = KeystorePath::new(&path);
    let _ = std::fs::remove_file(&path);

    assert!(
        matches!(result, Err(KeystoreError::InsecurePermissions(_))),
        "expected InsecurePermissions, got {result:?}"
    );
}

#[cfg(unix)]
#[test]
fn refuses_group_writable_keystore_path() {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    let path = unique_temp_path("group-writable");
    {
        let mut f = std::fs::File::create(&path).expect("create a file at the path");
        f.write_all(b"not a real encrypted keystore blob")
            .expect("write placeholder bytes");
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o620))
        .expect("chmod to group-writable");

    let result = KeystorePath::new(&path);
    let _ = std::fs::remove_file(&path);

    assert!(matches!(result, Err(KeystoreError::InsecurePermissions(_))));
}

#[cfg(unix)]
#[test]
fn accepts_owner_only_keystore_path() {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    let path = unique_temp_path("owner-only");
    {
        let mut f = std::fs::File::create(&path).expect("create a file at the path");
        f.write_all(b"not a real encrypted keystore blob")
            .expect("write placeholder bytes");
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
        .expect("chmod to owner-only");

    let result = KeystorePath::new(&path);
    let _ = std::fs::remove_file(&path);

    assert!(result.is_ok());
}

#[test]
fn accepts_a_path_with_nothing_on_disk_yet() {
    let path = unique_temp_path("not-yet-created");
    assert!(KeystorePath::new(&path).is_ok());
}
