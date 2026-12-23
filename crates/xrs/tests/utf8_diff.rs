// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! UTF-8 strings: the Rust utf8.rs against utf8lib.c on random byte strings built from ASCII, valid 2-4 byte
//! characters, stray continuation bytes, invalid starts (C0/C1, F5-FF), truncated and overlong sequences, the
//! surrogate and U+10FFFF edges, color codes (^1, ^x1aF, ^^, unfinished ^ and ^x12) and NULs; every function with
//! utf8_enable 0 and 1, every length and offset limit up to past the end. Outputs compared byte for byte, output
//! buffers with guard bytes on both sides (u8_wcstombs can step back before its buffer).
#![cfg(feature = "difftest")]

use std::ffi::c_char;
use xrs::utf8::*;

extern "C" {
    fn xrs_test_set_utf8(on: i32);
    fn C_u8_analyze(s: *const c_char, st: *mut usize, ln: *mut usize, ch: *mut u32, maxlen: usize) -> bool;
    fn C_u8_strlen(s: *const c_char) -> usize;
    fn C_u8_strnlen(s: *const c_char, n: usize) -> usize;
    fn C_u8_bytelen(s: *const c_char, n: usize) -> usize;
    fn C_xrs_u8_strnlen_colorcodes(s: *const c_char, n: usize) -> usize;
    fn C_xrs_u8_bytelen_colorcodes(s: *const c_char, n: usize) -> usize;
    fn C_u8_byteofs(s: *const c_char, i: usize, len: *mut usize) -> i32;
    fn C_u8_charidx(s: *const c_char, i: usize, len: *mut usize) -> i32;
    fn C_u8_prevbyte(s: *const c_char, i: usize) -> usize;
    fn C_u8_getchar_utf8_enabled(s: *const c_char, end: *mut *const c_char) -> u32;
    fn C_u8_getnchar_utf8_enabled(s: *const c_char, end: *mut *const c_char, maxlen: usize) -> u32;
    fn C_u8_fromchar(w: u32, to: *mut c_char, maxlen: usize) -> i32;
    fn C_u8_encodech(ch: u32, l: *mut usize, buf16: *mut c_char) -> *mut c_char;
    fn C_u8_mbstowcs(wcs: *mut u32, mb: *const c_char, maxlen: usize) -> usize;
    fn C_u8_wcstombs(mb: *mut c_char, wcs: *const u32, maxlen: usize) -> usize;
    fn C_u8_COM_StringLengthNoColors(s: *const c_char, size_s: usize, valid: *mut bool) -> usize;
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn n(&mut self, n: u32) -> u32 {
        self.u() % n
    }
}

fn enc(c: u32, out: &mut Vec<u8>) {
    // raw encoding by length, valid or not (overlong when c is small for its length)
    let n = if c < 0x80 { 1 } else if c < 0x800 { 2 } else if c < 0x10000 { 3 } else { 4 };
    enc_n(c, n, out)
}
fn enc_n(c: u32, n: usize, out: &mut Vec<u8>) {
    if n == 1 {
        out.push(c as u8);
        return;
    }
    let lead = [0, 0, 0xc0, 0xe0, 0xf0][n] | (c >> (6 * (n - 1))) as u8;
    out.push(lead);
    for k in (0..n - 1).rev() {
        out.push(0x80 | ((c >> (6 * k)) & 0x3f) as u8);
    }
}

fn piece(r: &mut Rng, out: &mut Vec<u8>) {
    match r.n(16) {
        0..=4 => out.push(0x20 + r.n(0x5f) as u8),
        5 => enc(0x80 + r.n(0x780), out),
        6 => enc(0x800 + r.n(0xf800), out),
        7 => enc(0x10000 + r.n(0x100000), out),
        8 => enc([0x7f, 0x80, 0x7ff, 0x800, 0xd7ff, 0xd800, 0xdfff, 0xe000, 0xe0ff, 0xffff, 0x10000, 0x10fffe, 0x10ffff, 0x110000][r.n(14) as usize], out),
        9 => {
            // overlong
            let n = 2 + r.n(3) as usize;
            enc_n(r.n(0x800), n, out)
        }
        10 => out.push(0x80 + r.n(0x80) as u8),
        11 => out.push([0xc0, 0xc1, 0xf5, 0xf8, 0xfc, 0xfe, 0xff][r.n(7) as usize]),
        12 => {
            // truncated sequence
            let mut v = vec![];
            enc(0x800 + r.n(0x10000), &mut v);
            v.truncate(1 + r.n(v.len() as u32 - 1) as usize);
            out.extend(v)
        }
        13 => out.extend_from_slice([&b"^1"[..], b"^x1aF", b"^^", b"^", b"^x12", b"^xg00", b"^9z"][r.n(7) as usize]),
        14 => out.push(0),
        _ => out.push(r.n(256) as u8),
    }
}

/// a string and its buffer: the bytes, then NULs as padding (the C reads up to 4 bytes past a color tag)
fn string(r: &mut Rng) -> Vec<u8> {
    let mut v = vec![];
    for _ in 0..r.n(24) {
        piece(r, &mut v);
    }
    v.extend_from_slice(&[0; 16]);
    v
}

