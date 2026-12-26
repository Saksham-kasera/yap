//! Windows power-state (`WM_POWERBROADCAST`) monitor and foreground-window metadata helpers.

use std::sync::mpsc::Receiver;

use yap_core::traits::YapError;

const PBT_APMSUSPEND_VAL: usize = 0x0004;
const PBT_APMRESUMESUSPEND_VAL: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC_VAL: usize = 0x0012;

/// Sleep/resume lifecycle notifications emitted from `WM_POWERBROADCAST`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerEvent {
    Suspending,
    Resumed,
}

/// Lightweight metadata about the currently focused Windows foreground window.
///
/// Never includes window text, passwords, or screenshots.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ForegroundWindowInfo {
    pub window_handle: isize,
    pub process_id: u32,
    pub process_name: Option<String>,
}

/// Classifies a Win32 `WM_POWERBROADCAST` `wParam` into a `PowerEvent`.
#[must_use]
pub fn classify_power_broadcast(wparam: usize) -> Option<PowerEvent> {
    match wparam {
        PBT_APMSUSPEND_VAL => Some(PowerEvent::Suspending),
        PBT_APMRESUMEAUTOMATIC_VAL | PBT_APMRESUMESUSPEND_VAL => Some(PowerEvent::Resumed),
        _ => None,
    }
}

