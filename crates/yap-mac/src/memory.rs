//! Best-effort memory relief for macOS idle periods (`malloc_zone_pressure_relief`).

/// Releases unused heap pages back to macOS when idle (no-op on non-macOS hosts).
pub fn trim_process_memory() {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn yap_mac_trim_memory();
        }
        // SAFETY: Calls macOS libc `malloc_zone_pressure_relief(NULL, 0)` with no borrowed pointers.
        unsafe {
            yap_mac_trim_memory();
        }
    }
}
