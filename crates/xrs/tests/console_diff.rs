// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The console: all of console.c with the Rust port behind it against the original C. Both get the same prints, key
//! lines, players, maps and cvars, and write everything that leaves the console to a log: bytes for the terminal, the log
//! file and rcon, sounds, drawing calls with the bits of their coordinates. The logs must be the same, and so must the
//! line buffer behind them. Sounds, files, packets and drawing print something themselves now and then, as they do when
//! something is missing. Lines are drawn many times, with fonts, sizes and the screen changing in between, so a wrong
//! line in the memory of console/wrap.rs shows.
#![cfg(feature = "difftest")]
#![allow(non_snake_case)]

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::time::Instant;
use xrs::sys::{dp_font_t, ft2_font_s};
use xrs::text::FontMap;

/// as in console_harness.c
#[repr(C)]
#[derive(Clone)]
struct Config {
    time: f64,
    realtime: f64,
    textsize: f32,
    notify: f32,
    notifytime: f32,
    notifysize: f32,
    notifyalign: f32,
    chattime: f32,
    chatsize: f32,
    chatwidth: f32,
    chatrect_x: f32,
    chatrect_y: f32,
    conwidth: f32,
    conheight: f32,
    brightness: f32,
    contrast: f32,
    snapping: f32,
    chat: c_int,
    chatpos: c_int,
    chatrect: c_int,
    align_set: c_int,
    transfusion: c_int,
    developer: c_int,
    developer_extra: c_int,
    colortranslation: c_int,
    special: c_int,
    timestamps: c_int,
    terminal: c_int,
    dedicated: c_int,
    chatsound: c_int,
    teamsound: c_int,
    rcon: c_int,
    udp: c_int,
    logfile: c_int,
    stripcolors: c_int,
    recurse: c_int,
    utf8: c_int,
    vidwidth: c_int,
    vidheight: c_int,
    kerning: c_int,
    incmaps: c_int,
    generation: c_int,
    nickflags: c_int,
    fonts: *mut dp_font_t,
    timeformat: *const c_char,
}

macro_rules! sides {
    ($($field:ident $c:ident $r:ident ($($a:ident: $t:ty),*) $(-> $ret:ty)?;)*) => {
        extern "C" { $(fn $c($($a: $t),*) $(-> $ret)?; fn $r($($a: $t),*) $(-> $ret)?;)* }
        struct Side { $($field: unsafe extern "C" fn($($t),*) $(-> $ret)?),* }
        static C: Side = Side { $($field: $c),* };
        static R: Side = Side { $($field: $r),* };
    }
}
sides! {
    config conref_con_test_config conxrs_con_test_config(c: *const Config);
    buffer conref_con_test_buffer conxrs_con_test_buffer(textsize: c_int, maxlines: c_int);
    quiet conref_con_test_quiet conxrs_con_test_quiet(q: c_int);
    print conref_con_test_print conxrs_con_test_print(mask: u32, s: *const c_char);
    center conref_con_test_center conxrs_con_test_center(width: c_int, s: *const c_char);
    centerprint conref_con_test_centerprint conxrs_con_test_centerprint(s: *const c_char);
    linewidth conref_con_test_linewidth conxrs_con_test_linewidth(w: c_int);
    flushlog conref_con_test_flushlog conxrs_con_test_flushlog();
    dump conref_con_test_dump conxrs_con_test_dump();
    clear conref_con_test_clear conxrs_con_test_clear();
    addline conref_con_test_addline conxrs_con_test_addline(s: *const c_char, len: c_int, mask: u32);
    findprev conref_con_test_findprev conxrs_con_test_findprev(must: u32, mustnot: u32, start: c_int) -> c_int;
    clearnotify conref_con_test_clearnotify conxrs_con_test_clearnotify();
    state conref_con_test_state conxrs_con_test_state();
    drawnotify conref_con_test_drawnotify conxrs_con_test_drawnotify(input: c_int);
    drawconsole conref_con_test_drawconsole conxrs_con_test_drawconsole(lines: c_int, back: c_int);
    resize conref_con_test_resize conxrs_con_test_resize();
    input conref_con_test_input conxrs_con_test_input(chat: c_int, s: *const c_char, pos: c_int, insert: c_int, mode: c_int);
    drawinput conref_con_test_drawinput conxrs_con_test_drawinput(chat: c_int, x: f32, y: f32, size: f32);
    list conref_con_test_list conxrs_con_test_list(k: c_int, i: c_int, s: *const c_char);
    players conref_con_test_players conxrs_con_test_players(n: c_int, names: *const *const c_char);
    complete conref_con_test_complete conxrs_con_test_complete(chat: c_int) -> c_int;
    maps conref_con_test_maps conxrs_con_test_maps(n: c_int);
    map conref_con_test_map conxrs_con_test_map(i: c_int, name: *const c_char, data: *const c_void, size: c_int, ent: *const c_char);
    getmaplist conref_con_test_getmaplist conxrs_con_test_getmaplist(s: *const c_char);
    log conref_con_test_log conxrs_con_test_log(n: *mut c_int) -> *const c_char;
}
extern "C" {
    fn xrs_test_set_utf8(on: i32);
    static mut xrs_test_fmaps: [*mut FontMap; 16];
}

