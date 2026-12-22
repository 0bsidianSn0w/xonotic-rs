// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.


//! Messages and tokens: msg.rs and msg/*.rs against com_msg.c, com_crc16.c and the SZ_ and COM_ParseToken_ functions
//! of common.c. After every call the whole buffer (with the bytes behind it), all fields of the sizebuf_t, the result
//! bits, and com_token with its length and the text pointer must match.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_uint};
use std::hint::black_box;
use std::time::Instant;
use xrs::msg::{crc::*, read::*, token::*, write::*};
use xrs::sys::sizebuf_t;

extern "C" {
    static mut C_msg_errors: c_int;
    static mut C_msg_prints: c_int;
    static mut C_com_token: [u8; TOKEN_SIZE];
    static mut C_com_token_len: c_uint;
    fn C_SZ_GetSpace(b: *mut sizebuf_t, n: c_int) -> *mut u8;
    fn C_MSG_WriteString(b: *mut sizebuf_t, s: *const c_char);
    fn C_MSG_WriteUnterminatedString(b: *mut sizebuf_t, s: *const c_char);
    fn C_MSG_WriteCoord(b: *mut sizebuf_t, f: f32, p: c_uint);
    fn C_MSG_WriteVector(b: *mut sizebuf_t, v: *const f32, p: c_uint);
    fn C_MSG_WriteAngle(b: *mut sizebuf_t, f: f32, p: c_uint);
    fn C_MSG_ReadString(b: *mut sizebuf_t, s: *mut c_char, n: usize) -> *mut c_char;
    fn C_MSG_ReadString_len(b: *mut sizebuf_t, s: *mut c_char, n: usize) -> usize;
    fn C_MSG_ReadBytes(b: *mut sizebuf_t, n: usize, out: *mut u8) -> usize;
    fn C_MSG_ReadCoord(b: *mut sizebuf_t, p: c_uint) -> f32;
    fn C_MSG_ReadVector(b: *mut sizebuf_t, v: *mut f32, p: c_uint);
    fn C_MSG_ReadAngle(b: *mut sizebuf_t, p: c_uint) -> f32;
    fn C_CRC_Block(d: *const u8, n: usize) -> u16;
    fn C_CRC_Block_CaseInsensitive(d: *const u8, n: usize) -> u16;
    fn C_COM_BlockSequenceCRCByteQW(d: *mut u8, n: c_int, s: c_int) -> u8;
    fn C_COM_ParseToken_Simple(p: *mut *const c_char, nl: bool, bs: bool, co: bool) -> bool;
    fn C_COM_ParseToken_QuakeC(p: *mut *const c_char, nl: bool) -> bool;
    fn C_COM_ParseToken_VM_Tokenize(p: *mut *const c_char, nl: bool) -> bool;
    fn C_COM_ParseToken_Console(p: *mut *const c_char) -> bool;
}

/// the engine function the port calls when a buffer is full
#[no_mangle]
unsafe extern "C" fn SZ_GetSpace(b: *mut sizebuf_t, n: c_int) -> *mut u8 {
    C_SZ_GetSpace(b, n)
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
    /// coordinates and angles, exact halves of the fixed point formats, any bits (NaN, infinite, huge)
    fn f(&mut self) -> f32 {
        match self.n(6) {
            0 => f32::from_bits(self.u()),
            1 => (self.n(200001) as f32 - 100000.0) / 16.0,
            2 => (self.n(4001) as f32 - 2000.0) * (360.0 / 512.0),
            3 => (self.n(4001) as f32 - 2000.0) * (360.0 / 131072.0),
            4 => [0.0, -0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 2147483648.0, -2147483648.0, 268435456.0, -268435456.0, 2147483520.0, 0.49999997, -0.49999997][self.n(12) as usize],
            _ => (self.u() as f32 / 4294967296.0 - 0.5) * 8192.0,
        }
    }
    /// protocolversion_t, now and then not a valid one
    fn protocol(&mut self) -> c_uint {
        if self.n(50) == 0 { 16 + self.n(3) } else { self.n(16) }
    }
}

