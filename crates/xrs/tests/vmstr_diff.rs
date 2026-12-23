// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The string builtins and string helpers: vmstr/*.rs, called through the engine's C around it, against the original
//! C. Both write what they return, every tempstring and every warning to a log; logs, return values and output buffers
//! (with the bytes behind them) must match. Strings are built from words, digits, UTF-8 characters, broken UTF-8, color
//! codes, quotes, backslashes and random bytes, short ones and ones around the size of a tempstring, with utf8_enable
//! 0 and 1. They have zeros behind them, so the places where the C reads past the end of a string find nothing there.
#![cfg(feature = "difftest")]
#![allow(non_snake_case)]

use std::ffi::{c_char, c_int, c_void};
use std::time::Instant;

/// the engine's C calls the Rust: naming one function links the crate (and with it the C)
#[used]
static LINK: unsafe extern "C" fn(*const c_char) -> c_int = xrs::vmstr::altstr::xrs_altstr_count;

/// max_strings, num_strings, strings, origin, flags
#[repr(C)]
struct StringBuffer {
    max: c_int,
    num: c_int,
    strings: *mut *mut c_char,
    origin: *const c_char,
    flags: u8,
}

macro_rules! both {
    ($($c:ident $r:ident ($($a:ident: $t:ty),*) -> $ret:ty;)*) => { extern "C" { $(fn $c($($a: $t),*) -> $ret; fn $r($($a: $t),*) -> $ret;)* } }
}
both! {
    C_InfoString_GetValue R_InfoString_GetValue(b: *const c_char, k: *const c_char, v: *mut c_char, n: usize) -> usize;
    C_InfoString_SetValue R_InfoString_SetValue(b: *mut c_char, n: usize, k: *const c_char, v: *const c_char) -> ();
    C_InfoString_Print R_InfoString_Print(b: *const c_char) -> ();
    C_COM_ToLowerString R_COM_ToLowerString(s: *const c_char, o: *mut c_char, n: usize) -> usize;
    C_COM_ToUpperString R_COM_ToUpperString(s: *const c_char, o: *mut c_char, n: usize) -> usize;
    C_COM_StringLengthNoColors R_COM_StringLengthNoColors(s: *const c_char, n: usize, v: *mut bool) -> usize;
    C_COM_StringDecolorize R_COM_StringDecolorize(s: *const c_char, n: usize, o: *mut c_char, m: usize, e: bool) -> usize;
    C_COM_ReadAndTokenizeLine R_COM_ReadAndTokenizeLine(t: *mut *const c_char, a: *mut *mut c_char, m: c_int, b: *mut c_char, n: c_int, c: *const c_char) -> c_int;
    C_base64_encode R_base64_encode(b: *mut u8, n: usize, m: usize) -> usize;
}
extern "C" {
    fn xrs_test_set_utf8(on: i32);
    fn vmstr_call(side: c_int, which: c_int, argc: c_int);
    fn vmstr_token(side: c_int, out: *mut c_int, i: c_int);
    static mut vmstr_globals: [c_int; 64];
    static mut vmstr_strings: [*const c_char; 64];
    static mut vmstr_buffer: StringBuffer;
    static vmstr_log: [u8; 1 << 18];
    static mut vmstr_loglen: c_int;
}

/// as in difftest/vmstr.rs
const VM: [&str; 27] = [
    "ftos", "substring", "strreplace", "strireplace", "tokenizebyseparator", "chr", "chr2str", "altstr_count", "altstr_prepare", "altstr_set", "altstr_ins", "buf_sort", "buf_implode", "bufstr_find", "matchpattern", "strstrofs", "str2chr", "strconv", "strpad", "digest_hex", "uri_escape", "uri_unescape", "sprintf", "strdecolorize", "infoadd", "infoget", "strtolower",
];
fn index(name: &str) -> c_int {
    VM.iter().position(|v| *v == name).unwrap() as c_int
}