#[test]
fn utf8_matches() {
    let mut r = Rng(3);
    let mut valid_chars = 0u64;
    unsafe {
        for round in 0..30000 {
            let on = (round % 3 != 0) as i32;
            xrs_test_set_utf8(on);
            let v = string(&mut r);
            let s = v.as_ptr() as *const c_char;
            let len = v.len() - 16;
            assert_eq!(C_u8_strlen(s), u8_strlen(s), "strlen {v:?}");
            for k in 0..=len + 2 {
                let (mut a, mut b) = ([7usize; 2], [7usize; 2]);
                let (mut ca, mut cb) = (9u32, 9u32);
                let ra = C_u8_analyze(s, &mut a[0], &mut a[1], &mut ca, k);
                let rb = xrs_u8_analyze(s, &mut b[0], &mut b[1], &mut cb, k);
                assert_eq!((ra, a, ca), (rb, b, cb), "analyze {k} {v:?}");
                valid_chars += ra as u64;
                assert_eq!(C_u8_strnlen(s, k), u8_strnlen(s, k), "strnlen {k}");
                assert_eq!(C_u8_bytelen(s, k), u8_bytelen(s, k), "bytelen {k}");
                assert_eq!(C_xrs_u8_strnlen_colorcodes(s, k), xrs_u8_strnlen_colorcodes(s, k), "strnlen_colorcodes {k} {v:?}");
                assert_eq!(C_xrs_u8_bytelen_colorcodes(s, k), xrs_u8_bytelen_colorcodes(s, k), "bytelen_colorcodes {k} {v:?}");
                let (mut la, mut lb) = (5usize, 5usize);
                assert_eq!((C_u8_byteofs(s, k, &mut la), la), (u8_byteofs(s, k, &mut lb), lb), "byteofs {k}");
                let (mut la, mut lb) = (5usize, 5usize);
                assert_eq!((C_u8_charidx(s, k, &mut la), la), (u8_charidx(s, k, &mut lb), lb), "charidx {k} {v:?}");
                assert_eq!(C_u8_prevbyte(s, k), u8_prevbyte(s, k), "prevbyte {k}");
                let (mut ea, mut eb) = (std::ptr::null(), std::ptr::null());
                assert_eq!(C_u8_getnchar_utf8_enabled(s, &mut ea, k), u8_getnchar_utf8_enabled(s, &mut eb, k), "getnchar {k}");
                assert_eq!(ea, eb, "getnchar end {k}");
                let (mut va, mut vb) = (true, false);
                let ka = C_u8_COM_StringLengthNoColors(s, k, &mut va);
                let kb = u8_COM_StringLengthNoColors(s, k, &mut vb);
                assert_eq!((ka, va), (kb, vb), "StringLengthNoColors {k} {v:?}");
                // wide strings
                let mut wa = vec![0xaaaa_aaaau32; k + 2];
                let mut wb = wa.clone();
                assert_eq!(C_u8_mbstowcs(wa.as_mut_ptr(), s, k), u8_mbstowcs(wb.as_mut_ptr(), s, k), "mbstowcs {k}");
                assert_eq!(wa, wb, "mbstowcs out {k}");
            }
            let (mut ea, mut eb) = (std::ptr::null(), std::ptr::null());
            assert_eq!(C_u8_getchar_utf8_enabled(s, &mut ea), u8_getchar_utf8_enabled(s, &mut eb), "getchar");
            assert_eq!(ea, eb);
            // characters to bytes
            let mut w: Vec<u32> = (0..r.n(10))
                .map(|_| match r.n(6) {
                    0 => r.n(0x80),
                    // negative: Uchar is signed
                    4 => (1 + r.n(0x200)).wrapping_neg(),
                    1 => r.n(0x800),
                    2 => 0xe000 + r.n(0x200),
                    3 => r.n(0x110010),
                    _ => r.u(),
                })
                .collect();
            w.push(0);
            for k in 0..24 {
                let (mut ba, mut bb) = (vec![0x55u8; 64], vec![0x55u8; 64]);
                let na = C_u8_wcstombs(ba.as_mut_ptr().add(16) as *mut c_char, w.as_ptr(), k);
                let nb = u8_wcstombs(bb.as_mut_ptr().add(16) as *mut c_char, w.as_ptr(), k);
                assert_eq!((na, &ba), (nb, &bb), "wcstombs {k} {w:x?}");
            }
            for &c in &w {
                for k in 0..7 {
                    let (mut ba, mut bb) = ([0x55u8; 8], [0x55u8; 8]);
                    assert_eq!(C_u8_fromchar(c, ba.as_mut_ptr() as *mut c_char, k), u8_fromchar(c, bb.as_mut_ptr() as *mut c_char, k), "fromchar {c:x} {k}");
                    assert_eq!(ba, bb, "fromchar out {c:x} {k}");
                }
                let (mut ba, mut bb) = ([0x55u8; 16], [0x55u8; 16]);
                let (mut la, mut lb) = (3usize, 3usize);
                let pa = C_u8_encodech(c, &mut la, ba.as_mut_ptr() as *mut c_char);
                let pb = u8_encodech(c, &mut lb, bb.as_mut_ptr() as *mut c_char);
                assert_eq!((pa.is_null(), la, ba), (pb.is_null(), lb, bb), "encodech {c:x}");
            }
        }
    }
    assert!(valid_chars > 300_000, "valid characters {valid_chars}");
}