/// Extracts the executable filename (e.g., `"Code.exe"`) from a full Windows process path.
#[must_use]
pub fn extract_exe_name(full_path: &str) -> Option<String> {
    let trimmed = full_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let name = trimmed.rsplit(['\\', '/']).next()?;
    if name.is_empty() {
        None
    } else {
        Some(name.to_owned())
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{sync_channel, SyncSender};
    use std::sync::Mutex;
    use std::thread::{self, JoinHandle};

    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
        GetMessageW, GetWindowThreadProcessId, PostMessageW, PostQuitMessage, RegisterClassW,
        TranslateMessage, UnregisterClassW, HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE,
        WM_CLOSE, WM_DESTROY, WM_POWERBROADCAST, WNDCLASSW,
    };

    static POWER_SENDER: Mutex<Option<SyncSender<PowerEvent>>> = Mutex::new(None);
    static CLASS_COUNTER: AtomicU64 = AtomicU64::new(1);

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() && !self.0 .0.is_null() {
                // SAFETY: `self.0` is an owned Win32 kernel handle.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    pub(super) fn query_process_name(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        // SAFETY: Requests only limited query rights (no Administrator privilege required).
        let handle = HandleGuard(
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?,
        );

        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        // SAFETY: `buf` has capacity `len` UTF-16 code units.
        unsafe {
            QueryFullProcessImageNameW(
                handle.0,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        }
        .ok()?;

        let path = String::from_utf16_lossy(&buf[..len as usize]);
        extract_exe_name(&path)
    }

    pub(super) fn query_foreground_window_info() -> ForegroundWindowInfo {
        // SAFETY: `GetForegroundWindow` is safe to invoke from any thread.
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return ForegroundWindowInfo::default();
        }
        let mut pid = 0u32;
        // SAFETY: `hwnd` is non-null and `pid` is a valid out-pointer.
        let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };

        ForegroundWindowInfo {
            window_handle: hwnd.0 as isize,
            process_id: pid,
            process_name: query_process_name(pid),
        }
    }

    unsafe extern "system" fn power_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: WPARAM,
        l_param: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_POWERBROADCAST => {
                if let Some(event) = classify_power_broadcast(w_param.0) {
                    if let Ok(guard) = POWER_SENDER.try_lock() {
                        if let Some(tx) = guard.as_ref() {
                            let _ = tx.try_send(event);
                        }
                    }
                }
                LRESULT(1)
            }
            WM_CLOSE => {
                // SAFETY: Destroys this message-only window when shutdown is requested.
                let _ = unsafe { DestroyWindow(hwnd) };
                LRESULT(0)
            }
            WM_DESTROY => {
                // SAFETY: Exits the message loop on this thread.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) },
        }
    }

    pub(super) struct WinPowerInner {
        hwnd_raw: isize,
        join_handle: Option<JoinHandle<()>>,
    }

    impl WinPowerInner {
        pub(super) fn start(
            channel_capacity: usize,
        ) -> Result<(Self, Receiver<PowerEvent>), YapError> {
            let capacity = channel_capacity.max(1);
            let (tx, rx) = sync_channel::<PowerEvent>(capacity);
            let (ready_tx, ready_rx) = sync_channel::<Result<isize, String>>(1);

            {
                let mut slot = POWER_SENDER.lock().map_err(|_| {
                    YapError::HookError("power monitor sender mutex poisoned".into())
                })?;
                if slot.is_some() {
                    return Err(YapError::HookError(
                        "a power monitor instance is already active".into(),
                    ));
                }
                *slot = Some(tx);
            }

            let join_handle = thread::Builder::new()
                .name("yap-power-monitor".into())
                .spawn(move || {
                    let id = CLASS_COUNTER.fetch_add(1, Ordering::Relaxed);
                    let class_name: Vec<u16> = format!("YapPowerMonitorClass_{id}")
                        .encode_utf16()
                        .chain(std::iter::once(0))
                        .collect();

                    // SAFETY: `GetModuleHandleW(None)` returns the current executable module.
                    let hmodule = match unsafe { GetModuleHandleW(None) } {
                        Ok(m) => m,
                        Err(err) => {
                            let _ = ready_tx.send(Err(format!(
                                "GetModuleHandleW failed (HRESULT 0x{:08X})",
                                err.code().0 as u32
                            )));
                            return;
                        }
                    };
                    let hinstance = HINSTANCE(hmodule.0);

                    let wnd_class = WNDCLASSW {
                        lpfnWndProc: Some(power_wnd_proc),
                        hInstance: hinstance,
                        lpszClassName: PCWSTR(class_name.as_ptr()),
                        ..Default::default()
                    };

                    // SAFETY: `wnd_class` references a valid wndproc and null-terminated class name.
                    let atom = unsafe { RegisterClassW(&wnd_class) };
                    if atom == 0 {
                        let _ =
                            ready_tx.send(Err("RegisterClassW failed for power monitor".into()));
                        return;
                    }

                    // SAFETY: Creates a hidden message-only window (`HWND_MESSAGE`) that never
                    // appears on screen or steals focus.
                    let hwnd = unsafe {
                        CreateWindowExW(
                            WINDOW_EX_STYLE(0),
                            PCWSTR(class_name.as_ptr()),
                            PCWSTR::null(),
                            WINDOW_STYLE(0),
                            0,
                            0,
                            0,
                            0,
                            Some(HWND_MESSAGE),
                            None,
                            Some(hinstance),
                            None,
                        )
                    };

                    let hwnd = match hwnd {
                        Ok(h) => {
                            let _ = ready_tx.send(Ok(h.0 as isize));
                            h
                        }
                        Err(err) => {
                            let _ = unsafe {
                                UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(hinstance))
                            };
                            let _ = ready_tx.send(Err(format!(
                                "CreateWindowExW failed (HRESULT 0x{:08X})",
                                err.code().0 as u32
                            )));
                            return;
                        }
                    };

                    let mut msg = MSG::default();
                    // SAFETY: Standard Win32 message loop for the hidden message-only window.
                    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                        unsafe {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }

                    let _ = hwnd;
                    // SAFETY: Window has been destroyed; unregister our unique class name.
                    let _ =
                        unsafe { UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(hinstance)) };
                })
                .map_err(|err| {
                    clear_power_sender();
                    YapError::HookError(format!("failed to spawn power monitor thread: {err}"))
                })?;

            match ready_rx.recv() {
                Ok(Ok(hwnd_raw)) => Ok((
                    Self {
                        hwnd_raw,
                        join_handle: Some(join_handle),
                    },
                    rx,
                )),
                Ok(Err(msg)) => {
                    clear_power_sender();
                    let _ = join_handle.join();
                    Err(YapError::HookError(msg))
                }
                Err(_) => {
                    clear_power_sender();
                    let _ = join_handle.join();
                    Err(YapError::HookError(
                        "power monitor thread exited before initialization completed".into(),
                    ))
                }
            }
        }
    }

    impl Drop for WinPowerInner {
        fn drop(&mut self) {
            clear_power_sender();
            if self.hwnd_raw != 0 {
                let hwnd = HWND(self.hwnd_raw as *mut std::ffi::c_void);
                // SAFETY: Posting `WM_CLOSE` triggers `DestroyWindow` -> `PostQuitMessage`.
                let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            if let Some(handle) = self.join_handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn clear_power_sender() {
        if let Ok(mut slot) = POWER_SENDER.lock() {
            *slot = None;
        }
    }
}

/// Queries the executable basename (e.g., `"WindowsTerminal.exe"`) for a given Win32 PID.
#[must_use]
pub fn process_name_for_pid(pid: u32) -> Option<String> {
    #[cfg(windows)]
    {
        win_impl::query_process_name(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// Captures the current foreground `HWND`, PID, and process executable basename.
#[must_use]
pub fn foreground_window_info() -> ForegroundWindowInfo {
    #[cfg(windows)]
    {
        win_impl::query_foreground_window_info()
    }
    #[cfg(not(windows))]
    {
        ForegroundWindowInfo::default()
    }
}

/// Background hidden message-only window (`HWND_MESSAGE`) listening for `WM_POWERBROADCAST`.
///
/// Cleanly destroys its message window and joins its thread on `Drop`.
pub struct PowerMonitor {
    #[cfg(windows)]
    _inner: win_impl::WinPowerInner,
    #[cfg(not(windows))]
    _private: (),
}

impl PowerMonitor {
    /// Starts the power monitor with a default bounded channel capacity (32).
    pub fn start_default() -> Result<(Self, Receiver<PowerEvent>), YapError> {
        Self::start(32)
    }

    /// Starts the power monitor on a lightweight background thread.
    pub fn start(channel_capacity: usize) -> Result<(Self, Receiver<PowerEvent>), YapError> {
        #[cfg(windows)]
        {
            let (inner, rx) = win_impl::WinPowerInner::start(channel_capacity)?;
            Ok((Self { _inner: inner }, rx))
        }
        #[cfg(not(windows))]
        {
            let _ = channel_capacity;
            Err(YapError::Unsupported(
                "WM_POWERBROADCAST monitor is only available on Windows".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_suspend_and_resume_power_broadcasts() {
        assert_eq!(
            classify_power_broadcast(0x0004),
            Some(PowerEvent::Suspending)
        ); // PBT_APMSUSPEND
        assert_eq!(classify_power_broadcast(0x0012), Some(PowerEvent::Resumed)); // PBT_APMRESUMEAUTOMATIC
        assert_eq!(classify_power_broadcast(0x0007), Some(PowerEvent::Resumed)); // PBT_APMRESUMESUSPEND
        assert_eq!(classify_power_broadcast(0x000A), None); // PBT_APMPOWERSTATUSCHANGE
    }

    #[test]
    fn extracts_exe_name_from_windows_paths() {
        assert_eq!(
            extract_exe_name(r"C:\Program Files\Microsoft VS Code\Code.exe"),
            Some("Code.exe".to_owned())
        );
        assert_eq!(
            extract_exe_name(r"C:\Windows\System32\notepad.exe"),
            Some("notepad.exe".to_owned())
        );
        assert_eq!(
            extract_exe_name("WindowsTerminal.exe"),
            Some("WindowsTerminal.exe".to_owned())
        );
        assert_eq!(extract_exe_name(""), None);
        assert_eq!(extract_exe_name("   "), None);
        assert_eq!(extract_exe_name(r"C:\trailing\slash\"), None);
    }

    #[test]
    fn queries_current_process_name_by_pid() {
        let current_pid = std::process::id();
        let exe = process_name_for_pid(current_pid).expect("current process should have exe name");
        assert!(
            exe.to_ascii_lowercase().ends_with(".exe"),
            "expected .exe basename, got {exe}"
        );
    }

    #[test]
    fn power_monitor_starts_and_shuts_down_cleanly() {
        let (monitor, _rx) =
            PowerMonitor::start_default().expect("power monitor should start cleanly");
        drop(monitor);
    }
}