const MAX: usize = 16384;
/// the C functions use static buffers and utf8_enable: one test at a time
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }
    fn n(&mut self, n: u32) -> u32 {
        (self.u() >> 3) % n
    }
    fn pick<T: Copy>(&mut self, s: &[T]) -> T {
        s[self.n(s.len() as u32) as usize]
    }
    /// a piece of text without NULs
    fn piece(&mut self, v: &mut Vec<u8>) {
        match self.n(14) {
            0..=3 => {
                for _ in 0..1 + self.n(7) {
                    v.push(self.pick(b"abcABCxyzXYZ"));
                }
            }
            4 => v.extend((self.n(20001) as i32 - 10000).to_string().bytes()),
            5 => v.push(self.pick(b" \t\n\r")),
            6 => v.extend(self.pick(&["é", "Ä", "ß", "ж", "Ж", "€", "\u{e012}", "\u{e0e1}", "😀", "ǅ", "\u{10ffff}", "İ"]).bytes()),
            7 => v.extend(self.pick(&[&b"\x80"[..], b"\xc3", b"\xe2\x82", b"\xf0\x9f\x98", b"\xc0\x80", b"\xff", b"\xed\xa0\x80", b"\x80\x81\x82\x83\x84\x85\x86\x87"])),
            8 => v.extend(self.pick(&["^1", "^x1aF", "^^", "^", "^x12", "^x", "^z", "^^1", "^xG00"]).bytes()),
            9 => v.push(self.pick(b"\\\\'\"%/.:;,")),
            10 => v.extend(self.pick(&["%41", "%00", "%4", "%zz", "%e2%82%ac", "ab*", "*", "?", "\\'", "//"]).bytes()),
            11 => v.push(1 + self.n(255) as u8),
            12 => v.extend(self.pick(&["name", "\\name\\", "\\k\\v", "\\", "\\\\"]).bytes()),
            _ => v.push(self.pick(b"aA0")),
        }
    }
    fn short(&mut self) -> Vec<u8> {
        let mut v = vec![];
        for _ in 0..self.n(9) {
            self.piece(&mut v);
        }
        v
    }
    /// mostly short; now and then around the size of a tempstring, or longer
    fn text(&mut self) -> Vec<u8> {
        let mut v = self.short();
        if self.n(40) == 0 {
            let size = [MAX - 3 + self.n(6) as usize, MAX / 3 + self.n(9) as usize, MAX - 40 + self.n(60) as usize, 2 * MAX][self.n(4) as usize];
            let ascii = self.n(2) == 0;
            while v.len() < size {
                if ascii {
                    v.extend(b"some words ");
                } else {
                    self.piece(&mut v);
                }
            }
            v.truncate(size);
        }
        v
    }
    /// any bits, but seldom a float the C library could pad to: writing gigabytes of spaces takes its time
    fn bits(&mut self) -> u32 {
        loop {
            let b = self.u();
            if !(3e5..2147483648.0).contains(&f32::from_bits(b).abs()) || self.n(3000) == 0 {
                return b;
            }
        }
    }
    fn float(&mut self) -> f32 {
        match self.n(8) {
            0 => f32::from_bits(self.bits()),
            1 => self.pick(&[0.0, -0.0, f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 2147483648.0, -2147483648.0, 9223372036854775808.0, 1.8446744e19, 1.2e19, -9223372036854775808.0, 1e30, 0.5, 1e-9, 4294967296.0, 16777216.0]),
            2 => (self.n(400001) as f32 - 200000.0) / 64.0,
            3 => -(self.n(300) as f32),
            _ => self.n(400) as f32,
        }
    }
    /// an index or a length into short text
    fn small(&mut self) -> f32 {
        match self.n(8) {
            0 => self.float(),
            1 => -(self.n(30) as f32),
            _ => self.n(30) as f32,
        }
    }
}

/// strings that stay where they are, with zeros behind them
struct Strings(Vec<Vec<u8>>);
impl Strings {
    fn new(v: Vec<Vec<u8>>) -> Strings {
        Strings(v.into_iter().map(|mut s| {
            s.retain(|c| *c != 0);
            s.resize(s.len() + 64, 0);
            s
        }).collect())
    }
    fn ptr(&self, i: usize) -> *const c_char {
        self.0[i].as_ptr() as *const c_char
    }
    fn show(&self) -> Vec<String> {
        self.0.iter().map(|s| String::from_utf8_lossy(&s[..s.len().min(300)]).trim_end_matches('\0').to_string()).collect()
    }
}

#[derive(Clone, Copy, Debug)]
enum Arg {
    S(usize),
    F(f32),
    I(c_int),
    V([f32; 3]),
}
use Arg::*;

fn set_args(st: &Strings, args: &[Arg]) {
    unsafe {
        for i in 0..st.0.len() {
            vmstr_strings[i] = st.ptr(i);
        }
        vmstr_globals = [0; 64];
        for (i, a) in args.iter().enumerate() {
            let slot = 4 + 3 * i;
            match *a {
                S(n) => vmstr_globals[slot] = n as c_int,
                F(f) => vmstr_globals[slot] = f.to_bits() as c_int,
                I(n) => vmstr_globals[slot] = n,
                V(v) => (0..3).for_each(|k| vmstr_globals[slot + k] = v[k].to_bits() as c_int),
            }
        }
    }
}
fn call(side: c_int, which: c_int, argc: usize) -> (c_int, Vec<u8>) {
    unsafe {
        vmstr_globals[1] = 0x5555;
        vmstr_call(side, which, argc as c_int);
        (vmstr_globals[1], log())
    }
}
fn log() -> Vec<u8> {
    unsafe { vmstr_log[..vmstr_loglen as usize].to_vec() }
}