/// both sides keep state in statics: one test at a time, and always the same calls on both
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

unsafe fn log(s: &Side) -> &'static [u8] {
    let mut n = 0;
    let p = (s.log)(&mut n);
    std::slice::from_raw_parts(p as *const u8, n as usize)
}
/// runs `f` on both sides and compares the logs; returns the log's length
#[track_caller]
unsafe fn both(what: &str, f: impl Fn(&Side)) -> &'static [u8] {
    f(&C);
    f(&R);
    let (a, b) = (log(&C), log(&R));
    assert!(a.len() < 1 << 26, "log too small");
    if a != b {
        let k = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        let from = k.saturating_sub(300);
        panic!("{what}: differs at {k} (lengths {} {})\nC: {:?}\nR: {:?}", a.len(), b.len(), String::from_utf8_lossy(&a[from..a.len().min(k + 200)]), String::from_utf8_lossy(&b[from..b.len().min(k + 200)]));
    }
    a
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
    fn one(&mut self, n: u32) -> bool {
        self.n(n) == 0
    }
    fn f(&mut self) -> f32 {
        self.u() as f32 / 4294967296.0
    }
    fn pick<T: Copy>(&mut self, s: &[T]) -> T {
        s[self.n(s.len() as u32) as usize]
    }
    /// text without NULs: words, color codes whole and broken, characters of the graphical font, UTF-8 whole and broken
    fn text(&mut self, pieces: u32, newlines: bool) -> Vec<u8> {
        let mut v = vec![];
        for _ in 0..self.n(pieces + 1) {
            match self.n(16) {
                0..=4 => {
                    for _ in 0..1 + self.n(9) {
                        v.push(self.pick(b"abcdefxyzABCXYZ0123456789.,"));
                    }
                }
                5 | 6 => v.push(b' '),
                7 | 8 => {
                    v.push(b'^');
                    v.push(b'0' + self.n(10) as u8);
                }
                9 => {
                    v.extend(b"^x");
                    for _ in 0..3 {
                        v.push(self.pick(b"0123456789abcdefABCDEF"));
                    }
                }
                10 => v.extend(self.pick(&[&b"^"[..], b"^^", b"^^^", b"^x", b"^x1", b"^xfg0", b"^x12", b"^z", b"^^1", b"^^x123", b"^1^2^1^1"])),
                11 => v.extend(char::from_u32(0xe000 + self.n(256)).unwrap().to_string().bytes()),
                12 => v.extend(self.pick(&["é", "ж", "€", "😀", "\u{e100}"]).bytes()),
                13 => v.extend(self.pick(&[&b"\x80"[..], b"\xc3", b"\xe2\x82", b"\xf0\x9f\x98", b"\xff", b"\xee\x80", b"\x80\x81\x82\x83\x84\x85\x86\x87\x88\xee\x80\xb1"])),
                14 => v.push(1 + self.n(255) as u8),
                _ if newlines => v.push(self.pick(b"\n\n\n\r")),
                _ => v.push(b'_'),
            }
        }
        if !newlines {
            v.retain(|c| *c != b'\n' && *c != b'\r');
        }
        v
    }
}
fn cstr(mut v: Vec<u8>) -> CString {
    v.retain(|c| *c != 0);
    CString::new(v).unwrap()
}

