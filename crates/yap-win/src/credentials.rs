//! Windows Credential Manager secret store (`CredReadW` / `CredWriteW` / `CredDeleteW`).
//!
//! Secrets are never written to disk files, SQLite, or logs, and temporary buffers
//! are zeroized on drop.

use yap_core::identity::CREDENTIAL_PREFIX;
use yap_core::traits::{SecretStore, YapError, ZeroizingString};
use zeroize::Zeroize;

/// Maximum credential blob size supported by Windows Credential Manager (`CRED_MAX_CREDENTIAL_BLOB_SIZE`).
const MAX_CREDENTIAL_BLOB_BYTES: usize = 5 * 512;

/// Secret store backed by Windows Credential Manager (`CRED_TYPE_GENERIC`).
#[derive(Debug, Clone)]
pub struct WindowsSecretStore {
    prefix: String,
}

impl Default for WindowsSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsSecretStore {
    /// Creates a store using Yap's canonical `CREDENTIAL_PREFIX`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            prefix: CREDENTIAL_PREFIX.to_owned(),
        }
    }

    /// Creates a store with a custom target prefix (useful for isolated tests).
    #[must_use]
    pub fn with_prefix(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
        }
    }

    /// Formats the Windows Credential Manager target name as `<prefix>:<key>`.
    pub fn target_name(&self, key: &str) -> Result<String, YapError> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return Err(YapError::SecretStoreError(
                "credential key must not be empty".into(),
            ));
        }
        Ok(format!("{}:{trimmed}", self.prefix))
    }
}

/// Wrapper that ensures a `Vec<u8>` buffer is zeroized when dropped.
struct ZeroizeBytesGuard(Vec<u8>);

impl Drop for ZeroizeBytesGuard {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ffi::c_void;
    use std::ptr;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_NOT_FOUND, WIN32_ERROR};
    use windows::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
        CRED_TYPE_GENERIC,
    };
    use yap_core::identity::APP_NAME;

    struct CredFreeGuard(*mut CREDENTIALW);

    impl Drop for CredFreeGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was allocated by `CredReadW` and has not been freed yet.
                unsafe {
                    CredFree(self.0.cast::<c_void>());
                }
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn is_not_found(err: &windows::core::Error) -> bool {
        WIN32_ERROR::from_error(err) == Some(ERROR_NOT_FOUND)
    }

    fn sanitize_win_err(op: &str, err: &windows::core::Error) -> YapError {
        YapError::SecretStoreError(format!(
            "{op} failed (HRESULT 0x{:08X})",
            err.code().0 as u32
        ))
    }

    pub(super) fn read_secret(target: &str) -> Result<Option<ZeroizingString>, YapError> {
        let target_w = to_wide_null(target);
        let mut cred_ptr: *mut CREDENTIALW = ptr::null_mut();

        // SAFETY: `target_w` is null-terminated UTF-16 and `cred_ptr` is a valid out-pointer.
        let result = unsafe {
            CredReadW(
                PCWSTR(target_w.as_ptr()),
                CRED_TYPE_GENERIC,
                Some(0),
                &mut cred_ptr,
            )
        };

        if let Err(err) = result {
            if is_not_found(&err) {
                return Ok(None);
            }
            return Err(sanitize_win_err("CredReadW", &err));
        }

        let _guard = CredFreeGuard(cred_ptr);
        if cred_ptr.is_null() {
            return Ok(None);
        }

        // SAFETY: `CredReadW` succeeded and initialized `*cred_ptr`.
        let cred = unsafe { &*cred_ptr };
        let blob_len = cred.CredentialBlobSize as usize;
        if blob_len == 0 || cred.CredentialBlob.is_null() {
            return Ok(Some(ZeroizingString::new(String::new())));
        }

        // SAFETY: `CredentialBlob` points to `CredentialBlobSize` readable bytes owned by `cred_ptr`.
        let slice = unsafe { std::slice::from_raw_parts(cred.CredentialBlob, blob_len) };
        let mut copy = ZeroizeBytesGuard(slice.to_vec());
        let text = match String::from_utf8(std::mem::take(&mut copy.0)) {
            Ok(s) => s,
            Err(err) => {
                let mut bad_bytes = err.into_bytes();
                bad_bytes.zeroize();
                return Err(YapError::SecretStoreError(
                    "stored credential is not valid UTF-8".into(),
                ));
            }
        };
        Ok(Some(ZeroizingString::new(text)))
    }

    pub(super) fn write_secret(target: &str, value: &str) -> Result<(), YapError> {
        let mut blob = ZeroizeBytesGuard(value.as_bytes().to_vec());
        if blob.0.len() > MAX_CREDENTIAL_BLOB_BYTES {
            return Err(YapError::SecretStoreError(format!(
                "secret exceeds Windows Credential Manager limit ({MAX_CREDENTIAL_BLOB_BYTES} bytes)"
            )));
        }

        let mut target_w = to_wide_null(target);
        let mut user_w = to_wide_null(APP_NAME);

        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target_w.as_mut_ptr()),
            CredentialBlobSize: blob.0.len() as u32,
            CredentialBlob: if blob.0.is_empty() {
                ptr::null_mut()
            } else {
                blob.0.as_mut_ptr()
            },
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: PWSTR(user_w.as_mut_ptr()),
            ..Default::default()
        };

        // SAFETY: All pointers in `cred` remain valid and non-dangling across the `CredWriteW` call.
        unsafe { CredWriteW(&cred, 0) }.map_err(|err| sanitize_win_err("CredWriteW", &err))
    }

    pub(super) fn delete_secret(target: &str) -> Result<(), YapError> {
        let target_w = to_wide_null(target);

        // SAFETY: `target_w` is null-terminated UTF-16.
        let result = unsafe { CredDeleteW(PCWSTR(target_w.as_ptr()), CRED_TYPE_GENERIC, Some(0)) };
        if let Err(err) = result {
            if is_not_found(&err) {
                return Ok(());
            }
            return Err(sanitize_win_err("CredDeleteW", &err));
        }
        Ok(())
    }
}