#[track_caller]
fn check(name: &str, st: &Strings, args: &[Arg]) -> Vec<u8> {
    let which = index(name);
    set_args(st, args);
    let a = call(0, which, args.len());
    let b = call(1, which, args.len());
    if a != b {
        let cut = |s: &[u8]| String::from_utf8_lossy(&s[..s.len().min(600)]).to_string();
        let at = a.1.iter().zip(&b.1).position(|(x, y)| x != y);
        panic!("{name} {args:?} {:?}\n C {:#x} {:?}\n R {:#x} {:?}\n lengths {} {} first difference {at:?}", st.show(), a.0, cut(&a.1), b.0, cut(&b.1), a.1.len(), b.1.len());
    }
    if name == "tokenizebyseparator" {
        for i in 0..40 {
            let (mut x, mut y) = ([0; 3], [0; 3]);
            unsafe {
                vmstr_token(0, x.as_mut_ptr(), i);
                vmstr_token(1, y.as_mut_ptr(), i);
            }
            assert_eq!(x, y, "token {i} of {:?}", st.show());
        }
    }
    a.1
}

fn utf8(on: u32) {
    unsafe { xrs_test_set_utf8(on as i32) }
}

#[test]
fn builtins_match() {
    let _l = lock();
    let mut r = Rng(77);
    for round in 0..25000 {
        utf8(round & 1);
        let (a, b, c) = (r.text(), r.short(), r.text());
        // now and then something that is certainly found
        let sub = |r: &mut Rng, s: &[u8]| {
            let i = r.n(s.len() as u32 + 1) as usize;
            s[i..(i + r.n(4) as usize).min(s.len())].to_vec()
        };
        let mut inside = sub(&mut r, &a);
        if r.n(3) == 0 {
            inside.iter_mut().for_each(|c| *c ^= if c.is_ascii_alphabetic() { 0x20 } else { 0 });
        }
        let st = Strings::new(vec![vec![], a, b, c, inside, sub(&mut r, b".,: ab"), sub(&mut r, b"xy//;;")]);
        let (f, g) = (r.small(), r.small());
        check("ftos", &st, &[F(r.float())]);
        check("substring", &st, &[S(1), F(f), F(g)]);
        for (s, w) in [(4, 2), (2, 3), (5, 6), (4, 0)] {
            check("strreplace", &st, &[S(s), S(w), S(1)]);
            check("strireplace", &st, &[S(s), S(w), S(1)]);
        }
        let seps = [S(1), S(4), S(5), S(6), S(2), S(0), S(5), S(6)];
        let at = r.n(3) as usize;
        let args: Vec<Arg> = [S(1)].iter().chain(&seps[1 + at..1 + at + 1 + r.n(5) as usize]).copied().collect();
        check("tokenizebyseparator", &st, &args);
        check("chr", &st, &[F(r.float())]);
        let n = r.n(9) as usize;
        let chars: Vec<Arg> = (0..n).map(|_| F(if r.n(4) == 0 { r.float() } else { r.pick(&[65.0, 233.0, 8364.0, 128512.0, 57344.0, 57361.0, 1114111.0, 1114112.0, 2047.0, 2048.0, 65535.0, 65536.0]) })).collect();
        check("chr2str", &st, &chars);
        check("altstr_count", &st, &[S(1)]);
        check("altstr_prepare", &st, &[S(1)]);
        check("strstrofs", &st, &[S(1), S(4)]);
        check("strstrofs", &st, &[S(1), S(4), F(f)]);
        check("str2chr", &st, &[S(1), F(f)]);
        let mode = |r: &mut Rng| F(r.n(8) as f32);
        check("strconv", &st, &[mode(&mut r), mode(&mut r), mode(&mut r), S(1), S(2)]);
        check("strpad", &st, &[F(if r.n(9) == 0 { r.pick(&[16383.0, 16384.0, -16383.0, -16384.0, 70000.0]) } else if g.abs() < 1e5 || r.n(500) == 0 { g } else { 3.0 }), S(1), S(2)]);
        let digest = Strings::new(vec![vec![], r.pick(&["MD4", "SHA256", "x"]).into(), r.short()]);
        check("digest_hex", &digest, &[S(1), S(2)]);
        check("uri_escape", &st, &[S(1), S(2)]);
        check("uri_unescape", &st, &[S(1), S(2)]);
        check("strdecolorize", &st, &[S(1)]);
        check("strtolower", &st, &[S(1)]);
        // the offset of an empty string is behind its end in the C
        let offset = if st.0[1][0] == 0 { 0.0 } else { f };
        // several stars take exponential time in long text
        let slow = |i: usize| st.0[1].len() > 300 && st.0[i].iter().filter(|c| **c == b'*').count() > 1;
        for (i, skip) in [(4, false), (2, false), (2, true)] {
            let mut args = vec![S(1), S(i), F(r.n(7) as f32 - 1.0)];
            if skip {
                args.push(F(offset));
            }
            if !slow(i) {
                check("matchpattern", &st, &args);
            }
        }
    }
}

