//! API keys and tokens, stored outside the configuration file.
//!
//! Secrets live in their own file, so config.json holds only instance URLs and
//! roles and can be shared with a colleague without redaction.
//!
//! Values are encrypted at rest where the platform offers it without a system
//! dependency. On Windows that is DPAPI, which derives the key from the
//! logged-in account, so a copied secrets file is useless elsewhere. On other
//! platforms values are stored in plaintext in an owner-only file and
//! `encrypted()` says so — the UI surfaces that rather than implying protection
//! that is not there.
//!
//! Secret names are chosen by the caller: `config` owns them, because it owns
//! what an instance is called. This module stays a plain keyed store.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const SCHEME_PLAIN: &str = "plaintext";

#[cfg(windows)]
const SCHEME: &str = "dpapi";
#[cfg(not(windows))]
const SCHEME: &str = SCHEME_PLAIN;

/// A set of named secrets persisted to disk.
pub struct Store {
    path: PathBuf,
    values: RwLock<BTreeMap<String, String>>,
}

/// The on-disk format. `scheme` records which mechanism protected the values,
/// so a file written on one platform is diagnosed rather than mis-decoded.
#[derive(Serialize, Deserialize, Default)]
struct StoredFile {
    #[serde(default)]
    scheme: String,
    #[serde(default)]
    values: BTreeMap<String, String>,
}

/// The secrets file location for a configuration directory.
pub fn path(config_dir: &Path) -> PathBuf {
    config_dir.join("secrets.json")
}

/// Whether values are encrypted at rest on this platform.
pub fn encrypted() -> bool {
    SCHEME != SCHEME_PLAIN
}

/// The at-rest protection in use, for display in the UI.
pub fn scheme() -> &'static str {
    SCHEME
}

impl Store {
    /// Loads the store, empty when the file does not exist.
    ///
    /// A value that fails to decrypt is dropped rather than failing the whole
    /// load: that happens when the file was copied from another account, and
    /// the right outcome is an empty field to refill, not a tool that will not
    /// start.
    pub fn open(config_dir: &Path) -> Result<Store> {
        let path = path(config_dir);
        let mut values = BTreeMap::new();
        match std::fs::read(&path) {
            Ok(raw) => {
                let file: StoredFile =
                    serde_json::from_slice(&raw).with_context(|| format!("parsing {}", path.display()))?;
                for (name, stored) in file.values {
                    if let Ok(plain) = unprotect(&stored, &file.scheme) {
                        values.insert(name, plain);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        }
        Ok(Store { path, values: RwLock::new(values) })
    }

    /// A store that only lives in memory, for tests.
    pub fn in_memory() -> Store {
        Store { path: PathBuf::new(), values: RwLock::new(BTreeMap::new()) }
    }

    pub fn get(&self, name: &str) -> Option<String> {
        self.values.read().unwrap().get(name).filter(|v| !v.is_empty()).cloned()
    }

    /// Stores a secret. An empty value deletes it, which is what an emptied
    /// field in the settings should mean.
    pub fn set(&self, name: &str, value: &str) {
        let mut values = self.values.write().unwrap();
        if value.is_empty() {
            values.remove(name);
        } else {
            values.insert(name.to_string(), value.to_string());
        }
    }

    pub fn delete(&self, name: &str) {
        self.values.write().unwrap().remove(name);
    }

    /// The stored secret names, sorted. The values never leave by this route.
    pub fn names(&self) -> Vec<String> {
        self.values.read().unwrap().keys().cloned().collect()
    }

    /// Encrypts and writes the store with owner-only permissions.
    pub fn save(&self) -> Result<()> {
        let values = self.values.read().unwrap();
        let mut file = StoredFile { scheme: SCHEME.into(), values: BTreeMap::new() };
        for (name, plain) in values.iter() {
            let stored = protect(plain).with_context(|| format!("protecting secret {name:?}"))?;
            file.values.insert(name.clone(), stored);
        }
        let mut raw = serde_json::to_vec_pretty(&file)?;
        raw.push(b'\n');
        crate::config::write_private(&self.path, &raw)
    }
}

impl crate::config::Secrets for Store {
    fn get(&self, name: &str) -> Option<String> {
        Store::get(self, name)
    }
}

#[cfg(not(windows))]
fn protect(plain: &str) -> Result<String> {
    Ok(plain.to_string())
}

#[cfg(not(windows))]
fn unprotect(stored: &str, scheme: &str) -> Result<String> {
    // A blob written by DPAPI cannot be read here. Failing makes the loader
    // drop the entry, leaving an empty field to refill rather than a garbled
    // key that would fail authentication confusingly.
    if scheme != SCHEME_PLAIN && !stored.is_empty() {
        anyhow::bail!("secret was encrypted with {scheme}, which this platform cannot read");
    }
    Ok(stored.to_string())
}

#[cfg(windows)]
mod dpapi {
    use anyhow::{Result, bail};
    use base64::Engine;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: DPAPI allocated cbData bytes at pbData with LocalAlloc.
        let out = unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec() };
        unsafe { LocalFree(blob.pbData as _) };
        out
    }

    /// Encrypts under the current user account, so the blob cannot be read by
    /// another account or on another machine. UI_FORBIDDEN because this runs
    /// on a server task where a modal prompt would hang with nobody to see it.
    pub fn protect(plain: &str) -> Result<String> {
        if plain.is_empty() {
            return Ok(String::new());
        }
        let input = CRYPT_INTEGER_BLOB { cbData: plain.len() as u32, pbData: plain.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        let ok = unsafe {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            bail!("CryptProtectData: {}", std::io::Error::last_os_error());
        }
        Ok(base64::engine::general_purpose::STANDARD.encode(take(output)))
    }

    /// A value stored in plaintext by another platform is returned as is, so a
    /// configuration directory synced from macOS still works.
    pub fn unprotect(stored: &str, scheme: &str) -> Result<String> {
        if stored.is_empty() || scheme == super::SCHEME_PLAIN {
            return Ok(stored.to_string());
        }
        let encrypted = base64::engine::general_purpose::STANDARD.decode(stored)?;
        if encrypted.is_empty() {
            return Ok(String::new());
        }
        let input = CRYPT_INTEGER_BLOB { cbData: encrypted.len() as u32, pbData: encrypted.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            bail!("CryptUnprotectData: {}", std::io::Error::last_os_error());
        }
        Ok(String::from_utf8(take(output))?)
    }
}

#[cfg(windows)]
use dpapi::{protect, unprotect};

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("legato-secret-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_saved_store_reads_back() {
        let dir = temp_dir("roundtrip");
        let s = Store::open(&dir).unwrap();
        s.set("instance:dev:apiKey", "k1");
        s.set("gitlab:token", "t1");
        s.set("gone", "");
        s.save().unwrap();
        let again = Store::open(&dir).unwrap();
        assert_eq!(again.get("instance:dev:apiKey").as_deref(), Some("k1"));
        assert_eq!(again.names(), vec!["gitlab:token", "instance:dev:apiKey"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(path(&dir)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_foreign_blob_is_dropped_not_garbled() {
        let dir = temp_dir("foreign");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(path(&dir), r#"{"scheme":"dpapi","values":{"k":"AQAAANCMnd8B"}}"#).unwrap();
        let s = Store::open(&dir).unwrap();
        assert_eq!(s.get("k"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
