// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Word wrapping: text.rs xrs_com_wordwrap against common.c's COM_Wordwrap. Random strings of words, spaces,
//! newlines and NULs (also cut short by the length), random widths (also too narrow for one character, zero,
//! negative), and width callbacks that shorten words to what fits (sometimes to nothing) or ignore the limit. Every
//! callback call is logged with its arguments; the logs and results must match.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_void};
use xrs::text::xrs_com_wordwrap;

extern "C" {
    fn C_COM_Wordwrap(s: *const c_char, len: usize, cw: f32, mw: f32, ww: unsafe extern "C" fn(*mut c_void, *const c_char, *mut usize, f32) -> f32, pcw: *mut c_void, pl: unsafe extern "C" fn(*mut c_void, *const c_char, usize, f32, bool) -> c_int, ppl: *mut c_void) -> c_int;
}

struct Ctx {
    base: *const c_char,
    log: Vec<u64>,
    mode: u32,
}

unsafe extern "C" fn width(p: *mut c_void, w: *const c_char, len: *mut usize, maxw: f32) -> f32 {
    let c = &mut *(p as *mut Ctx);
    if w.is_null() {
        c.log.extend([1, *len as u64, maxw.to_bits() as u64]);
        return 0.0;
    }
    let off = if c.base.is_null() || (w as usize) < (c.base as usize) { u64::MAX } else { (w as usize - c.base as usize) as u64 };
    c.log.extend([2, off, *len as u64, maxw.to_bits() as u64]);
    let mut total = 0.0f32;
    let mut n = 0;
    while n < *len {
        let b = *w.add(n) as u8;
        let cw = ((b % 7) as f32 + 1.0) * 0.37;
        if maxw >= 0.0 && total + cw > maxw && c.mode != 2 {
            break;
        }
        total += cw;
        n += 1;
    }
    if maxw >= 0.0 && c.mode != 2 {
        *len = if c.mode == 1 && n > 0 && b'q' == *w as u8 { 0 } else { n };
    }
    total
}

unsafe extern "C" fn line(p: *mut c_void, l: *const c_char, len: usize, wid: f32, cont: bool) -> c_int {
    let c = &mut *(p as *mut Ctx);
    let off = (l as usize).wrapping_sub(c.base as usize) as u64;
    c.log.extend([3, off, len as u64, wid.to_bits() as u64, cont as u64]);
    (len % 3) as c_int - 1 + cont as c_int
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

#[test]
fn wordwrap_matches() {
    let mut r = Rng(23);
    let (mut lines, mut conts) = (0u64, 0u64);
    for _ in 0..60000 {
        let mut v: Vec<u8> = vec![];
        for _ in 0..r.n(30) {
            match r.n(10) {
                0..=2 => v.push(b' '),
                3 => v.push(b'\n'),
                4 => v.push(0),
                5 => v.extend(std::iter::repeat_n(b'a' + r.n(26) as u8, 1 + r.n(25) as usize)),
                _ => {
                    for _ in 0..1 + r.n(9) {
                        v.push(b'a' + r.n(26) as u8);
                    }
                }
            }
        }
        v.push(0);
        let len = if r.n(4) == 0 { r.n(v.len() as u32) as usize } else { v.len() - 1 };
        let mw = [0.0, -1.0, 0.2, 3.0, 8.0, 20.0, 1000.0, r.u() as f32 / 1e8][r.n(8) as usize];
        let cw = [0.0, 1.5, 4.0, 30.0][r.n(4) as usize];
        let mode = r.n(3);
        let s = v.as_ptr() as *const c_char;
        let mut a = Ctx { base: s, log: vec![], mode };
        let mut b = Ctx { base: s, log: vec![], mode };
        let ra = unsafe { C_COM_Wordwrap(s, len, cw, mw, width, &mut a as *mut Ctx as *mut c_void, line, &mut a as *mut Ctx as *mut c_void) };
        let rb = unsafe { xrs_com_wordwrap(s, len, cw, mw, width, &mut b as *mut Ctx as *mut c_void, line, &mut b as *mut Ctx as *mut c_void) };
        assert_eq!((ra, &a.log), (rb, &b.log), "mw {mw} cw {cw} mode {mode} len {len} {:?}", String::from_utf8_lossy(&v));
        lines += a.log.iter().filter(|&&x| x == 3).count() as u64;
        conts += a.log.windows(5).filter(|w| w[0] == 3 && w[4] == 1).count() as u64;
    }
    assert!(lines > 300_000 && conts > 50_000, "lines {lines} continuations {conts}");
}