#[test]
fn altstrings_match() {
    let _l = lock();
    let mut r = Rng(5);
    for _ in 0..150000 {
        let mut s = vec![];
        for _ in 0..r.n(6) {
            s.push(b'\'');
            for _ in 0..r.n(4) {
                s.push(r.pick(b"ab\\' "));
            }
            s.push(b'\'');
        }
        if r.n(50) == 0 {
            s.extend(std::iter::repeat_n(b'z', MAX - 60));
        }
        let mut set = vec![];
        for _ in 0..r.n(5) {
            set.push(r.pick(b"xy\\' "));
        }
        let st = Strings::new(vec![vec![], s, set]);
        let n = F(if r.n(30) == 0 { r.float() } else { r.n(9) as f32 - 2.0 });
        check("altstr_count", &st, &[S(1)]);
        check("altstr_prepare", &st, &[S(1)]);
        check("altstr_set", &st, &[S(1), n, S(2)]);
        check("altstr_ins", &st, &[S(1), n, S(2)]);
    }
    // escapes up to the end of the buffer
    for n in MAX - 6..MAX + 3 {
        for fill in [&b"\\a"[..], b"'", b"a"] {
            let s: Vec<u8> = fill.iter().copied().cycle().take(n).collect();
            let st = Strings::new(vec![vec![], s]);
            check("altstr_prepare", &st, &[S(1)]);
        }
    }
}

#[test]
fn string_buffers_match() {
    let _l = lock();
    let mut r = Rng(9);
    utf8(1);
    for round in 0..20000 {
        let num = 1 + if round % 50 == 0 { r.n(400) } else { r.n(12) } as usize;
        let big = r.n(30) == 0;
        let strings: Vec<Option<Vec<u8>>> = (0..num).map(|_| match r.n(8) {
            0 => None,
            1 => Some(vec![]),
            _ if big => Some(vec![b'a' + r.n(3) as u8; r.n(4000) as usize]),
            2..=4 => Some((0..r.n(5)).map(|_| r.pick(b"abA\xe9")).collect()),
            _ => Some(r.short()),
        }).collect();
        let keep = Strings::new(strings.iter().map(|s| s.clone().unwrap_or_default()).collect());
        let ptrs: Vec<*mut c_char> = strings.iter().enumerate().map(|(i, s)| if s.is_some() { keep.ptr(i) as *mut c_char } else { std::ptr::null_mut() }).collect();
        let sep = if big && r.n(2) == 0 { vec![b'-'; r.n(9000) as usize] } else { r.short() };
        let pattern: Vec<u8> = match r.n(4) {
            0 => r.short(),
            1 => (0..r.n(4)).map(|_| r.pick(b"abA*?")).collect(),
            2 => [&b"*"[..], strings[0].as_deref().unwrap_or(b"")].concat(),
            _ => strings[num / 2].clone().unwrap_or_default(),
        };
        let st = Strings::new(vec![vec![], sep, pattern]);
        let load = || unsafe {
            // the C frees the array when it is empty after sorting
            extern "C" {
                fn malloc(n: usize) -> *mut c_void;
                fn free(p: *mut c_void);
            }
            free(vmstr_buffer.strings as *mut c_void);
            vmstr_buffer.strings = malloc(num * 8) as *mut *mut c_char;
            std::ptr::copy_nonoverlapping(ptrs.as_ptr(), vmstr_buffer.strings, num);
            vmstr_buffer.max = num as c_int;
            vmstr_buffer.num = num as c_int;
        };
        load();
        check("buf_implode", &st, &[F(7.0), S(1)]);
        let rule = F(r.n(7) as f32 - 0.5);
        let from = F(r.n(num as u32 + 2) as f32);
        check("bufstr_find", &st, &[F(7.0), S(2), rule]);
        check("bufstr_find", &st, &[F(7.0), S(2), rule, from, F(1.0 + r.n(3) as f32)]);
        let sort = [F(7.0), F(r.pick(&[0.0, 1.0, 2.0, 3.0, -1.0, 1000.0])), F(r.n(2) as f32)];
        let mut results = vec![];
        for side in 0..2 {
            load();
            set_args(&st, &sort);
            let out = call(side, index("buf_sort"), 3);
            let b = unsafe { &*(&raw const vmstr_buffer) };
            let after: Vec<_> = (0..b.num as usize).map(|i| unsafe { *b.strings.add(i) }).collect();
            results.push((out, b.max, after));
        }
        assert_eq!(results[0], results[1], "{sort:?} {:?}", keep.show());
    }
    // no such buffer
    let st = Strings::new(vec![vec![], b"a".to_vec()]);
    check("buf_implode", &st, &[F(3.0), S(1)]);
    check("bufstr_find", &st, &[F(3.0), S(1), F(1.0)]);
    check("buf_sort", &st, &[F(3.0), F(1.0), F(1.0)]);
}

