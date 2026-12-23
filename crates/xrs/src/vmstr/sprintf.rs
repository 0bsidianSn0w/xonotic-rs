// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c (VM_sprintf) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! sprintf. Directives are %[N$][flags][width][.precision][length]conversion, where width and precision may be *
//! or *N$. h reads the argument as a float, l and L as an integer, without either only %i means an integer.
//! %v prints a vector as three %g.
//!
//! The number formatting is the C library's (dpsnprintf with a rebuilt directive); plain integers, and strings
//! padded by visible characters, are done in number.rs.
//!
//! dpsnprintf returns -1 for text it had to cut, and the C adds that to its output position: the next output then
//! overwrites the last character in front of the cut text. That is kept, except at the start of the buffer, where the
//! C goes on in front of it; here the output continues at the start. Another difference: with a full buffer the C
//! does not notice a format that ends inside a directive and reads on behind it.

use super::number::{integer, strpad, strpad_colorcodes};
use super::slice::fromchar;
use super::{bytes, dpsnprintf, find_either};
use crate::cltrace::c_int as float_to_int;
use crate::mesh::c_uint as float_to_uint;
use core::ffi::{c_char, c_int, c_long, c_void};

extern "C" {
    fn PRVM_GetString(prog: *mut c_void, num: c_int) -> *const c_char;
}

const ALTERNATE: u32 = 1;
const ZEROPAD: u32 = 2;
const LEFT: u32 = 4;
const SPACEPOSITIVE: u32 = 8;
const SIGNPOSITIVE: u32 = 16;

/// INT_LOSSLESS_FORMAT_SIZE of qdefs.h
const INT_SIZE: &[u8] = if cfg!(windows) { b"I64" } else { b"j" };

/// (intmax_t)f as the engine's C compiles it: x86 cvttss2si gives the lowest number for all that is out of range
#[inline]
fn float_to_i64(f: f32) -> i64 {
    if cfg!(target_arch = "x86_64") && (f.is_nan() || f >= 9223372036854775808.0) {
        i64::MIN
    } else {
        f as i64
    }
}

/// (uintmax_t)f as the engine's C compiles it: gcc uses the signed conversion on x86, for big numbers less 2^63
#[inline]
fn float_to_u64(f: f32) -> u64 {
    if !cfg!(target_arch = "x86_64") {
        f as u64
    } else if f >= 9223372036854775808.0 {
        float_to_i64(f - 9223372036854775808.0) as u64 ^ (1 << 63)
    } else {
        float_to_i64(f) as u64
    }
}

/// the arguments of the builtin: number 0 is the format, each is three 32-bit slots
struct Args {
    slots: *const c_int,
    argc: c_int,
    prog: *mut c_void,
}

impl Args {
    #[inline]
    unsafe fn raw(&self, n: c_int, k: usize) -> c_int {
        if n >= 1 && n < self.argc {
            *self.slots.add(3 * n as usize + k)
        } else {
            0
        }
    }
    #[inline]
    unsafe fn float(&self, n: c_int) -> f32 {
        f32::from_bits(self.raw(n, 0) as u32)
    }
    /// component `k` of a vector, or element 0 of anything, as a double
    #[inline]
    unsafe fn double(&self, n: c_int, k: usize, isfloat: bool) -> f64 {
        let v = self.raw(n, k);
        if isfloat {
            f32::from_bits(v as u32) as f64
        } else {
            v as f64
        }
    }
    unsafe fn string(&self, n: c_int) -> *const c_char {
        if n >= 1 && n < self.argc {
            PRVM_GetString(self.prog, self.raw(n, 0))
        } else {
            c"".as_ptr()
        }
    }
}

/// the format string and the place in it
struct Format<'a> {
    s: &'a [u8],
    i: usize,
}

impl Format<'_> {
    #[inline]
    fn peek(&self) -> u8 {
        self.s.get(self.i).copied().unwrap_or(0)
    }
    /// strtol, when digits follow: too big a number becomes LONG_MAX, and what fits into a long is cut to an int
    #[inline]
    fn number(&mut self) -> Option<c_int> {
        if !self.peek().is_ascii_digit() {
            return None;
        }
        let mut n: c_long = 0;
        while self.peek().is_ascii_digit() {
            n = n.checked_mul(10).and_then(|n| n.checked_add((self.peek() - b'0') as c_long)).unwrap_or(c_long::MAX);
            self.i += 1;
        }
        Some(n as c_int)
    }
    /// behind a *: the number of the argument, N$ or the next one. None: digits without a $
    #[inline]
    fn star(&mut self, argpos: &mut c_int) -> Option<c_int> {
        self.i += 1;
        match self.number() {
            Some(n) if self.peek() == b'$' => {
                self.i += 1;
                Some(n)
            }
            Some(_) => None,
            None => {
                *argpos += 1;
                Some(*argpos - 1)
            }
        }
    }
}