fn sizebuf(data: &mut [u8], maxsize: usize, cursize: usize) -> sizebuf_t {
    sizebuf_t { allowoverflow: true, overflowed: false, data: data.as_mut_ptr(), maxsize: maxsize as c_int, cursize: cursize as c_int, readcount: 0, badread: false }
}

fn state(b: &sizebuf_t) -> (bool, bool, c_int, c_int, c_int, bool) {
    (b.allowoverflow, b.overflowed, b.maxsize, b.cursize, b.readcount, b.badread)
}

unsafe fn counts() -> (c_int, c_int) {
    let r = (C_msg_errors, C_msg_prints);
    C_msg_errors = 0;
    C_msg_prints = 0;
    r
}

#[test]
fn write_matches() {
    let mut r = Rng(1);
    let (mut prints, mut errors) = (0, 0);
    for round in 0..40000 {
        // room behind maxsize: the stubbed Host_Error returns, so a too long write goes on behind the end
        let mut da = vec![0xa5u8; 1024];
        let mut db = da.clone();
        let max = r.n(if round % 2 == 0 { 40 } else { 400 }) as usize;
        let mut a = sizebuf(&mut da, max, 0);
        let mut b = sizebuf(&mut db, max, 0);
        a.allowoverflow = r.n(4) != 0;
        b.allowoverflow = a.allowoverflow;
        for _ in 0..r.n(20) {
            let p = r.protocol();
            let v = [r.f(), r.f(), r.f()];
            let op = r.n(5);
            let longest = [1, 12, 200][r.n(3) as usize];
            let mut s: Vec<u8> = (0..r.n(longest)).map(|_| 1 + r.n(255) as u8).collect();
            s.push(0);
            let s = if r.n(20) == 0 { std::ptr::null() } else { s.as_ptr() as *const c_char };
            unsafe {
                match op {
                    0 => C_MSG_WriteString(&mut a, s),
                    1 => C_MSG_WriteUnterminatedString(&mut a, s),
                    2 => C_MSG_WriteCoord(&mut a, v[0], p),
                    3 => C_MSG_WriteVector(&mut a, v.as_ptr(), p),
                    _ => C_MSG_WriteAngle(&mut a, v[0], p),
                }
                let ca = counts();
                match op {
                    0 => xrs_msg_write_string(&mut b, s),
                    1 => xrs_msg_write_unterminated_string(&mut b, s),
                    2 => xrs_msg_write_coord(&mut b, v[0], p),
                    3 => xrs_msg_write_vector(&mut b, v.as_ptr(), p),
                    _ => xrs_msg_write_angle(&mut b, v[0], p),
                }
                assert_eq!((state(&a), ca), (state(&b), counts()), "op {op} protocol {p} {v:?} max {max}");
                errors += ca.0;
                prints += ca.1;
            }
            assert_eq!(da, db, "op {op} protocol {p} {v:?} max {max}");
        }
    }
    assert!(prints > 1000 && errors > 1000, "{prints} {errors}");
}