/// buf_implode around the size of a tempstring: where it stops, and where only the separator in front is too much
#[test]
fn implode_limit_matches() {
    let _l = lock();
    for total in MAX - 6..MAX + 4 {
        for sep in ["", "-", "--=="] {
            for empty_first in [false, true] {
                let keep = Strings::new(vec![b"abc".to_vec(), vec![b'x'; total - 3 - sep.len()], b"tail".to_vec()]);
                let mut p = [keep.ptr(0), keep.ptr(1), keep.ptr(2)].map(|p| p as *mut c_char).to_vec();
                if empty_first {
                    p.insert(0, std::ptr::null_mut());
                }
                let num = p.len() as c_int;
                unsafe { vmstr_buffer = StringBuffer { max: num, num, strings: p.as_mut_ptr(), origin: std::ptr::null(), flags: 0 } };
                check("buf_implode", &Strings::new(vec![vec![], sep.into()]), &[F(7.0), S(1)]);
                // (not freed by the next test)
                unsafe { vmstr_buffer = StringBuffer { max: 0, num: 0, strings: std::ptr::null_mut(), origin: std::ptr::null(), flags: 0 } };
            }
        }
    }
}

#[test]
fn ftos_matches() {
    let _l = lock();
    let st = Strings::new(vec![vec![]]);
    // every exponent, and all whole numbers of interest
    for hi in 0..512u32 {
        for lo in [0, 1, 0x400000, 0x7fffff, 0x3fffff, 0x123456, hi.wrapping_mul(2654435761) & 0x7fffff] {
            check("ftos", &st, &[F(f32::from_bits(hi << 23 | lo))]);
        }
    }
    for i in -70000..70000 {
        check("ftos", &st, &[F(i as f32)]);
    }
}

#[test]
fn sprintf_matches() {
    let _l = lock();
    let mut r = Rng(3);
    let mut invalid = 0;
    let mut cut = 0;
    for round in 0..200000 {
        utf8(round & 1);
        // characters in front, more than directives: text cut at the very start moves the C out of its buffer
        let mut f = vec![b'='; 12];
        if r.n(60) == 0 {
            f.resize(MAX - 30 + r.n(32) as usize, b'=');
        }
        for _ in 0..r.n(5) {
            if r.n(3) == 0 {
                f.push(r.pick(b"ab %"));
            }
            f.push(b'%');
            let number = |r: &mut Rng, f: &mut Vec<u8>| {
                let n = match r.n(40) {
                    0 => r.pick(&["99999999999999999999", "4294967295", "2147483648", "16384", "16383", "007", "4294967299", "9223372036854775807"]).to_string(),
                    _ => r.n(24).to_string(),
                };
                f.extend(n.bytes());
            };
            if r.n(5) == 0 {
                f.extend(r.n(10).to_string().bytes());
                f.push(b'$');
            }
            for _ in 0..[0, 0, 0, 1, 1, 2, 3][r.n(7) as usize] {
                f.push(r.pick(b"#0- +0-"));
            }
            match r.n(6) {
                0 | 1 => number(&mut r, &mut f),
                2 => f.push(b'*'),
                3 if r.n(3) == 0 => f.extend(format!("*{}$", r.n(9)).bytes()),
                _ => {}
            }
            if r.n(3) == 0 {
                f.push(b'.');
                match r.n(6) {
                    0 => f.push(b'*'),
                    1 => f.extend(format!("*{}$", r.n(9)).bytes()),
                    2 if r.n(9) == 0 => {}
                    _ => number(&mut r, &mut f),
                }
            }
            if r.n(4) == 0 {
                f.push(r.pick(b"hlLjzt"));
            }
            f.push(if r.n(60) == 0 { 1 + r.n(255) as u8 } else { r.pick(b"diouxXeEfFgGvVcssssdd%") });
            if r.n(200) == 0 {
                f.pop();
                break;
            }
        }
        let st = Strings::new(vec![vec![], f, r.text(), r.short(), r.short()]);
        let args: Vec<Arg> = std::iter::once(S(1))
            .chain((0..r.n(8)).map(|_| match r.n(8) {
                0 | 1 => S(2 + r.n(3) as usize),
                2 => I(r.bits() as c_int),
                3 => I(r.n(200) as c_int - 100),
                4 => V([r.float(), r.float(), r.float()]),
                5 => F(r.small()),
                _ => F(r.float()),
            }))
            .collect();
        // floats as string numbers pick any of the 64 slots
        unsafe { (0..64).for_each(|i| vmstr_strings[i] = st.ptr(0)) };
        let log = check("sprintf", &st, &args);
        invalid += log.windows(7).any(|w| w == b"invalid") as u32;
        cut += log.windows(9).any(|w| w == b"truncated") as u32;
    }
    assert!(invalid > 1000 && cut > 1000, "{invalid} {cut}");
}

