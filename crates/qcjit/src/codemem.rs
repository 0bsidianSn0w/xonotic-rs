//! Executable memory for generated code: written once, then made read+execute (never writable and
//! executable at the same time).

pub struct CodeMem {
    ptr: *mut u8,
    len: usize,
}

// The mapping is immutable after creation, so it can be shared between threads.
unsafe impl Send for CodeMem {}
unsafe impl Sync for CodeMem {}

impl CodeMem {
    pub fn new(code: &[u8]) -> Result<CodeMem, String> {
        let len = code.len().max(1);
        // SAFETY: anonymous private mapping, checked for failure; we copy within its bounds.
        unsafe {
            let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0);
            if p == libc::MAP_FAILED {
                return Err("mmap failed".into());
            }
            std::ptr::copy_nonoverlapping(code.as_ptr(), p as *mut u8, code.len());
            if libc::mprotect(p, len, libc::PROT_READ | libc::PROT_EXEC) != 0 {
                libc::munmap(p, len);
                return Err("mprotect failed".into());
            }
            Ok(CodeMem { ptr: p as *mut u8, len })
        }
    }
    pub fn base(&self) -> usize {
        self.ptr as usize
    }
}

impl Drop for CodeMem {
    fn drop(&mut self) {
        // SAFETY: we own this mapping; nothing may run code from it after the handle is freed.
        unsafe {
            libc::munmap(self.ptr as *mut libc::c_void, self.len);
        }
    }
}