#[test]
fn read_matches() {
    let mut r = Rng(2);
    let mut bad = 0;
    for round in 0..60000 {
        let size = r.n(if round % 2 == 0 { 30 } else { 600 }) as usize;
        let zeros = 1 + r.n(60);
        let mut data: Vec<u8> = (0..size + 8).map(|_| if r.n(zeros) == 0 { 0 } else { r.n(256) as u8 }).collect();
        let mut a = sizebuf(&mut data, size, size);
        // also a message already read past its end, as a bad svc_ can leave it
        a.readcount = if r.n(30) == 0 { size as c_int + r.n(5) as c_int } else { 0 };
        let mut b = a;
        for _ in 0..1 + r.n(16) {
            if r.n(8) == 0 {
                a.badread = false;
                b.badread = false;
            }
            let p = r.protocol();
            let op = r.n(6);
            let n = [0, 1, 2, r.n(20) as usize, r.n(700) as usize][r.n(5) as usize];
            let (mut oa, mut ob) = ([0x5au8; 720], [0x5au8; 720]);
            let (mut va, mut vb) = ([7.0f32; 4], [7.0f32; 4]);
            let (sa, sb) = (oa.as_mut_ptr() as *mut c_char, ob.as_mut_ptr() as *mut c_char);
            let (ra, rb) = unsafe {
                match op {
                    0 => {
                        assert_eq!(C_MSG_ReadString(&mut a, sa, n), sa);
                        xrs_msg_read_string(&mut b, sb, n);
                        (0, 0)
                    }
                    1 => (C_MSG_ReadString_len(&mut a, sa, n), xrs_msg_read_string(&mut b, sb, n)),
                    2 => (C_MSG_ReadBytes(&mut a, n, oa.as_mut_ptr()), xrs_msg_read_bytes(&mut b, n, ob.as_mut_ptr())),
                    3 => (C_MSG_ReadCoord(&mut a, p).to_bits() as usize, xrs_msg_read_coord(&mut b, p).to_bits() as usize),
                    4 => {
                        C_MSG_ReadVector(&mut a, va.as_mut_ptr(), p);
                        xrs_msg_read_vector(&mut b, vb.as_mut_ptr(), p);
                        (0, 0)
                    }
                    _ => (C_MSG_ReadAngle(&mut a, p).to_bits() as usize, xrs_msg_read_angle(&mut b, p).to_bits() as usize),
                }
            };
            let what = format!("op {op} protocol {p} n {n} size {size}");
            assert_eq!((ra, state(&a), va.map(f32::to_bits)), (rb, state(&b), vb.map(f32::to_bits)), "{what}");
            assert!(oa == ob, "{what}");
            bad += a.badread as u32;
        }
    }
    assert!(bad > 10000, "{bad}");
}

/// every 16-bit and 8-bit value through the fixed point readers
#[test]
fn read_all_shorts() {
    for i in 0..=65535u16 {
        let mut d = i.to_le_bytes();
        for p in 0..16 {
            let (mut a, mut b) = (sizebuf(&mut d, 2, 2), sizebuf(&mut d, 2, 2));
            unsafe {
                assert_eq!(C_MSG_ReadCoord(&mut a, p).to_bits(), xrs_msg_read_coord(&mut b, p).to_bits());
                a.readcount = 0;
                b.readcount = 0;
                assert_eq!(C_MSG_ReadAngle(&mut a, p).to_bits(), xrs_msg_read_angle(&mut b, p).to_bits());
            }
            assert_eq!(state(&a), state(&b));
        }
    }
}

#[test]
fn crc_matches() {
    let mut r = Rng(3);
    let data: Vec<u8> = (0..70000).map(|_| r.u() as u8).collect();
    let check = |d: &[u8]| unsafe {
        assert_eq!(C_CRC_Block(d.as_ptr(), d.len()), xrs_crc_block(d.as_ptr(), d.len()), "{}", d.len());
        assert_eq!(C_CRC_Block_CaseInsensitive(d.as_ptr(), d.len()), xrs_crc_block_case_insensitive(d.as_ptr(), d.len()), "{}", d.len());
    };
    for n in 0..300 {
        for _ in 0..20 {
            let at = r.n(1000) as usize;
            check(&data[at..at + n]);
        }
    }
    for b in 0..=255u8 {
        check(&[b]);
        check(&[b'x', b]);
        check(&[b; 65]);
    }
    check(&data);
    unsafe {
        assert_eq!(xrs_crc_block(std::ptr::null(), 0), C_CRC_Block(std::ptr::null(), 0));
        for i in 0..20000 {
            let at = r.n(1000) as usize;
            let len = r.n(100) as c_int;
            let seq = match i % 3 { 0 => i, 1 => r.u() as c_int, _ => -(r.n(5000) as c_int) };
            let mut d = data[at..at + 100].to_vec();
            assert_eq!(C_COM_BlockSequenceCRCByteQW(d.as_mut_ptr(), len, seq), xrs_com_block_sequence_crc_byte_qw(d.as_ptr(), len, seq), "len {len} seq {seq}");
        }
    }
}