/// where the C leaves its buffers, or never returns: here the Rust alone
#[test]
fn out_of_bounds_is_safe() {
    let _l = lock();
    let long = vec![b'q'; MAX - 1];
    let st = Strings::new(vec![vec![], b"%99999sabc".to_vec(), long.clone(), [b"'a'".to_vec(), long].concat(), b"zz".to_vec()]);
    let run = |name: &str, args: &[Arg]| {
        set_args(&st, args);
        call(1, index(name), args.len())
    };
    assert!(run("sprintf", &[S(1), S(4)]).1.ends_with(b"{3:abc\0}"));
    for f in ["altstr_set", "altstr_ins"] {
        assert!(run(f, &[S(3), F(0.0), S(2)]).1.windows(7).any(|w| w == b"{16383:"), "{f}");
    }
    run("matchpattern", &[S(0), S(4), F(1.0), F(1e9)]);
    let mut p = [st.ptr(4) as *mut c_char, std::ptr::null_mut()];
    unsafe {
        vmstr_buffer = StringBuffer { max: 2, num: 2, strings: p.as_mut_ptr(), origin: std::ptr::null(), flags: 0 };
        for (from, step, found) in [(-3.0, 1.0, 0.0), (0.0, 0.0, 0.0), (1.0, 0.0, -1.0), (1.0, -1.0, 0.0), (-1.0, -1.0, -1.0), (1.0, 2147483520.0, -1.0)] {
            assert_eq!(run("bufstr_find", &[F(7.0), S(4), F(1.0), F(from), F(step)]).0 as u32, f32::to_bits(found), "{from} {step}");
        }
        vmstr_buffer = StringBuffer { max: 0, num: 0, strings: std::ptr::null_mut(), origin: std::ptr::null(), flags: 0 };
    }
}

/// calls both sides with a buffer of `size` bytes and guard bytes behind it; the buffers, results and logs must match
#[track_caller]
fn buffers<T: PartialEq + std::fmt::Debug>(size: usize, fill: &[u8], what: impl std::fmt::Debug, mut f: impl FnMut(bool, *mut c_char) -> T) {
    let mut run = |rust| {
        let mut b = vec![0xa5u8; size + 32];
        b[..fill.len()].copy_from_slice(fill);
        unsafe { vmstr_loglen = 0 };
        let x = f(rust, b.as_mut_ptr() as *mut c_char);
        (x, b, String::from_utf8_lossy(&log()).to_string())
    };
    let (c, r) = (run(false), run(true));
    assert!(c == r, "{what:?} size {size}\n C {:?} {:?} {}\n R {:?} {:?} {}", c.0, String::from_utf8_lossy(&c.1[..size.min(300)]), c.2, r.0, String::from_utf8_lossy(&r.1[..size.min(300)]), r.2);
}

