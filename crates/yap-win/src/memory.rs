//! Safe Windows process heap compaction and working-set trimming helpers.

/// Compacts the default process heap and asks Windows to trim unused pages from
/// the current process's working set back to the OS.
///
/// Safe to call when idle (e.g., after a dictation finishes, after Settings closes,
/// or after a local model worker unloads).
pub fn trim_process_memory() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetProcessHeap() -> isize;
            fn HeapCompact(h_heap: isize, dw_flags: u32) -> usize;
            fn GetCurrentProcess() -> isize;
            fn SetProcessWorkingSetSize(h_process: isize, dw_min: usize, dw_max: usize) -> i32;
        }

        // SAFETY: Standard Win32 self-process memory maintenance calls with no borrowed buffers.
        unsafe {
            let heap = GetProcessHeap();
            if heap != 0 {
                let _ = HeapCompact(heap, 0);
            }
            SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) != 0
        }
    }
    #[cfg(not(windows))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_process_memory_succeeds() {
        assert!(trim_process_memory());
    }
}