struct Fonts {
    fonts: Vec<dp_font_t>,
    maps: Vec<Box<FontMap>>,
}
impl Fonts {
    fn new() -> Fonts {
        unsafe { Fonts { fonts: (0..8).map(|_| std::mem::zeroed()).collect(), maps: (0..16).map(|_| Box::new(std::mem::zeroed())).collect() } }
    }
    fn change(&mut self, r: &mut Rng) {
        for f in &mut self.fonts {
            f.width_of.iter_mut().for_each(|w| *w = 0.3 + r.f() * 0.7);
            f.width_of_ft2.iter_mut().flatten().for_each(|w| *w = 0.3 + r.f() * 0.7);
            f.settings.scale = r.pick(&[1.0, 1.0, 0.8, 1.3]);
            f.maxwidth = f.settings.scale;
            f.ft2 = if r.one(2) { std::ptr::null_mut() } else { 0x1000 as *mut ft2_font_s };
        }
        for (k, m) in self.maps.iter_mut().enumerate() {
            for g in m.glyphs.iter_mut() {
                g.image = r.one(8);
                g.advance_x = 0.2 + r.f() * 0.8;
            }
            unsafe { xrs_test_fmaps[k] = if r.one(5) { std::ptr::null_mut() } else { &mut **m } };
        }
    }
}

fn config(fonts: &mut Fonts) -> Config {
    Config {
        time: 100.0,
        realtime: 0.0,
        textsize: 8.0,
        notify: 4.0,
        notifytime: 3.0,
        notifysize: 8.0,
        notifyalign: 0.0,
        chattime: 30.0,
        chatsize: 8.0,
        chatwidth: 0.5,
        chatrect_x: 0.1,
        chatrect_y: 0.7,
        conwidth: 640.0,
        conheight: 480.0,
        brightness: 0.0,
        contrast: 1.0,
        snapping: 1.0,
        chat: 0,
        chatpos: 0,
        chatrect: 0,
        align_set: 0,
        transfusion: 0,
        developer: 0,
        developer_extra: 0,
        colortranslation: 1,
        special: 1,
        timestamps: 0,
        terminal: 1,
        dedicated: 0,
        chatsound: 1,
        teamsound: 0,
        rcon: 0,
        udp: 0,
        logfile: 0,
        stripcolors: 0,
        recurse: 0,
        utf8: 1,
        vidwidth: 1280,
        vidheight: 960,
        kerning: 1,
        incmaps: 0,
        generation: 1,
        nickflags: 11,
        fonts: fonts.fonts.as_mut_ptr(),
        timeformat: c"[%H] ".as_ptr(),
    }
}
unsafe fn set(c: &Config) {
    xrs_test_set_utf8(c.utf8);
    (C.config)(c);
    (R.config)(c);
}

const MASKS: [u32; 6] = [8, 8, 8, 4, 128, 1];