/// the C writes to one global com_token, so only one test may run it at a time
static COM_TOKEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

const TOKENISERS: u32 = 8 + 2 + 2 + 1;

unsafe fn c_token(which: u32, p: *mut *const c_char) -> bool {
    let bit = |n: u32| which >> n & 1 != 0;
    match which {
        0..=7 => C_COM_ParseToken_Simple(p, bit(0), bit(1), bit(2)),
        8 | 9 => C_COM_ParseToken_QuakeC(p, bit(0)),
        10 | 11 => C_COM_ParseToken_VM_Tokenize(p, bit(0)),
        _ => C_COM_ParseToken_Console(p),
    }
}

unsafe fn rust_token(which: u32, p: *mut *const c_char, token: *mut c_char, len: *mut c_uint) -> bool {
    let bit = |n: u32| which >> n & 1 != 0;
    match which {
        0..=7 => xrs_com_parsetoken_simple(p, bit(0), bit(1), bit(2), token, len),
        8..=11 => xrs_com_parsetoken_quakec(p, bit(0), token, len),
        _ => xrs_com_parsetoken_console(p, token, len),
    }
}

/// Tokenises `text` to its end with both; returns (tokens, times the C ran over the terminator).
fn compare_tokens(text: &[u8], which: u32) -> (u32, u32) {
    // Behind the terminator: quotes, so that the C stops soon when it runs over it
    let mut t = text.to_vec();
    t.extend(b"\0\"'\"'\0\0");
    let base = t.as_ptr() as *const c_char;
    let show = || String::from_utf8_lossy(&text[..text.len().min(200)]).into_owned();
    let mut token = vec![0x5au8; TOKEN_SIZE];
    let mut len = 77;
    unsafe {
        let ctoken = &mut *(&raw mut C_com_token);
        ctoken.fill(0x5a);
        let (mut pa, mut pb) = (base, base);
        let mut tokens = 0;
        loop {
            let ra = c_token(which, &mut pa);
            let rb = rust_token(which, &mut pb, token.as_mut_ptr() as *mut c_char, &mut len);
            if ra && pa.offset_from(base) as usize > text.len() {
                // the C escaped the terminator: the same token up to there, and the port stays inside
                assert!(rb && pb == base.add(text.len()), "{which} {:?}", show());
                assert_eq!(ctoken[..len as usize], token[..len as usize]);
                assert_eq!((ctoken[len as usize], token[len as usize]), (0, 0));
                return (tokens, 1);
            }
            assert_eq!((ra, pa, C_com_token_len), (rb, pb, len), "{which} {:?}", show());
            assert!(ctoken[..] == token[..], "{which} {:?}", show());
            if !ra {
                assert!(pa.is_null());
                // and once more from null
                assert!(!rust_token(which, &mut pb, token.as_mut_ptr() as *mut c_char, &mut len) && pb.is_null() && len == 0);
                return (tokens, 0);
            }
            tokens += 1;
        }
    }
}

#[test]
fn tokens_match() {
    let _lock = COM_TOKEN.lock().unwrap();
    let mut r = Rng(4);
    let bits: [&[u8]; 30] = [
        b" ", b"\t", b"\n", b"\r", b"\r\n", b"//", b"/*", b"*/", b"/*/", b"/", b"*", b"\"", b"\"", b"'", b"\\", b"\\n", b"\\t", b"\\\"", b"\\\\", b"{", b"}", b"(", b")", b"[]", b":",
        b",;", b"\x01\x0b", b"\xff\xe0", b"\x80", b"\\'",
    ];
    let (mut tokens, mut overruns) = (0, 0);
    for _ in 0..25000 {
        let mut t = vec![];
        let words = 1 + r.n(4);
        for _ in 0..r.n(30) {
            if r.n(4) < words {
                t.extend((0..1 + r.n(9)).map(|_| b'a' + r.n(26) as u8));
            }
            if r.n(3) != 0 {
                t.extend(bits[r.n(30) as usize]);
            }
        }
        for which in 0..TOKENISERS {
            let (a, b) = compare_tokens(&t, which);
            tokens += a;
            overruns += b;
        }
    }
    assert!(tokens > 1_000_000 && overruns > 100, "{tokens} {overruns}");
    // any byte, alone and inside a word
    for b in 1..=255u8 {
        for t in [vec![b], vec![b'a', b, b'c', b' ', b'd'], vec![b'"', b, b'"'], vec![b'"', b'\\', b, b'"', b'x']] {
            (0..TOKENISERS).for_each(|w| { compare_tokens(&t, w); });
        }
    }
}