struct Directive {
    /// -1: not given
    width: c_int,
    /// -1: not given
    precision: c_int,
    arg: c_int,
    flags: u32,
    isfloat: bool,
    conversion: u8,
}

/// Parses behind the %. None: invalid.
#[inline]
unsafe fn parse(f: &mut Format, args: &Args, argpos: &mut c_int) -> Option<Directive> {
    let (mut width, mut precision, mut arg, mut flags) = (-1, -1, -1, 0);
    let zero = f.peek() == b'0';
    if let Some(n) = f.number() {
        if f.peek() == b'$' {
            arg = n;
            f.i += 1;
        } else {
            width = n;
            if zero {
                flags |= ZEROPAD;
                if width == 0 {
                    width = -1; // it was just a flag
                }
            }
        }
    }
    if width < 0 {
        loop {
            flags |= match f.peek() {
                b'#' => ALTERNATE,
                b'0' => ZEROPAD,
                b'-' => LEFT,
                b' ' => SPACEPOSITIVE,
                b'+' => SIGNPOSITIVE,
                _ => break,
            };
            f.i += 1;
        }
        if f.peek() == b'*' {
            width = float_to_int(args.float(f.star(argpos)?));
        } else if let Some(n) = f.number() {
            width = n;
        } else {
            width = 0;
        }
        if width < 0 {
            flags |= LEFT;
            width = width.wrapping_neg();
        }
    }
    if f.peek() == b'.' {
        f.i += 1;
        if f.peek() == b'*' {
            precision = float_to_int(args.float(f.star(argpos)?));
        } else {
            precision = f.number()?;
        }
    }
    let mut isfloat = None;
    loop {
        match f.peek() {
            b'h' => isfloat = Some(true),
            b'l' | b'L' => isfloat = Some(false),
            b'j' | b'z' | b't' => {}
            _ => break,
        }
        f.i += 1;
    }
    let conversion = f.peek();
    if arg < 0 {
        arg = *argpos;
        *argpos += 1;
    }
    Some(Directive { width: width.max(0), precision, arg, flags, isfloat: isfloat.unwrap_or(conversion != b'i'), conversion })
}

/// the directive for the C library: %[flags]*[.*][size]conversion
struct Rebuilt {
    b: [u8; 16],
    len: usize,
}
impl Rebuilt {
    #[inline]
    fn new(d: &Directive) -> Rebuilt {
        let mut f = Rebuilt { b: [0; 16], len: 0 };
        f.push(b'%');
        for (flag, c) in [(ALTERNATE, b'#'), (ZEROPAD, b'0'), (LEFT, b'-'), (SPACEPOSITIVE, b' '), (SIGNPOSITIVE, b'+')] {
            if d.flags & flag != 0 && !(flag == ALTERNATE && matches!(d.conversion, b's' | b'c')) {
                f.push(c);
            }
        }
        f.push(b'*');
        if d.precision >= 0 {
            f.push(b'.');
            f.push(b'*');
        }
        if matches!(d.conversion, b'd' | b'i' | b'o' | b'u' | b'x' | b'X') {
            for &c in INT_SIZE {
                f.push(c);
            }
        }
        f.push(match d.conversion {
            b'v' => b'g',
            b'V' => b'G',
            c => c,
        });
        f
    }
    #[inline]
    fn push(&mut self, c: u8) {
        self.b[self.len] = c;
        self.len += 1;
    }
    #[inline]
    fn ptr(&self) -> *const c_char {
        self.b.as_ptr() as *const c_char
    }
}