#[test]
fn common_functions_match() {
    let _l = lock();
    let mut r = Rng(21);
    for round in 0..200000 {
        utf8(round & 1);
        let st = Strings::new(vec![r.text()]);
        let s = st.ptr(0);
        let len = st.0[0].len() - 64;
        let size = match r.n(4) {
            0 => len + 1 + r.n(9) as usize,
            _ => r.n(20) as usize,
        };
        let limit = r.n(3) as usize * r.n(30) as usize;
        let escape = r.n(2) == 0;
        unsafe {
            buffers(size, &[], st.show(), |rust, o| if rust { R_COM_ToLowerString(s, o, size) } else { C_COM_ToLowerString(s, o, size) });
            buffers(size, &[], st.show(), |rust, o| if rust { R_COM_ToUpperString(s, o, size) } else { C_COM_ToUpperString(s, o, size) });
            buffers(size, &[], (limit, escape, st.show()), |rust, o| if rust { R_COM_StringDecolorize(s, limit, o, size, escape) } else { C_COM_StringDecolorize(s, limit, o, size, escape) });
            buffers(1, &[], (limit, st.show()), |rust, o| if rust { R_COM_StringLengthNoColors(s, limit, o as *mut bool) } else { C_COM_StringLengthNoColors(s, limit, o as *mut bool) });
        }
        let n = r.n(40) as usize;
        let data: Vec<u8> = (0..n).map(|_| r.u() as u8).collect();
        let size = n + r.n(30) as usize;
        buffers(size, &data, n, |rust, o| unsafe { if rust { R_base64_encode(o as *mut u8, n, size) } else { C_base64_encode(o as *mut u8, n, size) } });
        // lines
        let mut text = vec![];
        for _ in 0..r.n(8) {
            text.extend(r.pick(&["word", "\"quoted words\"", " ", "\t", "\n", "\r\n", "\r", "// comment", "/", "\"", "a\"b", "\"\"", "\"open"]).bytes());
        }
        let st = Strings::new(vec![text, r.pick(&["//", "", "#", "wo"]).into()]);
        let (max, size) = (r.n(6) as c_int, r.n(60) as usize);
        let comment = if r.n(4) == 0 { std::ptr::null() } else { st.ptr(1) };
        buffers(size, &[], (max, st.show()), |rust, o| unsafe {
            let mut argv = [std::ptr::null_mut(); 6];
            let mut p = st.ptr(0);
            let f = if rust { R_COM_ReadAndTokenizeLine } else { C_COM_ReadAndTokenizeLine };
            let n = f(&mut p, argv.as_mut_ptr(), max, o, size as c_int, comment);
            (n, p, argv.map(|a| if a.is_null() { -1 } else { a.offset_from(o) }))
        });
    }
}

#[test]
fn infostrings_match() {
    let _l = lock();
    let mut r = Rng(31);
    let key = |r: &mut Rng| -> Vec<u8> {
        match r.n(12) {
            0 => r.short(),
            1 => vec![],
            _ => r.pick(&["name", "nam", "names", "a", "b", "*ip", "x\"y", "x\\y"]).into(),
        }
    };
    for _ in 0..150000 {
        let mut info = vec![];
        for _ in 0..r.n(7) {
            info.push(b'\\');
            info.extend(key(&mut r));
            info.push(b'\\');
            if r.n(6) != 0 {
                r.piece(&mut info);
            }
        }
        match r.n(12) {
            0 => info = r.short(),
            1 => {
                info.pop();
            }
            2 => info.extend(std::iter::repeat_n(b'v', MAX - 100 + r.n(200) as usize)),
            _ => {}
        }
        let value = if r.n(3) == 0 { vec![] } else { r.short() };
        let st = Strings::new(vec![info, key(&mut r), value, vec![]]);
        let what = st.show();
        let len = st.0[0].len() - 64;
        let null = r.n(50) == 0;
        let p = |i: usize| if null { std::ptr::null() } else { st.ptr(i) };
        let size = if r.n(3) == 0 { 100 } else { r.n(12) as usize };
        buffers(size, &[], &what, |rust, o| unsafe { if rust { R_InfoString_GetValue(st.ptr(0), p(1), o, size) } else { C_InfoString_GetValue(st.ptr(0), p(1), o, size) } });
        let size = len + 1 + if r.n(3) == 0 { 100 } else { r.n(20) as usize };
        buffers(size, &st.0[0][..len + 1], &what, |rust, o| unsafe { if rust { R_InfoString_SetValue(o, size, p(1), p(2)) } else { C_InfoString_SetValue(o, size, p(1), p(2)) } });
        buffers(0, &[], &what, |rust, _| unsafe { if rust { R_InfoString_Print(st.ptr(0)) } else { C_InfoString_Print(st.ptr(0)) } });
        let vm = Strings::new(vec![vec![], st.0[0].clone(), st.0[1].clone(), st.0[2].clone()]);
        check("infoget", &vm, &[S(1), S(2)]);
        check("infoadd", &vm, &[S(1), S(2), S(3)]);
    }
}

