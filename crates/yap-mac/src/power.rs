//! macOS sleep/resume power monitor (`NSWorkspaceWillSleepNotification` / `DidWakeNotification`).

use std::sync::mpsc::Receiver;

use yap_core::traits::YapError;

/// Sleep/resume lifecycle notifications matching `yap-win::power::PowerEvent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerEvent {
    Suspending,
    Resumed,
}

#[cfg(target_os = "macos")]
mod mac_impl {
    use super::*;
    use std::ffi::c_void;
    use std::sync::mpsc::{sync_channel, SyncSender};

    type YapMacPowerCallback = extern "C" fn(suspending: bool, user_data: *mut c_void);

    extern "C" {
        fn yap_mac_power_start(
            callback: YapMacPowerCallback,
            user_data: *mut c_void,
        ) -> *mut c_void;
        fn yap_mac_power_stop(handle: *mut c_void);
    }

    extern "C" fn on_power_event(suspending: bool, user_data: *mut c_void) {
        if user_data.is_null() {
            return;
        }
        // SAFETY: `user_data` points to `SyncSender<PowerEvent>` until `yap_mac_power_stop`.
        let sender = unsafe { &*(user_data.cast::<SyncSender<PowerEvent>>()) };
        let event = if suspending {
            PowerEvent::Suspending
        } else {
            PowerEvent::Resumed
        };
        let _ = sender.try_send(event);
    }

    pub struct MacPowerHandle {
        bridge_handle: *mut c_void,
        sender_ptr: *mut SyncSender<PowerEvent>,
    }

    unsafe impl Send for MacPowerHandle {}

    impl MacPowerHandle {
        pub fn start() -> Result<(Self, Receiver<PowerEvent>), YapError> {
            let (tx, rx) = sync_channel(16);
            let sender_ptr = Box::into_raw(Box::new(tx));
            // SAFETY: `sender_ptr` stays valid until `yap_mac_power_stop` returns.
            let bridge_handle = unsafe { yap_mac_power_start(on_power_event, sender_ptr.cast()) };
            if bridge_handle.is_null() {
                unsafe { drop(Box::from_raw(sender_ptr)) };
                return Err(YapError::Unsupported(
                    "Failed to register macOS sleep/wake observer".into(),
                ));
            }
            Ok((
                Self {
                    bridge_handle,
                    sender_ptr,
                },
                rx,
            ))
        }
    }

    impl Drop for MacPowerHandle {
        fn drop(&mut self) {
            if !self.bridge_handle.is_null() {
                unsafe { yap_mac_power_stop(self.bridge_handle) };
                self.bridge_handle = std::ptr::null_mut();
            }
            if !self.sender_ptr.is_null() {
                unsafe { drop(Box::from_raw(self.sender_ptr)) };
                self.sender_ptr = std::ptr::null_mut();
            }
        }
    }
}

/// Owned handle to Yap's macOS sleep/resume power monitor.
pub struct PowerMonitor {
    #[cfg(target_os = "macos")]
    _inner: mac_impl::MacPowerHandle,
}

impl PowerMonitor {
    pub fn start_default() -> Result<(Self, Receiver<PowerEvent>), YapError> {
        #[cfg(target_os = "macos")]
        {
            let (inner, rx) = mac_impl::MacPowerHandle::start()?;
            Ok((Self { _inner: inner }, rx))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(YapError::Unsupported(
                "macOS power monitor is only available on macOS".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_event_variants_are_distinct() {
        assert_ne!(PowerEvent::Suspending, PowerEvent::Resumed);
    }
}