#[test]
fn printing() {
    let _g = lock();
    let mut r = Rng(1);
    let mut fonts = Fonts::new();
    fonts.change(&mut r);
    let long: Vec<CString> = [16382, 16383, 16384, 16300, 8190, 20].iter().map(|n| cstr(vec![b'T'; *n])).collect();
    let (mut bytes, mut nets, mut again) = (0, 0, 0);
    for _ in 0..1500 {
        let mut c = config(&mut fonts);
        unsafe {
            let size = r.pick(&[40, 200, 3000, 1048576]);
            let lines = r.pick(&[1, 2, 7, 60, 16384]);
            let whole = size < 5000;
            both("buffer", |s| (s.buffer)(size, lines));
            for _ in 0..3 {
                c.time += r.f() as f64 * 4.0 - 1.0;
                c.utf8 = !r.one(4) as c_int;
                c.colortranslation = r.pick(&[1, 1, 2, 2, 3, 3, 0, -1, -2, 4]);
                c.special = !r.one(4) as c_int;
                c.developer = r.pick(&[0, 1]);
                c.timestamps = r.one(4) as c_int;
                c.timeformat = if r.one(6) { long[r.n(long.len() as u32) as usize].as_ptr() } else { c"[%H] ".as_ptr() };
                c.terminal = !r.one(8) as c_int;
                c.dedicated = r.one(12) as c_int;
                c.chatsound = !r.one(4) as c_int;
                c.teamsound = r.one(2) as c_int;
                c.rcon = r.one(8) as c_int;
                c.udp = r.one(8) as c_int;
                c.logfile = r.one(3) as c_int;
                c.stripcolors = r.one(2) as c_int;
                // with a time as long as the line, every character printed by a callback is a line of 16 KB: too much to log
                c.recurse = if CStr::from_ptr(c.timeformat).count_bytes() < 100 && r.one(3) { 1 + r.n(9) as c_int } else { 0 };
                c.brightness = r.pick(&[0.0, 0.0, 0.2, -0.5, 1.5, f32::NAN]);
                c.contrast = r.pick(&[1.0, 1.0, 0.7, 2.5, -1.0, f32::INFINITY]);
                set(&c);
                for _ in 0..r.n(12) {
                    let mut v = r.text(10, true);
                    match r.n(8) {
                        0 => v.insert(0, 1 + r.n(3) as u8),
                        1 => {
                            v.insert(0, 1);
                            v.insert(1, 40);
                        }
                        2 => v = vec![1 + r.n(3) as u8],
                        _ => {}
                    }
                    if r.one(60) {
                        let n = 8100 + r.n(400) as usize;
                        while v.len() < n {
                            let pieces = r.pick(&[1, 30, 30]);
                            v.extend(r.text(pieces, false));
                        }
                    }
                    if !r.one(3) {
                        v.push(b'\n');
                    }
                    v.retain(|c| *c != 0);
                    if v.last().is_some_and(|c| (1..=3).contains(c)) {
                        // the C reads past the end of a message that ends with a chat code
                        v.push(b'x');
                    }
                    let (m, mask) = (cstr(v), r.pick(&MASKS));
                    let l = both("print", |s| (s.print)(mask, m.as_ptr()));
                    bytes += l.len();
                    nets += l.windows(4).any(|w| w == b"net ") as u32;
                    again += l.windows(7).any(|w| w == b" failed") as u32;
                }
                both("flush", |s| (s.flushlog)());
                if whole {
                    both("state", |s| (s.state)());
                }
                if r.one(4) {
                    both("dump", |s| (s.dump)());
                    both("clearnotify", |s| (s.clearnotify)());
                }
            }
            // whole lines again, so that nothing is left over for the next round
            c.timeformat = c"".as_ptr();
            c.timestamps = 0;
            c.recurse = 0;
            c.dedicated = 0;
            set(&c);
            both("print", |s| (s.print)(8, c"\n\n".as_ptr()));
        }
    }
    assert!(bytes > 1_000_000 && nets > 20 && again > 300, "{bytes} {nets} {again}");
}
/// a message that ends after its chat code goes on with the next one; the C would read past its end
#[test]
fn only_a_chat_code() {
    let _g = lock();
    let mut fonts = Fonts::new();
    let c = config(&mut fonts);
    unsafe {
        set(&c);
        both("buffer", |s| (s.buffer)(3000, 5));
        for code in 1..4u8 {
            (C.print)(8, cstr(vec![code, b'x', b'\n']).as_ptr());
            (R.print)(8, cstr(vec![code]).as_ptr());
            (R.print)(8, c"x\n".as_ptr());
            both("state", |s| (s.state)());
        }
    }
}

/// every RGB code in every mode, every pair of a color and the next
#[test]
fn all_colors() {
    let _g = lock();
    let mut fonts = Fonts::new();
    let mut c = config(&mut fonts);
    unsafe {
        both("buffer", |s| (s.buffer)(3000, 5));
        for mode in [1, 2, 3, 0] {
            c.colortranslation = mode;
            set(&c);
            for k in 0..4096 {
                let m = CString::new(format!("a^x{k:03x}b^{}c^x{:03X}\n", k % 10, (k * 7) & 4095)).unwrap();
                both("color", |s| (s.print)(8, m.as_ptr()));
            }
            for k in 0..100 {
                let m = CString::new(format!("^{}^{}a^{}\n", k / 10, k % 10, k % 7)).unwrap();
                both("digits", |s| (s.print)(8, m.as_ptr()));
            }
        }
        // every character of the font
        for utf8 in [0, 1] {
            c.utf8 = utf8;
            c.logfile = 1;
            c.stripcolors = 1;
            set(&c);
            for k in 1..256u32 {
                let m = cstr(if utf8 == 0 { vec![b'a', k as u8, b'b', b'\n'] } else { format!("a{}b\n", char::from_u32(0xe000 + k).unwrap()).into_bytes() });
                both("char", |s| (s.print)(8, m.as_ptr()));
                let m = cstr(vec![b'a', k as u8, b'b', b'\n']);
                both("char", |s| (s.print)(8, m.as_ptr()));
            }
        }
    }
}