/// `cargo test --release -p xrs --features difftest --test vmstr_diff -- --ignored --nocapture bench`
#[test]
#[ignore]
fn bench() {
    let _l = lock();
    utf8(1);
    let info = b"\\gamename\\Xonotic\\modname\\data\\gameversion\\80600\\sv_maxclients\\16\\clients\\7\\bots\\0\\mapname\\stormkeep\\hostname\\Some Xonotic Server [ctf]\\protocol\\3\\qcstatus\\ctf:0.8.6:P9:S7".to_vec();
    let long: Vec<u8> = b"the quick brown fox jumps over the lazy dog. ".iter().copied().cycle().take(4000).collect();
    let st = Strings::new(vec![
        vec![],
        b"^1Some^7Player ^x4F8[clan]^7 of the game".to_vec(),
        b"%s^7: %d %s".to_vec(),
        b"%d:%02d %5.2f".to_vec(),
        b"gfx/hud/luma/weapon_vortex.tga some words more".to_vec(),
        b"vortex".to_vec(),
        b"devastator".to_vec(),
        b"1:2:33:44:some text:9:10:last one here".to_vec(),
        b":".to_vec(),
        info,
        b"qcstatus".to_vec(),
        "Ünïcödé pläyer".into(),
        long,
    ]);
    let many: Vec<Vec<u8>> = (0..300u32).map(|i| format!("map_{:03}_{}", i.wrapping_mul(2654435761) % 997, i).into_bytes()).collect();
    let many = Strings::new(many);
    let mut ptrs: Vec<*mut c_char> = (0..300).map(|i| many.ptr(i) as *mut c_char).collect();
    let order = ptrs.clone();
    unsafe { vmstr_buffer = StringBuffer { max: 300, num: 300, strings: ptrs.as_mut_ptr(), origin: std::ptr::null(), flags: 0 } };
    let cases: &[(&str, &str, Vec<Arg>)] = &[
        ("strings and a number", "sprintf", vec![S(2), S(1), F(42.0), S(4)]),
        ("numbers", "sprintf", vec![S(3), F(3.0), F(7.0), F(12.375)]),
        ("whole", "ftos", vec![F(1234.0)]),
        ("fraction", "ftos", vec![F(0.375)]),
        ("ascii", "substring", vec![S(1), F(10.0), F(12.0)]),
        ("from the end", "substring", vec![S(1), F(-8.0), F(5.0)]),
        ("unicode", "substring", vec![S(11), F(4.0), F(6.0)]),
        ("4000 bytes, one", "substring", vec![S(12), F(3500.0), F(1.0)]),
        ("found", "strreplace", vec![S(5), S(6), S(4)]),
        ("4000 bytes", "strreplace", vec![S(8), S(6), S(12)]),
        ("found", "strireplace", vec![S(5), S(6), S(4)]),
        ("8 tokens", "tokenizebyseparator", vec![S(7), S(8)]),
        ("one", "chr2str", vec![F(233.0)]),
        ("word", "strstrofs", vec![S(4), S(5)]),
        ("ascii", "str2chr", vec![S(1), F(20.0)]),
        ("name", "strdecolorize", vec![S(1)]),
        ("ascii", "strtolower", vec![S(1)]),
        ("unicode", "strtolower", vec![S(11)]),
        ("last key", "infoget", vec![S(9), S(10)]),
        ("last key", "infoadd", vec![S(9), S(10), S(5)]),
        ("name", "strconv", vec![F(1.0), F(2.0), F(1.0), S(1)]),
        ("name", "strpad", vec![F(60.0), S(1)]),
        ("path", "uri_escape", vec![S(4)]),
        ("path", "uri_unescape", vec![S(4)]),
        ("300 strings", "buf_implode", vec![F(7.0), S(8)]),
        ("300 strings", "buf_sort", vec![F(7.0), F(0.0), F(0.0)]),
        ("300 strings, last", "bufstr_find", vec![F(7.0), S(5), F(4.0)]),
    ];
    for (what, name, args) in cases {
        set_args(&st, args);
        let which = index(name);
        let n = if what.starts_with("300") { 200 } else { 5000 };
        let mut best = [f64::MAX; 2];
        for k in 0..60 {
            let t = Instant::now();
            for _ in 0..n {
                if *name == "buf_sort" {
                    ptrs.copy_from_slice(&order);
                }
                unsafe { vmstr_call(k & 1, which, args.len() as c_int) };
            }
            let ns = t.elapsed().as_nanos() as f64 / n as f64;
            best[(k & 1) as usize] = best[(k & 1) as usize].min(ns);
        }
        println!("{name:20} {what:22} C {:9.1} ns  Rust {:9.1} ns  {:5.2}x", best[0], best[1], best[0] / best[1]);
    }
    unsafe { vmstr_buffer = StringBuffer { max: 0, num: 0, strings: std::ptr::null_mut(), origin: std::ptr::null(), flags: 0 } };
}
