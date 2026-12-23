// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c, engine/common.c, engine/com_infostring.c and engine/utf8lib.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Text functions behind the QuakeC string builtins and the console (the text part of the VM_* string builtins of
//! engine/prvm_cmds.c, the string helpers of engine/common.c, all of engine/com_infostring.c). The C keeps what is
//! about the VM: parameter fetching, tempstrings, memory, files, warnings. Here are only strings and buffers.
//!
//! Exact, with the C's truncation rules and its quirks (each noted where it lives). Where the C reads or writes
//! outside its buffers on strange input, these functions stop at the end of the buffer instead; that is noted too.
//!
//! What makes it faster than the C: runs of ordinary characters are found and copied at once instead of byte by
//! byte, nothing is measured twice, joins append at a known end, and whole ASCII strings skip the UTF-8 decoder.

/// lists of quoted strings inside one string (altstr_*)
pub mod altstr;
/// string buffers: sorting, joining, searching
pub mod bufstr;
/// upper and lower case
pub mod case;
/// color codes: removing them, lengths without them
pub mod color;
/// per-character conversions: strconv, URI escapes, hex, base64
pub mod convert;
/// \key\value strings
pub mod infostring;
/// ftos, padding, and the number formatting shared with sprintf
pub mod number;
/// strreplace and strireplace
pub mod replace;
/// substring, strstrofs, str2chr, chr2str
pub mod slice;
/// sprintf
pub mod sprintf;
/// tokenizebyseparator, COM_ReadAndTokenizeLine
pub mod tokenize;

use core::ffi::{c_char, c_int, c_void};

/// MAX_INPUTLINE, which is also VM_TEMPSTRING_MAXSIZE (prvm_cmds.c checks both)
pub const MAX_INPUTLINE: usize = 16384;

pub(crate) mod libc {
    use super::*;
    extern "C" {
        pub fn strlen(s: *const c_char) -> usize;
        pub fn strstr(s: *const c_char, find: *const c_char) -> *const c_char;
        pub fn strncmp(a: *const c_char, b: *const c_char, n: usize) -> c_int;
        pub fn qsort(base: *mut c_void, n: usize, size: usize, cmp: unsafe extern "C" fn(*const c_void, *const c_void) -> c_int);
    }
}

extern "C" {
    /// the engine's snprintf (common.c): always terminates, and prints a warning and returns -1 when it truncates
    pub(crate) fn dpsnprintf(buffer: *mut c_char, size: usize, format: *const c_char, ...) -> c_int;
    /// the warning of dp_strlcpy: `dst` holds what fitted into `size` bytes
    pub(crate) fn xrs_vmstr_truncated(func: *const c_char, size: usize, dst: *const c_char);
}

/// a C string without its terminator
///
/// # Safety
/// `s` is NUL-terminated and unchanged while the result is used.
#[inline]
pub(crate) unsafe fn bytes<'a>(s: *const c_char) -> &'a [u8] {
    core::slice::from_raw_parts(s as *const u8, libc::strlen(s))
}

/// index of the first byte that is `a` or `b`
#[inline]
pub(crate) fn find_either(s: &[u8], a: u8, b: u8) -> Option<usize> {
    let mut i = 0;
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use core::arch::x86_64::*;
        let (va, vb) = (_mm_set1_epi8(a as i8), _mm_set1_epi8(b as i8));
        while i + 16 <= s.len() {
            let x = _mm_loadu_si128(s.as_ptr().add(i) as *const __m128i);
            let m = _mm_movemask_epi8(_mm_or_si128(_mm_cmpeq_epi8(x, va), _mm_cmpeq_epi8(x, vb)));
            if m != 0 {
                return Some(i + m.trailing_zeros() as usize);
            }
            i += 16;
        }
    }
    while i < s.len() {
        if s[i] == a || s[i] == b {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// the first `n` bytes of `s` to `to`: most pieces are a few characters, not worth a call to memcpy
#[inline]
pub(crate) unsafe fn copy(s: &[u8], to: *mut u8, n: usize) {
    if n < 8 {
        for (k, c) in s[..n].iter().enumerate() {
            *to.add(k) = *c;
        }
    } else {
        core::ptr::copy_nonoverlapping(s.as_ptr(), to, n);
    }
}

/// an output buffer that is filled in order and silently cut to leave room for the terminator
pub(crate) struct Out {
    p: *mut u8,
    pub len: usize,
    /// the size of the buffer less one
    max: usize,
}

impl Out {
    /// # Safety
    /// `p` holds `size` > 0 bytes and stays valid while the Out is used.
    #[inline]
    pub unsafe fn new(p: *mut c_char, size: usize) -> Out {
        Out { p: p as *mut u8, len: 0, max: size - 1 }
    }
    #[inline]
    pub fn full(&self) -> bool {
        self.len >= self.max
    }
    #[inline]
    pub fn push(&mut self, c: u8) {
        if self.len < self.max {
            unsafe { *self.p.add(self.len) = c };
            self.len += 1;
        }
    }
    #[inline]
    pub fn extend(&mut self, s: &[u8]) {
        let n = s.len().min(self.max - self.len);
        unsafe { copy(s, self.p.add(self.len), n) };
        self.len += n;
    }
    /// terminates the string and returns its length
    #[inline]
    pub fn finish(self) -> usize {
        unsafe { *self.p.add(self.len) = 0 };
        self.len
    }
}