#[test]
fn line_buffer() {
    let _g = lock();
    let mut r = Rng(2);
    let mut fonts = Fonts::new();
    let mut c = config(&mut fonts);
    for _ in 0..3000 {
        unsafe {
            let (size, lines) = (2 + r.n(90) as c_int, 1 + r.n(12) as c_int);
            both("buffer", |s| (s.buffer)(size, lines));
            for _ in 0..r.n(60) {
                c.time += r.f() as f64 - 0.3;
                set(&c);
                let n = if r.one(3) { r.n(100) } else { r.n(12) };
                let v: Vec<u8> = (0..n).map(|_| 1 + r.n(255) as u8).collect();
                let mask = r.n(256);
                both("add", |s| (s.addline)(v.as_ptr() as *const c_char, n as c_int, mask));
                if r.one(40) {
                    both("clear", |s| (s.clear)());
                }
                both("state", |s| (s.state)());
                let (must, mustnot) = (1 << r.n(8), 1 << r.n(8));
                assert_eq!((C.findprev)(must, mustnot, -1), (R.findprev)(must, mustnot, -1));
            }
        }
    }
}

#[test]
fn drawing() {
    let _g = lock();
    let mut r = Rng(3);
    let mut fonts = Fonts::new();
    fonts.change(&mut r);
    let mut c = config(&mut fonts);
    let mut draws = 0;
    for round in 0..500 {
        unsafe {
            // Prints while drawing may delete the line being drawn, when there is no room or after \r. The C then goes on
            // with whatever has overwritten it, the port with the lines it had: so only with room for all, and without \r.
            let size = r.pick(&[600, 5000, 100000]);
            let lines = if size == 600 { 9 } else { 400 };
            both("buffer", |s| (s.buffer)(size, lines));
            c.recurse = 0;
            c.terminal = 0;
            for _ in 0..25 {
                match r.n(12) {
                    0 => {
                        fonts.change(&mut r);
                        c.generation += 1;
                    }
                    1 => c.utf8 = !r.one(4) as c_int,
                    2 => {
                        c.conwidth = r.pick(&[640.0, 320.0, 800.0, 150.0, 37.5]);
                        c.conheight = r.pick(&[480.0, 200.0, 600.0]);
                    }
                    3 => {
                        c.vidwidth = r.pick(&[1280, 1920, 640]);
                        c.vidheight = r.pick(&[960, 1080, 480]);
                    }
                    4 => c.textsize = r.pick(&[8.0, 10.0, 12.5, 40.0]),
                    5 => {
                        c.notify = r.pick(&[4.0, 0.0, 10.0, 2.5, -1.0]);
                        c.notifysize = r.pick(&[8.0, 11.0, 0.0, 24.0]);
                        c.notifytime = r.pick(&[3.0, 0.0, 20.0]);
                        c.notifyalign = r.pick(&[0.0, 0.5, 1.0, 0.3]);
                        c.align_set = r.one(2) as c_int;
                    }
                    6 | 7 => {
                        c.chat = r.pick(&[0, 1, 4, 9, 9, -2]);
                        c.chatpos = r.pick(&[0, 1, 3, -1, -4]);
                        c.chatrect = r.one(2) as c_int;
                        c.chatsize = r.pick(&[8.0, 9.5, 13.0]);
                        // narrower than the "..." of a continued line: the C complains for every word
                        c.chatwidth = r.pick(&[0.5, 1.0, 0.2, 0.03]);
                        c.chattime = r.pick(&[30.0, 0.0, 5.0]);
                        c.transfusion = r.one(5) as c_int;
                    }
                    8 => {
                        c.snapping = r.pick(&[1.0, 0.0, 4.0]);
                        c.kerning = r.n(2) as c_int;
                    }
                    9 => c.developer = r.n(2) as c_int,
                    _ => {}
                }
                c.recurse = if size == 100000 && r.one(4) { 5 + r.n(20) as c_int } else { 0 };
                c.time += if r.one(30) { -3.0 } else { r.f() as f64 };
                c.realtime += r.f() as f64;
                set(&c);
                for _ in 0..r.n(4) {
                    let (pieces, newlines) = (r.pick(&[60, 12, 12, 12, 12]), r.one(6));
                    let mut v = r.text(pieces, newlines);
                    if r.one(3) {
                        v.insert(0, r.pick(&[1, 3]));
                    }
                    v.push(b'\n');
                    if size == 100000 {
                        v.retain(|c| *c != b'\r');
                    }
                    let (m, mask) = (cstr(v), r.pick(&MASKS));
                    both("print", |s| (s.print)(mask, m.as_ptr()));
                }
                let typed = cstr(r.text(12, false));
                let n = typed.as_bytes().len();
                let (pos, insert, mode) = (r.n(n as u32 + 1) as c_int, r.n(2) as c_int, r.pick(&[0, 1, -1]));
                let chat = r.n(2) as c_int;
                both("input", |s| (s.input)(chat, typed.as_ptr(), pos, insert, mode));
                both("resize", |s| (s.resize)());
                for frame in 0..2 {
                    let input = r.one(2) as c_int;
                    let l = both(&format!("notify, round {round} frame {frame}"), |s| (s.drawnotify)(input));
                    draws += l.windows(5).filter(|w| *w == b"draw ").count();
                    if r.one(2) {
                        let (lines, back) = (r.pick(&[0, 60, 200, 480]), r.pick(&[-1, -1, 0, 3, 40, 10000]));
                        let l = both(&format!("console, round {round} frame {frame}"), |s| (s.drawconsole)(lines, back));
                        draws += l.windows(5).filter(|w| *w == b"draw ").count();
                    }
                }
                both("state", |s| (s.state)());
            }
        }
    }
    assert!(draws > 100_000, "{draws}");
}

