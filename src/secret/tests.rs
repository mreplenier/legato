//! secret_test.go, ported: the secrets store saved, reopened, and protected on
//! disk.

use super::*;

// Names are chosen by callers; these mirror the ones the configuration builds.
const DEV_KEY: &str = "instance:dev:apiKey";
const GITLAB_TOKEN: &str = "gitlab:token";

/// A directory of its own for one test, empty.
fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("legato-secret-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn a_saved_store_reads_back() {
    let dir = temp_dir("roundtrip");
    let s = Store::open(&dir).unwrap();
    s.set(DEV_KEY, "dkuapi-Zx91kQ2mNp7RvT4wLb8sYc3E");
    s.set(GITLAB_TOKEN, "glpat-abcdefghijklmnop");
    s.set("gone", "");
    s.save().unwrap();
    let again = Store::open(&dir).unwrap();
    assert_eq!(again.get(DEV_KEY).as_deref(), Some("dkuapi-Zx91kQ2mNp7RvT4wLb8sYc3E"));
    assert_eq!(again.get(GITLAB_TOKEN).as_deref(), Some("glpat-abcdefghijklmnop"));
    assert_eq!(again.names(), [GITLAB_TOKEN, DEV_KEY]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The whole point of DPAPI here is that the key is not sitting in the file in
/// readable form. Asserted rather than trusting the call succeeded.
#[cfg(windows)]
#[test]
fn a_secret_is_not_stored_in_plaintext_on_windows() {
    let dir = temp_dir("dpapi");
    let s = Store::open(&dir).unwrap();
    s.set(DEV_KEY, "dkuapi-SUPERSECRETVALUE-123456");
    s.save().unwrap();
    let raw = std::fs::read_to_string(path(&dir)).unwrap();
    assert!(!raw.contains("dkuapi-SUPERSECRETVALUE-123456"), "the API key appears verbatim in secrets.json — it is not encrypted");
    assert!(encrypted() && scheme() == "dpapi");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_empty_value_deletes_the_secret() {
    let dir = temp_dir("delete");
    let s = Store::open(&dir).unwrap();
    s.set(DEV_KEY, "something");
    s.set(DEV_KEY, "");
    assert_eq!(s.get(DEV_KEY), None, "setting an empty value should delete the secret");
    s.save().unwrap();
    assert_eq!(Store::open(&dir).unwrap().get(DEV_KEY), None, "the deletion should survive a reload");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_file_yields_an_empty_store() {
    let s = Store::open(&temp_dir("missing")).expect("opening a fresh directory");
    assert!(s.names().is_empty(), "want an empty store, got {:?}", s.names());
}

/// POSIX mode bits; on Windows the DPAPI encryption is the protection, and is
/// tested on its own.
#[cfg(unix)]
#[test]
fn the_secrets_file_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("mode");
    let s = Store::open(&dir).unwrap();
    s.set(GITLAB_TOKEN, "glpat-x");
    s.save().unwrap();
    let mode = std::fs::metadata(path(&dir)).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A secrets file copied from another user account cannot be decrypted. The
/// right outcome is an empty field to refill, not a refusal to start.
#[cfg(not(windows))]
#[test]
fn an_undecryptable_entry_is_dropped_not_fatal() {
    let dir = temp_dir("foreign");
    std::fs::create_dir_all(&dir).unwrap();
    // Valid base64, not a DPAPI blob.
    std::fs::write(path(&dir), r#"{"scheme":"dpapi","values":{"instance:dev:apiKey":"bm90LWEtcmVhbC1kcGFwaS1ibG9i"}}"#).unwrap();
    let s = Store::open(&dir).expect("an undecryptable entry is tolerated");
    assert_eq!(s.get(DEV_KEY), None, "an undecryptable entry should be dropped");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_malformed_file_is_reported() {
    let dir = temp_dir("malformed");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(path(&dir), "{not json").unwrap();
    assert!(Store::open(&dir).is_err(), "a malformed secrets file should be reported, not silently ignored");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn names_do_not_leak_values() {
    let s = Store::in_memory();
    s.set(DEV_KEY, "secret-value");
    for n in s.names() {
        assert!(!n.contains("secret-value"), "names() leaked a value: {n:?}");
    }
}