/// Writes one directive to `out` (`size` > 1 bytes) and returns the length, -1 if it was cut. None: invalid.
unsafe fn directive(d: &Directive, args: &Args, out: *mut c_char, size: usize) -> Option<c_int> {
    // with the precision or without it
    macro_rules! print {
        ($value:expr) => {{
            let (f, value) = (Rebuilt::new(d), $value);
            if d.precision < 0 {
                dpsnprintf(out, size, f.ptr(), d.width, value)
            } else {
                dpsnprintf(out, size, f.ptr(), d.width, d.precision, value)
            }
        }};
    }
    let left = d.flags & LEFT != 0;
    // what is left of the buffer when no maximum is given
    let max = if d.precision < 0 { (size - 1) as c_int } else { d.precision } as usize;
    let arg = d.arg;
    let plain = d.precision < 0 && d.flags & (ALTERNATE | SPACEPOSITIVE | SIGNPOSITIVE) == 0;
    Some(match d.conversion {
        b'd' | b'i' => {
            let n = if d.isfloat { float_to_i64(args.float(arg)) } else { args.raw(arg, 0) as i64 };
            let quick = if plain { integer(out, size, n < 0, n.unsigned_abs(), None, d.width as usize, left, d.flags & ZEROPAD != 0) } else { None };
            quick.unwrap_or_else(|| print!(n))
        }
        b'o' | b'u' | b'x' | b'X' => {
            let n = if d.isfloat { float_to_u64(args.float(arg)) } else { args.raw(arg, 0) as i64 as u64 };
            let quick = if plain && d.conversion == b'u' { integer(out, size, false, n, None, d.width as usize, left, d.flags & ZEROPAD != 0) } else { None };
            quick.unwrap_or_else(|| print!(n))
        }
        b'e' | b'E' | b'f' | b'F' | b'g' | b'G' => print!(args.double(arg, 0, d.isfloat)),
        b'v' | b'V' => {
            let one = Rebuilt::new(d);
            let mut f = [0u8; 48];
            for k in 0..3 {
                let at = k * (one.len + 1);
                f[at..at + one.len].copy_from_slice(&one.b[..one.len]);
                f[at + one.len] = if k < 2 { b' ' } else { 0 };
            }
            let f = f.as_ptr() as *const c_char;
            let [x, y, z] = [0, 1, 2].map(|k| args.double(arg, k, d.isfloat));
            let (w, p) = (d.width, d.precision);
            if p < 0 {
                dpsnprintf(out, size, f, w, x, w, y, w, z)
            } else {
                dpsnprintf(out, size, f, w, p, x, w, p, y, w, p, z)
            }
        }
        b'c' => {
            let c = if d.isfloat { float_to_uint(args.float(arg)) } else { args.raw(arg, 0) as u32 };
            if d.flags & ALTERNATE != 0 {
                print!(c)
            } else {
                let mut buf: [c_char; 16] = [0; 16];
                fromchar(c as i32, buf.as_mut_ptr(), 16);
                strpad(out, size, buf.as_ptr(), left, d.width as usize, max)
            }
        }
        b's' => {
            let s = args.string(arg);
            if d.flags & ALTERNATE != 0 {
                print!(s)
            } else if d.flags & SIGNPOSITIVE != 0 {
                strpad(out, size, s, left, d.width as usize, max)
            } else {
                strpad_colorcodes(out, size, s, left, d.width as usize, max)
            }
        }
        _ => return None,
    })
}

/// sprintf(format, ...) into `out`. Returns the length. `invalid` gets the offset in `format` of a directive that ends
/// the output because it is invalid, or -1.
///
/// # Safety
/// `format` is NUL-terminated, `out` holds `size` > 1 bytes, `slots` points to the first of `argc` parameters of three
/// 32-bit values (the format itself), `prog` is what PRVM_GetString wants, `invalid` is writable. The strings do not
/// overlap `out`.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_sprintf(out: *mut c_char, size: usize, format: *const c_char, slots: *const c_int, argc: c_int, prog: *mut c_void, invalid: *mut c_int) -> usize {
    let args = Args { slots, argc, prog };
    let mut f = Format { s: bytes(format), i: 0 };
    let mut o = 0;
    let mut argpos = 1;
    *invalid = -1;
    // appends as much as fits in front of the terminator
    let put = |o: &mut usize, s: &[u8]| {
        let n = s.len().min(size - 1 - *o);
        core::ptr::copy_nonoverlapping(s.as_ptr(), (out as *mut u8).add(*o), n);
        *o += n;
    };
    while f.i < f.s.len() {
        let run = find_either(&f.s[f.i..], b'%', b'%').unwrap_or(f.s.len() - f.i);
        put(&mut o, &f.s[f.i..f.i + run]);
        f.i += run;
        if f.i == f.s.len() {
            break;
        }
        let start = f.i;
        f.i += 1;
        if f.peek() == b'%' {
            put(&mut o, b"%");
            f.i += 1;
            continue;
        }
        let Some(d) = parse(&mut f, &args, &mut argpos) else {
            *invalid = start as c_int;
            break;
        };
        // with a full buffer directives still use up their arguments
        if o < size - 1 {
            let Some(n) = directive(&d, &args, out.add(o), size - o) else {
                *invalid = start as c_int;
                break;
            };
            o = if n < 0 { o.saturating_sub(1) } else { o + n as usize };
        }
        f.i += 1;
    }
    *out.add(o) = 0;
    o
}
