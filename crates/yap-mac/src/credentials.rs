//! macOS Keychain secret store (`SecItemAdd` / `SecItemCopyMatching` / `SecItemDelete`).
//!
//! Privacy invariant: secrets are NEVER written to plaintext files, SQLite, or logs.
//! Temporary secret buffers are zeroized on drop.

use yap_core::identity::APP_ID;
use yap_core::traits::{SecretStore, YapError, ZeroizingString};

/// Secret store backed by macOS Keychain (`kSecClassGenericPassword`).
#[derive(Debug, Clone)]
pub struct MacSecretStore {
    service: String,
}

impl Default for MacSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl MacSecretStore {
    /// Creates a store using Yap's canonical bundle identifier (`APP_ID`).
    #[must_use]
    pub fn new() -> Self {
        Self {
            service: APP_ID.to_owned(),
        }
    }

    /// Creates a store with a custom Keychain service name (for isolated tests).
    #[must_use]
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    /// Returns the Keychain service name.
    #[must_use]
    pub fn service(&self) -> &str {
        &self.service
    }

    /// Validates and trims a Keychain account key name.
    pub fn account_name(key: &str) -> Result<String, YapError> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return Err(YapError::SecretStoreError(
                "credential key must not be empty".into(),
            ));
        }
        Ok(trimmed.to_owned())
    }
}

#[cfg(target_os = "macos")]
mod mac_impl {
    use super::*;
    use std::ffi::{c_char, CString};
    use zeroize::Zeroize;

    extern "C" {
        fn yap_mac_keychain_set(
            service_utf8: *const c_char,
            account_utf8: *const c_char,
            value_ptr: *const u8,
            value_len: usize,
        ) -> i32;
        fn yap_mac_keychain_get(
            service_utf8: *const c_char,
            account_utf8: *const c_char,
            out_buf: *mut *mut u8,
            out_len: *mut usize,
        ) -> i32;
        fn yap_mac_keychain_delete(service_utf8: *const c_char, account_utf8: *const c_char)
            -> i32;
        fn yap_mac_free_zeroed(ptr: *mut u8, len: usize);
    }

    impl SecretStore for MacSecretStore {
        fn set_secret(&self, key: &str, value: &str) -> Result<(), YapError> {
            let account = Self::account_name(key)?;
            if value.is_empty() {
                return Err(YapError::SecretStoreError(
                    "credential value must not be empty".into(),
                ));
            }
            let c_service = CString::new(self.service.as_str())
                .map_err(|_| YapError::SecretStoreError("invalid keychain service name".into()))?;
            let c_account = CString::new(account.as_str())
                .map_err(|_| YapError::SecretStoreError("invalid keychain account name".into()))?;
            let mut bytes = value.as_bytes().to_vec();
            // SAFETY: Valid NUL-terminated strings and byte slice for the duration of the call.
            let status = unsafe {
                yap_mac_keychain_set(
                    c_service.as_ptr(),
                    c_account.as_ptr(),
                    bytes.as_ptr(),
                    bytes.len(),
                )
            };
            bytes.zeroize();
            if status == 0 {
                Ok(())
            } else {
                Err(YapError::SecretStoreError(format!(
                    "Keychain set failed (OSStatus {status})"
                )))
            }
        }

        fn get_secret(&self, key: &str) -> Result<Option<ZeroizingString>, YapError> {
            let account = Self::account_name(key)?;
            let c_service = CString::new(self.service.as_str())
                .map_err(|_| YapError::SecretStoreError("invalid keychain service name".into()))?;
            let c_account = CString::new(account.as_str())
                .map_err(|_| YapError::SecretStoreError("invalid keychain account name".into()))?;
            let mut out_ptr: *mut u8 = std::ptr::null_mut();
            let mut out_len: usize = 0;
            // SAFETY: Valid NUL-terminated strings and writable out pointers.
            let status = unsafe {
                yap_mac_keychain_get(
                    c_service.as_ptr(),
                    c_account.as_ptr(),
                    &mut out_ptr,
                    &mut out_len,
                )
            };
            if status == 1 {
                return Ok(None);
            }
            if status != 0 {
                if !out_ptr.is_null() {
                    unsafe { yap_mac_free_zeroed(out_ptr, out_len) };
                }
                return Err(YapError::SecretStoreError(format!(
                    "Keychain read failed (OSStatus {status})"
                )));
            }
            if out_ptr.is_null() || out_len == 0 {
                if !out_ptr.is_null() {
                    unsafe { yap_mac_free_zeroed(out_ptr, out_len) };
                }
                return Ok(None);
            }
            // SAFETY: `out_ptr` owns `out_len` initialized bytes allocated by the bridge.
            let mut buf = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
            unsafe { yap_mac_free_zeroed(out_ptr, out_len) };
            let decoded = String::from_utf8(std::mem::take(&mut buf)).map_err(|_| {
                YapError::SecretStoreError("Keychain entry is not valid UTF-8".into())
            })?;
            Ok(Some(ZeroizingString::new(decoded)))
        }

        fn delete_secret(&self, key: &str) -> Result<(), YapError> {
            let account = Self::account_name(key)?;
            let c_service = CString::new(self.service.as_str())
                .map_err(|_| YapError::SecretStoreError("invalid keychain service name".into()))?;
            let c_account = CString::new(account.as_str())
                .map_err(|_| YapError::SecretStoreError("invalid keychain account name".into()))?;
            // SAFETY: Valid NUL-terminated strings.
            let status = unsafe { yap_mac_keychain_delete(c_service.as_ptr(), c_account.as_ptr()) };
            if status == 0 {
                Ok(())
            } else {
                Err(YapError::SecretStoreError(format!(
                    "Keychain delete failed (OSStatus {status})"
                )))
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl SecretStore for MacSecretStore {
    fn set_secret(&self, key: &str, value: &str) -> Result<(), YapError> {
        let _ = (Self::account_name(key)?, value);
        Err(YapError::Unsupported(
            "macOS Keychain is only available on macOS".into(),
        ))
    }

    fn get_secret(&self, key: &str) -> Result<Option<ZeroizingString>, YapError> {
        let _ = Self::account_name(key)?;
        Err(YapError::Unsupported(
            "macOS Keychain is only available on macOS".into(),
        ))
    }

    fn delete_secret(&self, key: &str) -> Result<(), YapError> {
        let _ = Self::account_name(key)?;
        Err(YapError::Unsupported(
            "macOS Keychain is only available on macOS".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_account_name_and_service_default() {
        let store = MacSecretStore::new();
        assert_eq!(store.service(), APP_ID);
        assert_eq!(
            MacSecretStore::account_name("  groq_api_key ").unwrap(),
            "groq_api_key"
        );
        assert!(MacSecretStore::account_name("   ").is_err());
    }
}