#[test]
fn long_tokens_match() {
    let _lock = COM_TOKEN.lock().unwrap();
    let mut r = Rng(5);
    for n in (TOKEN_SIZE - 4..TOKEN_SIZE + 4).chain([1000, 40000]) {
        let word: Vec<u8> = (0..n).map(|_| b'a' + r.n(26) as u8).collect();
        for (open, close) in [("", " next"), ("", ""), ("\"", "\" next"), ("\"", ""), ("'", "' next"), ("/*", "*/ next"), ("//", "\nnext"), ("\"\\\\", "\\n\\\"\" next")] {
            let t = [open.as_bytes(), &word, close.as_bytes()].concat();
            (0..TOKENISERS).for_each(|w| { compare_tokens(&t, w); });
        }
        let escapes = [b"\"", &b"\\n\\\\\\\"".repeat(n / 3)[..], b"\" next"].concat();
        (0..TOKENISERS).for_each(|w| { compare_tokens(&escapes, w); });
    }
}

/// ns per call, best of several runs
fn time(calls: u32, mut f: impl FnMut()) -> f64 {
    (0..9)
        .map(|_| {
            let t = Instant::now();
            for _ in 0..calls {
                f();
            }
            t.elapsed().as_nanos() as f64 / calls as f64
        })
        .fold(f64::MAX, f64::min)
}