#[test]
fn input_line() {
    let _g = lock();
    let mut r = Rng(4);
    let mut fonts = Fonts::new();
    fonts.change(&mut r);
    let mut c = config(&mut fonts);
    unsafe {
        for _ in 0..6000 {
            c.realtime = r.f() as f64 * 10.0;
            c.utf8 = r.n(2) as c_int;
            c.conwidth = r.pick(&[640.0, 100.0, 50.0]);
            set(&c);
            let mut v = r.text(8, false);
            if r.one(100) {
                let n = 16360 + r.n(23) as usize;
                while v.len() < n {
                    v.extend(b"ab^1^x123^^");
                }
                v.truncate(n);
            }
            let n = v.len();
            let typed = cstr(v);
            let (x, y, size) = (r.pick(&[0.0, 3.7, 90.25]), r.f() * 400.0, r.pick(&[8.0, 12.0]));
            for pos in if n < 60 { 0..=n } else { n - 12..=n } {
                let (chat, insert, mode) = (r.n(2) as c_int, r.n(2) as c_int, r.pick(&[0, 1, -1]));
                both("input", |s| {
                    (s.input)(chat, typed.as_ptr(), pos as c_int, insert, mode);
                    (s.drawinput)(chat, x, y, size)
                });
            }
        }
    }
}

#[test]
fn centered() {
    let _g = lock();
    let mut r = Rng(5);
    let mut fonts = Fonts::new();
    let c = config(&mut fonts);
    unsafe {
        set(&c);
        both("buffer", |s| (s.buffer)(3000, 50));
        for _ in 0..4000 {
            let mut v = r.text(20, true);
            if r.one(200) {
                v.resize(r.pick(&[16381, 16382, 16383, 16390]), b'z');
            }
            let m = cstr(v);
            let (width, linewidth) = (r.n(90) as c_int - 5, 2 + r.n(100) as c_int);
            both("center", |s| {
                (s.linewidth)(linewidth);
                (s.center)(width, m.as_ptr());
                (s.centerprint)(m.as_ptr());
                (s.state)()
            });
        }
    }
}