impl SecretStore for WindowsSecretStore {
    fn get_secret(&self, key: &str) -> Result<Option<ZeroizingString>, YapError> {
        let target = self.target_name(key)?;
        #[cfg(windows)]
        {
            win_impl::read_secret(&target)
        }
        #[cfg(not(windows))]
        {
            let _ = target;
            Err(YapError::Unsupported(
                "Windows Credential Manager is only available on Windows".into(),
            ))
        }
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), YapError> {
        let target = self.target_name(key)?;
        #[cfg(windows)]
        {
            win_impl::write_secret(&target, value)
        }
        #[cfg(not(windows))]
        {
            let _ = (target, value);
            Err(YapError::Unsupported(
                "Windows Credential Manager is only available on Windows".into(),
            ))
        }
    }

    fn delete_secret(&self, key: &str) -> Result<(), YapError> {
        let target = self.target_name(key)?;
        #[cfg(windows)]
        {
            win_impl::delete_secret(&target)
        }
        #[cfg(not(windows))]
        {
            let _ = target;
            Err(YapError::Unsupported(
                "Windows Credential Manager is only available on Windows".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct CleanupGuard {
        store: WindowsSecretStore,
        key: String,
    }

    impl Drop for CleanupGuard {
        fn drop(&mut self) {
            let _ = self.store.delete_secret(&self.key);
        }
    }

    fn unique_test_key(label: &str) -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        format!("yap_test_{label}_{}_{nanos}", std::process::id())
    }

    #[test]
    fn target_name_uses_credential_prefix() {
        let store = WindowsSecretStore::new();
        let target = store
            .target_name("groq_api_key")
            .expect("valid key should format target name");
        assert_eq!(target, format!("{CREDENTIAL_PREFIX}:groq_api_key"));
    }

    #[test]
    fn target_name_rejects_empty_key() {
        let store = WindowsSecretStore::new();
        assert!(store.target_name("").is_err());
        assert!(store.target_name("   ").is_err());
    }

    #[test]
    fn set_secret_rejects_oversized_blob_without_leaking_secret() {
        let store = WindowsSecretStore::new();
        let oversized = "X".repeat(MAX_CREDENTIAL_BLOB_BYTES + 1);
        let err = store
            .set_secret("yap_test_oversized_unused", &oversized)
            .expect_err("oversized secret should be rejected");
        let msg = err.to_string();
        assert!(!msg.contains("XXXX"));
    }

    #[test]
    fn secret_store_round_trip_write_read_overwrite_delete() {
        let store = WindowsSecretStore::new();
        let key = unique_test_key("roundtrip");
        let _guard = CleanupGuard {
            store: store.clone(),
            key: key.clone(),
        };

        assert_eq!(
            store.get_secret(&key).expect("initial read should succeed"),
            None
        );

        let initial_secret = "gsk_test_secret_12345_नमस्ते";
        store
            .set_secret(&key, initial_secret)
            .expect("set_secret should succeed");

        let read_back = store
            .get_secret(&key)
            .expect("read after write should succeed")
            .expect("secret should exist after write");
        assert_eq!(read_back.as_str(), initial_secret);

        let updated_secret = "gsk_test_updated_67890";
        store
            .set_secret(&key, updated_secret)
            .expect("overwrite should succeed");

        let read_updated = store
            .get_secret(&key)
            .expect("read after overwrite should succeed")
            .expect("updated secret should exist");
        assert_eq!(read_updated.as_str(), updated_secret);

        store
            .delete_secret(&key)
            .expect("delete_secret should succeed");
        assert_eq!(
            store
                .get_secret(&key)
                .expect("read after delete should succeed"),
            None
        );

        // Deleting a missing key should be idempotent.
        store
            .delete_secret(&key)
            .expect("second delete should succeed idempotently");
    }
}
