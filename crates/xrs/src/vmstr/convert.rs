// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c (VM_strconv, VM_uri_escape, VM_uri_unescape, VM_digest_hex) and engine/common.c (base64_encode) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Conversions character by character.

use core::ffi::{c_char, c_int};

/// the groups of characters strconv treats alike: four sets of digits, letters by case and color, characters it never
/// changes, and other white and red ones
const LETTER: usize = 4;
const KEEP: usize = 8;
const OTHER: usize = 9;
const GROUPS: usize = 11;
/// where each set of digits starts
const DIGITS: [u8; 4] = [48, 48 + 128, 48 + 128 - 30, 48 - 30];

static GROUP: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = match i as u8 {
            48..=57 => 0,
            176..=185 => 1,
            146..=155 => 2,
            18..=27 => 3,
            b'a'..=b'z' => LETTER as u8,
            b'A'..=b'Z' => LETTER as u8 + 1,
            225..=250 => LETTER as u8 + 2,
            193..=218 => LETTER as u8 + 3,
            c if c & 127 < 16 => KEEP as u8,
            c => OTHER as u8 + (c >> 7),
        };
        i += 1;
    }
    t
};

/// strconv: changes the case and the color (Quake's character set has everything twice) of `len` characters in place.
/// `case`: 0 same, 1 lower, 2 upper. `alpha`: 0 same, 1 white, 2 red, 5 and 6 alternating. `num`: 0 same, 1 white,
/// 2 red, 3 and 4 the special digits.
///
/// # Safety
/// `s` holds `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_strconv(s: *mut c_char, len: usize, case: c_int, alpha: c_int, num: c_int) {
    // what to add to a character of each group, at even and at odd places
    let mut add = [[0u8; GROUPS]; 2];
    for (odd, add) in add.iter_mut().enumerate() {
        let digits = match num {
            1 => Some(48),
            2 => Some(48 + 128),
            3 => Some(48 - 30),
            4 => Some(48 + 128 - 30),
            _ => None,
        };
        if let Some(to) = digits {
            for (a, from) in add.iter_mut().zip(DIGITS) {
                *a = u8::wrapping_sub(to, from);
            }
        }
        for upper in 0..2u8 {
            for red in 0..2u8 {
                let to_red = match alpha {
                    1 => 0,
                    2 => 1,
                    5 | 6 => (odd as c_int == alpha - 5) as u8,
                    _ => red,
                };
                let to_upper = match case {
                    1 => 0,
                    2 => 1,
                    _ => upper,
                };
                // lower case is 32 behind upper case, red 128 behind white
                add[LETTER + (upper + 2 * red) as usize] = (to_red.wrapping_sub(red) << 7).wrapping_sub(to_upper.wrapping_sub(upper) << 5);
            }
        }
        add[OTHER] = if alpha == 2 { 128 } else { 0 };
        add[OTHER + 1] = if alpha == 1 { 128 } else { 0 };
    }
    for (i, c) in core::slice::from_raw_parts_mut(s as *mut u8, len).iter_mut().enumerate() {
        *c = c.wrapping_add(add[i & 1][GROUP[*c as usize] as usize]);
    }
}

/// the characters uri_escape leaves alone
static PLAIN: [bool; 256] = {
    let mut t = [false; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = matches!(i as u8, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'\'' | b'(' | b')');
        i += 1;
    }
    t
};

/// uri_escape: %AB for everything special. Ends when fewer than four bytes are left. Returns the length.
///
/// # Safety
/// `s` is NUL-terminated, `out` holds `size` >= 4 bytes and does not overlap it.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_uri_escape(s: *const c_char, out: *mut c_char, size: usize) -> usize {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let out = out as *mut u8;
    let mut p = s as *const u8;
    let mut n = 0;
    while *p != 0 && n < size - 3 {
        let c = *p;
        p = p.add(1);
        if PLAIN[c as usize] {
            *out.add(n) = c;
            n += 1;
        } else {
            *out.add(n) = b'%';
            *out.add(n + 1) = HEX[(c >> 4) as usize];
            *out.add(n + 2) = HEX[(c & 15) as usize];
            n += 3;
        }
    }
    *out.add(n) = 0;
    n
}

/// the value of a hex digit, 255 for other characters
static HEX_VALUE: [u8; 256] = {
    let mut t = [255; 256];
    let mut i = 0;
    while i < 10 {
        t[48 + i] = i as u8;
        i += 1;
    }
    while i < 16 {
        t[65 - 10 + i] = i as u8;
        t[97 - 10 + i] = i as u8;
        i += 1;
    }
    t
};

/// uri_unescape: the reverse; %00 is dropped, a % without two hex digits stays. Returns the length.
///
/// # Safety
/// `s` is NUL-terminated, `out` has room for as many bytes and does not overlap it.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_uri_unescape(s: *const c_char, out: *mut c_char) -> usize {
    let mut p = s as *const u8;
    let mut n = 0;
    while *p != 0 {
        let mut c = *p;
        if c != b'%' {
            *out.add(n) = c as c_char;
            n += 1;
            p = p.add(1);
            continue;
        }
        let hi = HEX_VALUE[*p.add(1) as usize];
        // the second one only if the first is no terminator
        if hi != 255 {
            let lo = HEX_VALUE[*p.add(2) as usize];
            if lo != 255 {
                p = p.add(2);
                c = hi << 4 | lo;
            }
        }
        p = p.add(1);
        *out.add(n) = c as c_char;
        n += (c != 0) as usize;
    }
    *out.add(n) = 0;
    n
}

/// `n` bytes as lower case hex; `out` gets 2 * n characters and the terminator.
///
/// # Safety
/// `data` holds `n` bytes, `out` 2 * `n` + 1.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_hex(data: *const u8, n: usize, out: *mut c_char) -> usize {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for i in 0..n {
        let c = *data.add(i);
        *out.add(2 * i) = HEX[(c >> 4) as usize] as c_char;
        *out.add(2 * i + 1) = HEX[(c & 15) as usize] as c_char;
    }
    *out.add(2 * n) = 0;
    2 * n
}

/// `base64_encode`: in place, without a terminator. Returns the new length, 0 if it is more than `size`.
///
/// # Safety
/// `buf` holds `len` bytes of data and `size` in all.
#[no_mangle]
pub unsafe extern "C" fn xrs_base64_encode(buf: *mut u8, len: usize, size: usize) -> usize {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let blocks = len.div_ceil(3);
    if blocks * 4 > size {
        return 0;
    }
    // from the end, so no byte is overwritten before it is read
    for i in (0..blocks).rev() {
        let have = len - 3 * i;
        let byte = |k: usize| if k < have { *buf.add(3 * i + k) as u32 } else { 0 };
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for k in 0..4 {
            *buf.add(4 * i + k) = if k > have { b'=' } else { DIGITS[(bits >> (18 - 6 * k)) as usize & 63] };
        }
    }
    blocks * 4
}