#[test]
fn completion() {
    let _g = lock();
    let mut r = Rng(6);
    let mut fonts = Fonts::new();
    let mut c = config(&mut fonts);
    let (mut names, mut single) = (0, 0);
    let words: [&[u8]; 13] = [b"ab", b"abc", b"Abc", b"a b", b"^1ab^7c", b"a-b", b"[x]ab", b"foo", b"foo bar", b"f", b"^x123foo", b"b", b"-"];
    let commands: Vec<CString> = ["abc", "abcd", "abx", "foo", "foobar", "foo_bar", "b", "ba", "f"].iter().map(|s| CString::new(*s).unwrap()).collect();
    unsafe {
        both("buffer", |s| (s.buffer)(3000, 50));
        for _ in 0..60_000 {
            c.nickflags = r.n(32) as c_int;
            c.utf8 = r.n(2) as c_int;
            c.terminal = 0;
            c.logfile = 1;
            set(&c);
            let players: Vec<CString> = (0..r.n(5))
                .map(|_| {
                    let mut v = vec![];
                    for _ in 0..r.n(4) {
                        v.extend(r.pick(&words));
                        if r.one(3) {
                            v.push(b' ');
                        }
                        if r.one(5) {
                            v.extend(r.text(2, false));
                        }
                    }
                    if r.one(50) {
                        v.resize(140, b'q');
                    }
                    v.truncate(127);
                    cstr(v)
                })
                .collect();
            let p: Vec<*const c_char> = players.iter().map(|s| s.as_ptr()).collect();
            let chat = !r.one(3);
            for k in 0..3 {
                let mut n = 0;
                for s in &commands {
                    if !chat && r.one(6) {
                        both("list", |side| (side.list)(k, n, s.as_ptr()));
                        n += 1;
                    }
                }
                both("list", |side| (side.list)(k, n, std::ptr::null()));
            }
            // the line: words, then the start of a name or command
            let mut v = if chat { vec![] } else { vec![b']'] };
            if r.one(300) {
                v.resize(16384 - 8 - r.n(200) as usize, b'w');
                v.push(b' ');
            }
            for _ in 0..r.n(3) {
                v.extend(r.pick(&[&b"say "[..], b"^3hi ", b"^xabc;", b"\"", b"'", b"foo ", b"a "]));
            }
            if chat && v.is_empty() {
                // the C looks for a quote in front of the line
                v.push(b';');
            }
            let from: Vec<u8> = if r.one(3) || players.is_empty() { r.pick(&words).to_vec() } else { players[r.n(players.len() as u32) as usize].as_bytes().iter().copied().filter(|c| *c != b'^').collect() };
            v.extend(&from[..from.len().min(1 + r.n(6) as usize)]);
            v.truncate(16380);
            if r.one(5) {
                v.iter_mut().for_each(|c| *c = c.to_ascii_uppercase());
            }
            let pos = v.len();
            if r.one(4) && pos < 16000 {
                v.extend(r.text(3, false));
            }
            let line = cstr(v);
            let l = both("complete", |s| {
                (s.players)(p.len() as c_int, p.as_ptr());
                (s.input)(chat as c_int, line.as_ptr(), pos as c_int, 0, 0);
                (s.complete)(chat as c_int);
            });
            names += l.windows(14).any(|w| w == b" possible nick") as u32;
            single += l.windows(14).any(|w| w == b"1 possible nic") as u32;
        }
    }
    assert!(names > 10_000 && single > 5_000, "{names} {single}");
}

#[test]
fn map_list() {
    let _g = lock();
    let mut r = Rng(7);
    let mut fonts = Fonts::new();
    let mut c = config(&mut fonts);
    unsafe {
        both("buffer", |s| (s.buffer)(100000, 500));
        for _ in 0..4000 {
            c.developer_extra = r.one(4) as c_int;
            c.developer = 1;
            set(&c);
            let n = r.n(7) as c_int;
            both("maps", |s| (s.maps)(n));
            for i in 0..n {
                let name = cstr(format!("maps/{}{}.bsp", r.pick(&["ab", "abc", "abcdefg", "ab_2"]), r.pick(&["", "x", "longer_name_of_a_map", "1"])).into_bytes());
                let entities = |r: &mut Rng| {
                    let mut v = vec![];
                    for _ in 0..r.n(12) {
                        v.extend(r.pick(&[&b"{"[..], b"}", b"\"message\" \"A Title\"", b"\"message\"", b"\" message x\" \"^1Two  words\"", b"\"classname\" \"worldspawn\"\n", b"\"\" \"\"", b"// comment\n", b"messages b", b"{ \"a\" \"b\" "]));
                        v.push(b'\n');
                        if r.one(30) {
                            v.push(b'"');
                            v.resize(v.len() + 80, b'k');
                            v.extend(b"\" v ");
                        }
                    }
                    cstr(v)
                };
                let mut data = r.pick(&[&b"IBSP"[..], b"\x1d\0\0\0", b"\x1e\0\0\0", b"BSP2", b"2PSB", b"VBSP", b"abcd", b"\x9d\xff\xff\xff"]).to_vec();
                let text = entities(&mut r);
                let (ofs, len) = (200 + r.n(1200), text.as_bytes().len() as u32);
                if matches!(&data[..], b"IBSP" | b"VBSP") {
                    data.extend(r.pick(&[46i32, 47, 48, 38, 20, -5]).to_le_bytes());
                }
                data.extend(ofs.to_le_bytes());
                data.extend(len.to_le_bytes());
                data.resize(ofs as usize, 7);
                data.extend(text.as_bytes());
                data.truncate(2048);
                let size = if r.one(12) { -1 } else if r.one(12) { r.n(12) as c_int } else { data.len() as c_int };
                let ent = if r.one(3) { entities(&mut r) } else { cstr(vec![]) };
                both("map", |s| (s.map)(i, name.as_ptr(), data.as_ptr() as *const c_void, size, ent.as_ptr()));
            }
            let typed = r.pick(&[c"", c"a", c"ab", c"abc"]);
            both("maplist", |s| (s.getmaplist)(typed.as_ptr()));
        }
        both("maps", |s| (s.maps)(0));
    }
}

