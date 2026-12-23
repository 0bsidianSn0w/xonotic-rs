// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/common.c (dp_strlcpy, dpsnprintf) and engine/netconn.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! C strings in slices, the number parsers of the C library, and just enough printf.

use super::engine::{Con_Printf, Long, Sys_Print};
use core::cmp::Ordering;
use core::ffi::{c_char, c_int, c_long, CStr};

/// the text before the first NUL (or all of it)
#[inline]
pub fn until_nul(s: &[u8]) -> &[u8] {
    &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())]
}

/// # Safety
/// `s` is NUL-terminated and stays unchanged for 'a.
#[inline]
pub unsafe fn cstr<'a>(s: *const c_char) -> &'a [u8] {
    CStr::from_ptr(s).to_bytes()
}

/// isspace in the C locale
#[inline]
pub fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t'..=b'\r')
}

/// strcasecmp in the C locale, of two texts without NUL
pub fn compare_nocase(a: &[u8], b: &[u8]) -> Ordering {
    for (x, y) in a.iter().zip(b) {
        let o = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
        if o != Ordering::Equal {
            return o;
        }
    }
    a.len().cmp(&b.len())
}

/// An optional sign and decimal digits at the start of `s` (strtol without the leading space): the value, clamped to
/// a long as strtol does, and the length. None without a digit.
pub fn decimal(s: &[u8]) -> Option<(c_long, usize)> {
    let negative = s.first() == Some(&b'-');
    let start = matches!(s.first(), Some(b'-' | b'+')) as usize;
    let digits = s[start..].iter().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    // counted down, so that the smallest value fits
    let mut n: c_long = 0;
    for &c in &s[start..start + digits] {
        n = n.saturating_mul(10).saturating_sub((c - b'0') as c_long);
    }
    Some((if negative { n } else { n.checked_neg().unwrap_or(c_long::MAX) }, start + digits))
}

/// atoi: (int)strtol(s, NULL, 10)
pub fn atoi(s: &[u8]) -> c_int {
    let space = s.iter().take_while(|&&c| is_space(c)).count();
    decimal(&s[space..]).map_or(0, |(n, _)| n as c_int)
}

/// strtoull(s, NULL, 16)
pub fn hex_u64(s: &[u8]) -> u64 {
    let mut s = &s[s.iter().take_while(|&&c| is_space(c)).count()..];
    let negative = s.first() == Some(&b'-');
    if matches!(s.first(), Some(b'-' | b'+')) {
        s = &s[1..];
    }
    if let [b'0', b'x' | b'X', digit, ..] = s {
        if digit.is_ascii_hexdigit() {
            s = &s[2..];
        }
    }
    let mut n: u64 = 0;
    for &c in s {
        let Some(d) = (c as char).to_digit(16) else { break };
        if n >> 60 != 0 {
            return u64::MAX; // too large, whatever the sign
        }
        n = n << 4 | d as u64;
    }
    if negative { n.wrapping_neg() } else { n }
}

/// (int) of a double: 0x80000000 when it doesn't fit, as cvttsd2si returns
#[inline]
pub fn to_int(d: f64) -> c_int {
    if d > -2147483649.0 && d < 2147483648.0 { d as c_int } else { c_int::MIN }
}

/// dp_strlcpy: copies text and its terminator, cut (with a warning) if it doesn't fit. Bytes behind the terminator
/// stay as they are. Returns the length. `src` holds no NUL.
pub fn strlcpy(dst: &mut [u8], src: &[u8], func: &CStr) -> u32 {
    if src.len() < dst.len() {
        dst[..src.len()].copy_from_slice(src);
        dst[src.len()] = 0;
        return src.len() as u32;
    }
    let len = dst.len() - 1;
    dst[..len].copy_from_slice(&src[..len]);
    dst[len] = 0;
    // SAFETY: the arguments fit the format, both texts are terminated
    unsafe { Con_Printf(c"^3%s:%u: src string unterminated or truncated to %lu bytes: \"%s\"\n".as_ptr(), func.as_ptr(), line!(), len as core::ffi::c_ulong, dst.as_ptr()) };
    len as u32
}

/// What dpsnprintf does, one piece of the format at a time: the text is cut at the end of the buffer, and `finish`
/// returns its length, or -1 (after a message on the terminal) if it was cut.
pub struct Print<'a> {
    out: &'a mut [u8],
    len: usize,
}

impl<'a> Print<'a> {
    /// `out` is not empty
    pub fn new(out: &'a mut [u8]) -> Self {
        Print { out, len: 0 }
    }

    pub fn put(&mut self, s: &[u8]) -> &mut Self {
        let room = (self.out.len() - 1).saturating_sub(self.len);
        let n = s.len().min(room);
        if n != 0 {
            self.out[self.len..self.len + n].copy_from_slice(&s[..n]);
        }
        self.len += s.len();
        self
    }

    fn spaces(&mut self, n: usize) {
        for _ in 0..n {
            self.put(b" ");
        }
    }

    /// %*d
    pub fn int(&mut self, n: i64, width: usize) -> &mut Self {
        let mut digits = [0u8; 20];
        let mut i = digits.len();
        let mut m = n.unsigned_abs();
        loop {
            i -= 1;
            digits[i] = b'0' + (m % 10) as u8;
            m /= 10;
            if m == 0 {
                break;
            }
        }
        if n < 0 {
            i -= 1;
            digits[i] = b'-';
        }
        self.spaces(width.saturating_sub(digits.len() - i));
        self.put(&digits[i..])
    }

    /// %x
    pub fn hex(&mut self, n: u64) -> &mut Self {
        let digits = (16 - n.leading_zeros() as usize / 4).max(1);
        for i in (0..digits).rev() {
            self.put(&[b"0123456789abcdef"[(n >> (4 * i)) as usize & 15]]);
        }
        self
    }

    /// %-*.*s, `s` without NUL
    pub fn left(&mut self, s: &[u8], width: usize) -> &mut Self {
        let s = &s[..s.len().min(width)];
        self.put(s).spaces(width - s.len());
        self
    }

    pub fn finish(&mut self) -> c_int {
        let last = self.out.len() - 1;
        self.out[self.len.min(last)] = 0;
        if self.len <= last {
            return self.len as c_int;
        }
        // dpvsnprintf tells the terminal, in a buffer of MAX_INPUTLINE bytes whose last one stays a line end
        let mut msg = [0u8; 16384];
        let mut m = Print::new(&mut msg);
        m.put(b"dpvsnprintf: truncated to ").int(last as Long as i64, 0).put(b" bytes: \"").put(until_nul(self.out)).put(b"\"\n");
        let len = m.len.min(msg.len() - 1);
        msg[16383] = b'\n';
        // SAFETY: len bytes of msg
        unsafe { Sys_Print(msg.as_ptr() as *const c_char, len) };
        -1
    }
}
