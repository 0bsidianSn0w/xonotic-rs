// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Andrew Tridgell
// Copyright (C) 2000 Jeff Teunissen
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/hmac.c and engine/mdfour.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! MD4 (map checksums, QuakeC's digest) and HMAC-MD4 (rcon passwords, server queries). One difference from the MD4
//! of RFC 1320 is kept from mdfour.c: the length in bits is counted in 32 bits.

use core::ffi::c_int;

type State = [u32; 4];
const START: State = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];

#[inline(always)]
fn block(state: &mut State, data: &[u8; 64]) {
    let mut x = [0u32; 16];
    for (x, b) in x.iter_mut().zip(data.chunks_exact(4)) {
        *x = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    }
    let [mut a, mut b, mut c, mut d] = *state;
    // Four steps, each on the next of the four words. x of the functions is the result of the step before, so the less
    // is done with it, the better.
    macro_rules! four {
        ($f:expr, $k:expr, [$x0:expr, $x1:expr, $x2:expr, $x3:expr], [$s0:expr, $s1:expr, $s2:expr, $s3:expr]) => {
            a = a.wrapping_add(x[$x0]).wrapping_add($k).wrapping_add($f(b, c, d)).rotate_left($s0);
            d = d.wrapping_add(x[$x1]).wrapping_add($k).wrapping_add($f(a, b, c)).rotate_left($s1);
            c = c.wrapping_add(x[$x2]).wrapping_add($k).wrapping_add($f(d, a, b)).rotate_left($s2);
            b = b.wrapping_add(x[$x3]).wrapping_add($k).wrapping_add($f(c, d, a)).rotate_left($s3);
        };
    }
    let f = |x: u32, y: u32, z: u32| z ^ (x & (y ^ z));
    four!(f, 0, [0, 1, 2, 3], [3, 7, 11, 19]);
    four!(f, 0, [4, 5, 6, 7], [3, 7, 11, 19]);
    four!(f, 0, [8, 9, 10, 11], [3, 7, 11, 19]);
    four!(f, 0, [12, 13, 14, 15], [3, 7, 11, 19]);
    let g = |x: u32, y: u32, z: u32| (x & (y ^ z)).wrapping_add(y & z);
    four!(g, 0x5a827999, [0, 4, 8, 12], [3, 5, 9, 13]);
    four!(g, 0x5a827999, [1, 5, 9, 13], [3, 5, 9, 13]);
    four!(g, 0x5a827999, [2, 6, 10, 14], [3, 5, 9, 13]);
    four!(g, 0x5a827999, [3, 7, 11, 15], [3, 5, 9, 13]);
    let h = |x: u32, y: u32, z: u32| x ^ y ^ z;
    four!(h, 0x6ed9eba1, [0, 8, 4, 12], [3, 9, 11, 15]);
    four!(h, 0x6ed9eba1, [2, 10, 6, 14], [3, 9, 11, 15]);
    four!(h, 0x6ed9eba1, [1, 9, 5, 13], [3, 9, 11, 15]);
    four!(h, 0x6ed9eba1, [3, 11, 7, 15], [3, 9, 11, 15]);
    for (s, v) in state.iter_mut().zip([a, b, c, d]) {
        *s = s.wrapping_add(v);
    }
}

/// the rest of the data; `before` bytes (whole blocks) are in `state` already
fn finish(mut state: State, before: usize, data: &[u8]) -> [u8; 16] {
    let mut blocks = data.chunks_exact(64);
    for b in &mut blocks {
        block(&mut state, b.try_into().unwrap());
    }
    let rest = blocks.remainder();
    let mut last = [0u8; 128];
    last[..rest.len()].copy_from_slice(rest);
    last[rest.len()] = 0x80;
    let end = if rest.len() <= 55 { 64 } else { 128 };
    last[end - 8..end - 4].copy_from_slice(&((before + data.len()) as u32).wrapping_mul(8).to_le_bytes());
    for b in last[..end].chunks_exact(64) {
        block(&mut state, b.try_into().unwrap());
    }
    let mut out = [0u8; 16];
    for (o, s) in out.chunks_exact_mut(4).zip(state) {
        o.copy_from_slice(&s.to_le_bytes());
    }
    out
}

pub fn md4(data: &[u8]) -> [u8; 16] {
    finish(START, 0, data)
}

/// HMAC_MDFOUR_16BYTES. Unlike the C it needs no copy of the data.
pub fn hmac_md4(key: &[u8], data: &[u8]) -> [u8; 16] {
    let mut pad = [0u8; 64];
    if key.len() > 64 {
        pad[..16].copy_from_slice(&md4(key));
    } else {
        pad[..key.len()].copy_from_slice(key);
    }
    let keyed = |x: u8, data: &[u8]| {
        let mut state = START;
        block(&mut state, &pad.map(|c| c ^ x));
        finish(state, 64, data)
    };
    keyed(0x5c, &keyed(0x36, data))
}

/// the first 22 characters of the hash in base64 (the other two are padding)
pub fn base64_hash(hash: &[u8; 16]) -> [u8; 22] {
    let n = u128::from_be_bytes(*hash);
    // the last character has the last two bits, and four zeros
    core::array::from_fn(|i| {
        let six = if i < 21 { n >> (122 - 6 * i) } else { n << 4 };
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"[six as usize & 63]
    })
}

/// mdfour
///
/// # Safety
/// `data` has `length` bytes, `out` 16.
#[no_mangle]
pub unsafe extern "C" fn xrs_mdfour(out: *mut u8, data: *const u8, length: c_int) {
    let hash = if length > 0 { md4(core::slice::from_raw_parts(data, length as usize)) } else { md4(&[]) };
    (out as *mut [u8; 16]).write(hash);
}

/// hmac with mdfour
///
/// # Safety
/// `data` has `length` bytes, `key` `key_length`, `out` 16.
#[no_mangle]
pub unsafe extern "C" fn xrs_hmac_mdfour(out: *mut u8, data: *const u8, length: c_int, key: *const u8, key_length: c_int) {
    let slice = |p: *const u8, n: c_int| if n > 0 { core::slice::from_raw_parts(p, n as usize) } else { &[] };
    let hash = hmac_md4(slice(key, key_length), slice(data, length));
    (out as *mut [u8; 16]).write(hash);
}