/// cargo test --release -p xrs --features difftest --test console_diff -- --ignored --nocapture bench
#[test]
#[ignore]
fn bench() {
    let _g = lock();
    let mut r = Rng(8);
    let mut fonts = Fonts::new();
    fonts.change(&mut r);
    let chat: Vec<CString> = (0..40)
        .map(|i| CString::new(format!("\x01^{}Player{i}^7: ^x{:03x}well played, that was a really good run on this map ^3:) {}\n", i % 10, i * 97, "again and again ".repeat(i % 4))).unwrap())
        .collect();
    unsafe {
        let time = |what: &str, per: f64, f: &dyn Fn(&Side)| {
            let mut best = [f64::MAX; 2];
            for _ in 0..25 {
                for (k, s) in [&C, &R].into_iter().enumerate() {
                    let t = Instant::now();
                    f(s);
                    best[k] = best[k].min(t.elapsed().as_secs_f64() * 1e9 / per);
                }
            }
            println!("{what:44} C {:9.1} ns  Rust {:9.1} ns  {:.2}x", best[0], best[1], best[0] / best[1]);
        };
        for ft2 in [false, true] {
            for f in &mut fonts.fonts {
                f.ft2 = if ft2 { 0x1000 as *mut ft2_font_s } else { std::ptr::null_mut() };
            }
            let mut c = config(&mut fonts);
            c.generation = 1000 + ft2 as c_int;
            c.chat = 8;
            c.chatrect = 1;
            for s in [&C, &R] {
                (s.quiet)(1);
                (s.buffer)(1048576, 16384);
            }
            set(&c);
            println!("{} fonts", if ft2 { "FreeType" } else { "image" });
            for i in 0..2000 {
                let mask = 8;
                (C.print)(mask, chat[i % 40].as_ptr());
                (R.print)(mask, chat[i % 40].as_ptr());
            }
            time("notify + chat, 8 lines, per frame", 2000.0, &|s| (0..2000).for_each(|_| (s.drawnotify)(0)));
            time("console full screen, per frame", 100.0, &|s| (0..100).for_each(|_| (s.drawconsole)(480, 0)));
            c.time += 100.0;
            set(&c);
            time("notify, nothing to show, per frame", 20000.0, &|s| (0..20000).for_each(|_| (s.drawnotify)(0)));
        }
        let mut c = config(&mut fonts);
        for (what, mode, log) in [("print a line, ANSI", 1, 0), ("print a line, RGB", 2, 0), ("print a line, all RGB", 3, 0), ("print a line, stripped, log file stripped", 0, 1), ("print a line, no terminal", 1, 0)] {
            c.colortranslation = mode;
            c.logfile = log;
            c.stripcolors = log;
            c.terminal = !what.contains("no term") as c_int;
            c.chatsound = 0;
            set(&c);
            time(what, 4000.0, &|s| (0..4000).for_each(|i| (s.print)(8, chat[i % 40].as_ptr())));
        }
        let line = c"say ^3hello this is a message of some length ^1with colors";
        for s in [&C, &R] {
            (s.input)(1, line.as_ptr(), 30, 0, 0);
        }
        time("input line, per frame", 5000.0, &|s| (0..5000).for_each(|_| (s.drawinput)(1, 0.0, 0.0, 8.0)));
        for s in [&C, &R] {
            (s.quiet)(0);
        }
    }
}