/// cargo test --release -p xrs --features difftest --test msg_diff -- --ignored --nocapture --test-threads=1
#[test]
#[ignore]
fn bench() {
    let _lock = COM_TOKEN.lock().unwrap();
    let show = |name: &str, c: f64, rust: f64| println!("{name:28} C {c:9.2} ns  Rust {rust:9.2} ns  C/Rust {:.2}", c / rust);
    let mut r = Rng(6);
    let data: Vec<u8> = (0..1 << 16).map(|_| b'a' + r.n(26) as u8).collect();
    unsafe {
        for n in [4usize, 8, 16, 25, 40, 64, 256, 65536] {
            let k = if n > 1000 { 100 } else { 200000 };
            let d = data.as_ptr();
            show(&format!("CRC_Block {n}"), time(k, || { black_box(C_CRC_Block(black_box(d), n)); }), time(k, || { black_box(xrs_crc_block(black_box(d), n)); }));
            if n <= 64 {
                show(&format!("  case insensitive {n}"), time(k, || { black_box(C_CRC_Block_CaseInsensitive(black_box(d), n)); }), time(k, || { black_box(xrs_crc_block_case_insensitive(black_box(d), n)); }));
            }
        }
        for n in [4usize, 15, 60, 1000] {
            let mut d = data[..n].to_vec();
            d.push(0);
            let mut a = sizebuf(&mut d, n + 1, n + 1);
            let mut out = [0u8; 2048];
            let o = out.as_mut_ptr() as *mut c_char;
            show(&format!("ReadString {n}"), time(100000, || { a.readcount = 0; black_box(C_MSG_ReadString_len(&mut a, o, 2048)); }), time(100000, || { a.readcount = 0; black_box(xrs_msg_read_string(&mut a, o, 2048)); }));
            show(&format!("ReadBytes {n}"), time(100000, || { a.readcount = 0; black_box(C_MSG_ReadBytes(&mut a, n, o as *mut u8)); }), time(100000, || { a.readcount = 0; black_box(xrs_msg_read_bytes(&mut a, n, o as *mut u8)); }));
            let mut m = [0u8; 2048];
            let mut w = sizebuf(&mut m, 2048, 0);
            let s = d.as_ptr() as *const c_char;
            show(&format!("WriteString {n}"), time(100000, || { w.cursize = 0; C_MSG_WriteString(black_box(&mut w), s); }), time(100000, || { w.cursize = 0; xrs_msg_write_string(black_box(&mut w), s); }));
        }
        for (name, p) in [("DP7", 2), ("DP4", 5), ("QW", 12)] {
            let mut m = [1u8; 1200];
            let mut a = sizebuf(&mut m, 1200, 1200);
            let mut v = [1.5f32, -200.0, 33.0];
            let vp = v.as_mut_ptr();
            show(&format!("ReadCoord {name}"), time(100000, || { a.readcount = 0; black_box(C_MSG_ReadCoord(black_box(&mut a), p)); }), time(100000, || { a.readcount = 0; black_box(xrs_msg_read_coord(black_box(&mut a), p)); }));
            show(&format!("ReadAngle {name}"), time(100000, || { a.readcount = 0; black_box(C_MSG_ReadAngle(black_box(&mut a), p)); }), time(100000, || { a.readcount = 0; black_box(xrs_msg_read_angle(black_box(&mut a), p)); }));
            show(&format!("ReadVector {name}"), time(100000, || { a.readcount = 0; C_MSG_ReadVector(black_box(&mut a), vp, p); }), time(100000, || { a.readcount = 0; xrs_msg_read_vector(black_box(&mut a), vp, p); }));
            v = [1.5, -200.0, 33.0];
            let vp = v.as_ptr();
            show(&format!("WriteCoord {name}"), time(100000, || { a.cursize = 0; C_MSG_WriteCoord(black_box(&mut a), 33.3, p); }), time(100000, || { a.cursize = 0; xrs_msg_write_coord(black_box(&mut a), 33.3, p); }));
            show(&format!("WriteAngle {name}"), time(100000, || { a.cursize = 0; C_MSG_WriteAngle(black_box(&mut a), 33.3, p); }), time(100000, || { a.cursize = 0; xrs_msg_write_angle(black_box(&mut a), 33.3, p); }));
            show(&format!("WriteVector {name}"), time(100000, || { a.cursize = 0; C_MSG_WriteVector(black_box(&mut a), vp, p); }), time(100000, || { a.cursize = 0; xrs_msg_write_vector(black_box(&mut a), vp, p); }));
        }
        // shader script, entity lump and console command like text
        let mut shader = String::new();
        let mut ents = String::new();
        let mut console = String::new();
        for i in 0..200 {
            shader += &format!("textures/map/wall_{i}\n{{\n\tqer_editorimage textures/map/wall_{i}.tga\n\tsurfaceparm nomarks // no decals\n\t{{\n\t\tmap $lightmap\n\t\trgbGen identity\n\t\ttcMod scroll 0.{i} 1\n\t}}\n}}\n\n");
            ents += &format!("{{\n\"classname\" \"info_player_deathmatch\"\n\"origin\" \"{i} -512 {i}.5\"\n\"angle\" \"90\"\n}}\n");
            console += &format!("seta cl_some_setting_{i} \"0.{i}\" \"a description of it\"; bind x \"+use; say \\\"hi\\\"\"\n");
        }
        for (name, text) in [("shader", shader), ("entities", ents), ("console", console)] {
            let t = std::ffi::CString::new(text).unwrap();
            for (fname, which) in [("Simple", 4), ("Simple nl", 5), ("QuakeC", 8), ("Console", 12)] {
                let mut token = vec![0u8; TOKEN_SIZE];
                let mut len = 0;
                let mut n = 0;
                let c = time(10, || { let mut p = t.as_ptr(); n = 0; while c_token(which, &mut p) { n += 1; } });
                let ru = time(10, || { let mut p = t.as_ptr(); while rust_token(which, &mut p, token.as_mut_ptr() as *mut c_char, &mut len) {} });
                show(&format!("{fname}, {name}"), c / n as f64, ru / n as f64);
            }
        }
    }
}
