// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Keys: all of keys.c with the Rust port behind it against the original C. Both get the same key events, commands,
//! bindings, modes and window sizes. After each step everything that left keys.c (commands to run, text for the console,
//! events for CSQC, the menu and videos, in order) and all state (both lines with what is behind their end, cursors,
//! history position, bind maps, which keys are down) must be the same; now and then also all bindings and both files.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, CStr, CString};
use std::time::Instant;
use xrs::keys::{names::*, LINE, MAX_KEYS};

/// as in keys_harness.c
#[repr(C)]
#[derive(Clone)]
struct Config {
    time: f64,
    textsize: c_int,
    conheight: c_int,
    closeontoggle: c_int,
    insane: c_int,
    video: c_int,
    omnicide: c_int,
    noconsole: c_int,
    connected: c_int,
    chaos: c_int,
    seed: c_int,
}
const CONFIG: Config = Config { time: 1.0, textsize: 8, conheight: 480, closeontoggle: 1, insane: 0, video: 0, omnicide: 0, noconsole: 0, connected: 1, chaos: 0, seed: 1 };

#[repr(C)]
struct State {
    text: [*const u8; 4],
    n: [c_int; 16],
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
    config keysref_keys_test_config keysxrs_keys_test_config(c: *const Config);
    quiet keysref_keys_test_quiet keysxrs_keys_test_quiet(q: c_int);
    mode keysref_keys_test_mode keysxrs_keys_test_mode(dest: c_int, active: c_int, mode: c_int);
    rebind keysref_keys_test_rebind keysxrs_keys_test_rebind(s: *const c_char);
    clipboard keysref_keys_test_clipboard keysxrs_keys_test_clipboard(s: *const c_char);
    line keysref_keys_test_line keysxrs_keys_test_line(chat: c_int, s: *const c_char, pos: c_int);
    infile keysref_keys_test_infile keysxrs_keys_test_infile(s: *const c_char, n: usize);
    init keysref_keys_test_init keysxrs_keys_test_init();
    shutdown keysref_keys_test_shutdown keysxrs_keys_test_shutdown();
    event keysref_keys_test_event keysxrs_keys_test_event(key: c_int, ascii: c_int, down: c_int);
    block keysref_keys_test_block keysxrs_keys_test_block(on: c_int);
    release keysref_keys_test_release keysxrs_keys_test_release();
    command keysref_keys_test_command keysxrs_keys_test_command(argc: c_int, argv: *const *const c_char);
    bind keysref_keys_test_bind keysxrs_keys_test_bind(key: c_int, map: c_int, s: *const c_char) -> c_int;
    getbind keysref_keys_test_getbind keysxrs_keys_test_getbind(key: c_int, map: c_int) -> *const c_char;
    find keysref_keys_test_find keysxrs_keys_test_find(s: *const c_char, keys: *mut c_int, n: c_int, map: c_int);
    setmaps keysref_keys_test_setmaps keysxrs_keys_test_setmaps(fg: c_int, bg: c_int) -> c_int;
    tostring keysref_keys_test_tostring keysxrs_keys_test_tostring(key: c_int, buf: *mut c_char, n: usize) -> *const c_char;
    fromstring keysref_keys_test_fromstring keysxrs_keys_test_fromstring(s: *const c_char) -> c_int;
    write keysref_keys_test_write keysxrs_keys_test_write();
    file keysref_keys_test_file keysxrs_keys_test_file(n: *mut usize) -> *const u8;
    log keysref_keys_test_log keysxrs_keys_test_log(n: *mut usize) -> *const u8;
    state keysref_keys_test_state keysxrs_keys_test_state(s: *mut State);
}
extern "C" {
    fn xrs_test_set_utf8(on: i32);
    fn keysref_keys_test_down() -> *const u8;
}

/// both sides keep state in statics: one test at a time, and always the same calls on both
static LOCK: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
type Guard = std::sync::MutexGuard<'static, bool>;

struct Rng(u64);
impl Rng {
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % n as u64) as usize
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.n(n) == 0
    }
    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.n(of.len())]
    }
}

unsafe fn log(s: &Side) -> &'static [u8] {
    let mut n = 0;
    let p = (s.log)(&mut n);
    std::slice::from_raw_parts(p, n)
}
unsafe fn file(s: &Side) -> &'static [u8] {
    let mut n = 0;
    let p = (s.file)(&mut n);
    std::slice::from_raw_parts(p, n)
}

/// a failure with the text around the first difference
#[track_caller]
fn same(what: &str, c: &[u8], r: &[u8]) {
    if c != r {
        let i = c.iter().zip(r).position(|(a, b)| a != b).unwrap_or(c.len().min(r.len()));
        let part = |s: &[u8]| s[i.saturating_sub(120).min(s.len())..(i + 120).min(s.len())].escape_ascii().to_string();
        panic!("{what}: differs at {i} (lengths {} {})\nC    {}\nRust {}", c.len(), r.len(), part(c), part(r));
    }
}

const STATE: [&str; 16] = ["key_linepos", "chat_bufferpos", "key_insert", "key_dest", "key_consoleactive", "chat_mode", "history_line", "history_matchfound", "lines_first", "lines_count", "con_backscroll", "con_textsize", "foreground map", "background map", "allocations", "cl_videoplaying"];

/// runs `f` on both sides and compares what left keys.c and the state
#[track_caller]
unsafe fn both<T: PartialEq + std::fmt::Debug>(what: &str, f: impl Fn(&Side) -> T) -> (&'static [u8], T) {
    let (a, b) = (f(&C), f(&R));
    let out = log(&C);
    same(what, out, log(&R));
    assert_eq!(a, b, "{what}");
    let mut s: [State; 2] = std::mem::zeroed();
    (C.state)(&mut s[0]);
    (R.state)(&mut s[1]);
    for i in 0..16 {
        assert_eq!(s[0].n[i], s[1].n[i], "{what}: {}", STATE[i]);
    }
    for i in 0..4 {
        let text = |s: &State| std::slice::from_raw_parts(s.text[i], LINE);
        same(["key_line", "chat_buffer", "history_savedline", "history_searchstring"][i], text(&s[0]), text(&s[1]));
        assert_eq!(text(&s[0])[LINE - 1], 0, "{what}: line without an end");
    }
    (out, a)
}
/// which keys are down, and all bindings as they are saved
#[track_caller]
unsafe fn all(what: &str) -> &'static [u8] {
    let down = std::ptr::addr_of!(xrs::keys::event::DOWN) as *const u8;
    same("keydown", std::slice::from_raw_parts(keysref_keys_test_down(), MAX_KEYS), std::slice::from_raw_parts(down, MAX_KEYS));
    both(what, |s| (s.write)());
    same("bindings", file(&C), file(&R));
    file(&C)
}
#[track_caller]
unsafe fn command(args: &[&[u8]]) -> &'static [u8] {
    let args: Vec<CString> = args.iter().map(|a| CString::new(*a).unwrap()).collect();
    let ptrs: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
    both(&format!("command {args:.200?}"), |s| (s.command)(ptrs.len() as c_int, ptrs.as_ptr())).0
}
#[track_caller]
unsafe fn key(key: c_int, ascii: c_int, down: bool) -> &'static [u8] {
    both(&format!("key {key} {ascii} {down}"), |s| (s.event)(key, ascii, down as c_int)).0
}
/// a key pressed and released
#[track_caller]
unsafe fn tap(k: c_int, ascii: c_int) {
    key(k, ascii, true);
    key(k, ascii, false);
}
#[track_caller]
unsafe fn set_line(chat: bool, text: &[u8], pos: usize) {
    let text = CString::new(text).unwrap();
    both("line", |s| (s.line)(chat as c_int, text.as_ptr(), pos as c_int));
}
unsafe fn state() -> State {
    let mut s: State = std::mem::zeroed();
    (R.state)(&mut s);
    s
}
/// the console's or the chat's line and its cursor
unsafe fn line(chat: bool) -> (Vec<u8>, usize) {
    let s = state();
    (CStr::from_ptr(s.text[chat as usize] as *const c_char).to_bytes().to_vec(), s.n[chat as usize] as usize)
}

/// a fresh start with this history file: nothing bound, no key down
unsafe fn start(history: Option<&[u8]>) -> Guard {
    let mut running = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    log(&C);
    log(&R);
    xrs_test_set_utf8(1);
    for s in [&C, &R] {
        (s.quiet)(0);
        (s.config)(&CONFIG);
        (s.rebind)(std::ptr::null());
        (s.clipboard)(std::ptr::null());
        (s.infile)(std::ptr::null(), 0);
        if *running {
            (s.block)(0);
            (s.mode)(4, 1, 0);
            (s.release)();
            (s.shutdown)();
        }
        (s.setmaps)(0, 0);
        (s.mode)(0, 0, 0);
        if let Some(h) = history {
            (s.infile)(h.as_ptr() as *const c_char, h.len());
        }
        (s.line)(0, c"]".as_ptr(), 1);
        (s.line)(1, c"".as_ptr(), 0);
    }
    *running = true;
    log(&C);
    log(&R);
    both("init", |s| (s.init)());
    command(&[b"unbindall"]);
    running
}

const PIECES: [&[u8]; 34] = [
    b"a", b"b", b"say hi", b" ", b"  ", b"\"", b";", b"'", b"^", b"^^", b"^1", b"^x", b"^xf80", b"^xfg0", b"0", b"^^^2", b"sensitivity", b"con_textsize", b"long", b"empty", "é".as_bytes(), "€".as_bytes(),
    "\u{1f600}".as_bytes(), b"\x80", b"\xe2\x82", b"\xc3", b"\xff", b"quit", b"rcon_password x", b"*", b"?", b"map ", b"+", b"x1",
];
fn text(r: &mut Rng, pieces: usize) -> Vec<u8> {
    let n = r.n(pieces + 1);
    (0..n).flat_map(|_| r.pick(&PIECES).to_vec()).collect()
}

/// keys that edit, and what they do with Ctrl or Shift
const EDITING: [c_int; 38] = [
    TAB, ENTER, KP_ENTER, BACKSPACE, BACKSPACE, UPARROW, UPARROW, DOWNARROW, LEFTARROW, LEFTARROW, LEFTARROW, RIGHTARROW, RIGHTARROW, INS, DEL, DEL, PGDN, PGUP, HOME, END, MWHEELUP, MWHEELDOWN, 'v' as c_int, 'u' as c_int,
    'h' as c_int, 'l' as c_int, 'q' as c_int, 'p' as c_int, 'n' as c_int, 'f' as c_int, 'r' as c_int, 'r' as c_int, ',' as c_int, '.' as c_int, '=' as c_int, '-' as c_int, '0' as c_int, '+' as c_int,
];
const CHARS: [c_int; 32] = [
    'a' as c_int, 'b' as c_int, 'c' as c_int, 'f' as c_int, 'x' as c_int, '0' as c_int, '1' as c_int, '9' as c_int, '^' as c_int, '^' as c_int, ' ' as c_int, '"' as c_int, ';' as c_int, '\'' as c_int, '*' as c_int, '?' as c_int, 'q' as c_int, 0xe9, 0x20ac,
    0x1f600, 0x100, 0x7f, 31, 1, 13, 10, -5, 0xe012, 0xfffd, 0x10ffff, 0x110000, 0x80,
];

fn any_key(r: &mut Rng) -> c_int {
    match r.n(12) {
        0..=2 => 97 + r.n(26) as c_int,
        3..=7 => r.pick(&EDITING),
        8 => F1 + r.n(12) as c_int,
        9 => KP_0 + r.n(17) as c_int,
        10 => r.pick(&[ESCAPE, ESCAPE, b'`' as c_int, 1, 512, 700, 0xabff]),
        _ => r.pick(&[-1, 0, MAX_KEYS as c_int, 0x20ac, 768, 900, i32::MIN, i32::MAX, 96, 96]),
    }
}

unsafe fn random_binding(r: &mut Rng) {
    let commands: [&[u8]; 12] = [b"+attack", b"+forward", b"toggleconsole", b"toggleconsole", b"toggleconsolex 1", b"toggle", b"say \"a\\b\"; wait", b"", b"+", b"messagemode", "say é€".as_bytes(), b"+button3 x"];
    let long = CString::new([&b"+"[..], &[b'l'; 1100]].concat()).unwrap();
    let cut = CString::new([&b"+"[..], &vec![b'm'; 1010 + r.n(12)]].concat()).unwrap();
    let short = CString::new(r.pick(&commands)).unwrap();
    let text = match r.n(20) {
        0 => &long,
        1 => &cut,
        _ => &short,
    };
    let (k, map) = (any_key(r), r.pick(&[0, 0, 0, 1, 2, 7, 8, -1]));
    // (far in front of the first map the C writes anywhere)
    let k = if k == i32::MIN { -300 } else { k };
    both(&format!("bind {k} {map}"), |s| (s.bind)(k, map, text.as_ptr()));
}

unsafe fn random_command(r: &mut Rng) {
    let names: [&[u8]; 22] = [b"a", b"A", b"F1", b"f12", b"mwheelup", b"KP_INS", b"KP_0", b"SEMICOLON", b"`", b";", b"", b"nokey", "é".as_bytes(), "€".as_bytes(), "\u{1f600}".as_bytes(), "éa".as_bytes(), b"\xe9", b"\xff", b"MIDINOTE127", b"MIDINOTE128", b"AUX32", b"JOY1"];
    let numbers: [&[u8]; 14] = [b"0", b"1", b"7", b"8", b"-1", b"0x2", b"07", b"", b"1x", b"x", b" 2", b"4294967297", b"99999999999999999999", b"3 "];
    let commands: [&[u8]; 6] = [b"+attack", b"say \"hi\"", b"", b"toggleconsole", b"\\", b"a b;c"];
    let (name, number, number2, text) = (r.pick(&names), r.pick(&numbers), r.pick(&numbers), r.pick(&commands));
    let which: [&[u8]; 12] = [b"bind", b"bind", b"unbind", b"in_bind", b"in_bind", b"in_unbind", b"in_bindmap", b"in_bindlist", b"bindlist", b"history", b"in_releaseall", b"history"];
    let c = r.pick(&which);
    let mut args = match c {
        b"bind" | b"unbind" => vec![c, name, text, text],
        b"in_bind" | b"in_unbind" => vec![c, number, name, text, text],
        b"in_bindmap" => vec![c, number, number2, text],
        _ => vec![c, if r.one_in(9) { b"-c" } else { number }],
    };
    // mostly the right number of arguments
    let right = match c {
        b"in_bind" | b"in_bindmap" | b"in_unbind" => 3 + (c == b"in_bind" && !r.one_in(3)) as usize,
        b"bind" => 2 + !r.one_in(3) as usize,
        _ => 2,
    };
    args.truncate(if r.one_in(6) { 1 + r.n(5) } else { right });
    command(&args);
}

fn random_config(r: &mut Rng) -> Config {
    Config {
        time: r.pick(&[0.0, 1.0, 5.5, 100.0]),
        textsize: r.pick(&[8, 8, 1, 2, 12, 127, 128, 200, 0, -3]),
        conheight: r.pick(&[480, 600, 0, 1, 7, 4096, -100]),
        closeontoggle: r.pick(&[0, 1, 1, 2, 3]),
        insane: r.one_in(5) as c_int,
        video: r.one_in(8) as c_int,
        omnicide: r.one_in(8) as c_int,
        noconsole: r.one_in(10) as c_int,
        connected: r.n(2) as c_int,
        chaos: r.pick(&[0, 2, 6, 20]),
        seed: r.n(1 << 30) as c_int,
    }
}

/// everything at random
unsafe fn session(seed: u64, steps: usize) {
    let mut r = Rng(seed * 0x9e3779b97f4a7c15 | 1);
    let file: Vec<u8> = (0..r.n(40)).flat_map(|_| [text(&mut r, 6), r.pick(&[&b"\n"[..], b"\r\n", b"\n\n", b"\0"]).to_vec()].concat()).collect();
    let _guard = start(if r.one_in(5) { None } else { Some(&file) });
    let mut clipboard;
    xrs_test_set_utf8(!r.one_in(3) as i32);
    let mut long = 0;
    for step in 0..steps {
        match r.n(100) {
            0..=29 => {
                let k = any_key(&mut r);
                let ascii = if (32..127).contains(&k) && !r.one_in(8) { k } else { r.pick(&[0, 0, 0, 'a' as c_int, 0x20ac]) };
                key(k, ascii, !r.one_in(8));
                if !r.one_in(4) {
                    key(k, ascii, false);
                }
            }
            // text as SDL sends it
            30..=59 => tap(1, r.pick(&CHARS)),
            60..=66 => {
                key(r.pick(&[CTRL, CTRL, SHIFT, SHIFT, ALT]), 0, true);
            }
            67..=78 => {
                key(r.pick(&[CTRL, SHIFT, ALT]), 0, false);
            }
            79..=81 => {
                let c = random_config(&mut r);
                both("config", |s| (s.config)(&c));
            }
            82..=84 => {
                let (dest, active, mode) = (r.pick(&[0, 1, 1, 2, 3]), r.pick(&[0, 0, 1, 1, 1, 4, 5]), r.pick(&[0, 1, -1]));
                both("mode", |s| (s.mode)(dest, active, mode));
            }
            85 | 86 => {
                let mut t = text(&mut r, 8);
                for c in t.iter_mut() {
                    if r.one_in(6) {
                        *c = r.pick(b"\r\n\n\x08\t");
                    }
                }
                if r.one_in(10) {
                    t.resize(r.pick(&[9000, 16382, 16383, 16384, 20000]), b'p');
                }
                clipboard = CString::new(t).unwrap();
                let null = r.one_in(5);
                both("clipboard", |s| (s.clipboard)(if null { std::ptr::null() } else { clipboard.as_ptr() }));
                // pasted while it exists
                both("mode", |s| (s.mode)(1, r_bit(seed, step), 0));
                key(CTRL, 0, true);
                key('v' as c_int, 0, true);
                key('v' as c_int, 0, false);
                key(CTRL, 0, false);
                both("clipboard", |s| (s.clipboard)(std::ptr::null()));
            }
            87..=90 => random_command(&mut r),
            91 | 92 => random_binding(&mut r),
            93 => {
                let (fg, bg) = (r.n(11) as c_int - 2, r.n(11) as c_int - 2);
                both("maps", |s| (s.setmaps)(fg, bg));
            }
            94 | 95 => {
                let on = r.n(2) as c_int;
                both("block", |s| (s.block)(on));
            }
            96 => {
                both("release", |s| (s.release)());
            }
            97 => xrs_test_set_utf8(!r.one_in(3) as i32),
            _ => {
                let chat = r.one_in(3);
                let mut t = if chat { vec![] } else { vec![b']'] };
                t.extend(text(&mut r, 12));
                if r.one_in(12) && long < 12 {
                    // nearly full
                    long += 1;
                    let fill = LINE - 1 - r.n(12);
                    let mut full: Vec<u8> = t.clone();
                    while full.len() < fill {
                        full.extend(r.pick(&PIECES));
                    }
                    full.truncate(fill);
                    t = full;
                }
                let from = !chat as usize;
                let pos = if r.one_in(2) { t.len() } else { from + r.n(t.len() - from + 1) };
                set_line(chat, &t, pos);
            }
        }
        if step % 500 == 499 {
            all("bindings");
        }
    }
    both("block", |s| (s.block)(0));
    all("the end");
}
fn r_bit(seed: u64, step: usize) -> c_int {
    ((seed as usize + step) & 1) as c_int
}

#[test]
fn random_sessions() {
    let seeds = std::env::var("SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(150);
    let first = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    for seed in first..=seeds {
        println!("seed {seed}");
        unsafe { session(seed, 4000) };
    }
}

/// every key number to its name and every name back, in both text modes
#[test]
fn key_names() {
    unsafe {
        let _guard = start(None);
        for utf8 in [1, 0] {
            xrs_test_set_utf8(utf8);
            for k in (-3..MAX_KEYS as c_int + 5).chain([0xd800, 0xe000, 0xe041, 0xffff, 0x10000, 0x10ffff, 0x110000, i32::MAX, i32::MIN]) {
                for size in [4, 2, 16] {
                    let name = |s: &Side| {
                        let mut buf = [b'#' as c_char; 16];
                        let p = (s.tostring)(k, buf.as_mut_ptr(), size);
                        let own = p == buf.as_ptr();
                        (if own { None } else { Some(CStr::from_ptr(p).to_owned()) }, buf)
                    };
                    let (name, buf) = both("name", name).1;
                    if size == 4 {
                        let name = name.unwrap_or_else(|| CStr::from_ptr(buf.as_ptr()).to_owned());
                        let lower = CString::new(name.to_bytes().to_ascii_lowercase()).unwrap();
                        for n in [&name, &lower] {
                            both(&format!("{n:?}"), |s| (s.fromstring)(n.as_ptr()));
                        }
                    }
                }
            }
            let mut r = Rng(77);
            for _ in 0..20000 {
                let s = CString::new(if r.one_in(2) { text(&mut r, 2) } else { vec![1 + r.n(255) as u8; 1 + r.n(3)] }).unwrap();
                both(&format!("{s:?}"), |x| (x.fromstring)(s.as_ptr()));
            }
        }
        both("null", |s| (s.fromstring)(std::ptr::null()));
    }
}

/// bindings of any key in all maps: getting, finding, listing, saving
#[test]
fn bindings() {
    unsafe {
        let _guard = start(None);
        let mut r = Rng(5);
        let commands = [c"+attack", c"say \"\\\"", c"+jump", c"$x"];
        for utf8 in [1, 0] {
            xrs_test_set_utf8(utf8);
            for _ in 0..3000 {
                let (k, map, c) = (if r.one_in(2) { r.n(1100) } else { r.n(MAX_KEYS) } as c_int, r.n(8) as c_int, r.pick(&commands));
                both("set", |s| (s.bind)(k, map, c.as_ptr()));
            }
            let saved = all("saved");
            assert!(saved.len() > 40000, "{}", saved.len());
            command(&[b"in_bindlist"]);
            command(&[b"bindlist"]);
            for _ in 0..300 {
                let (fg, bg) = (r.n(8) as c_int, r.n(8) as c_int);
                both("maps", |s| (s.setmaps)(fg, bg));
                let (n, map, c) = (1 + r.n(8), r.n(12) as c_int - 3, r.pick(&commands));
                both("find", |s| {
                    let mut keys = [7; 10];
                    (s.find)(c.as_ptr(), keys.as_mut_ptr(), n as c_int, map);
                    keys
                });
                for _ in 0..50 {
                    let k = r.n(1200) as c_int - 50;
                    both("get", |s| {
                        let p = (s.getbind)(k, map);
                        (!p.is_null()).then(|| CStr::from_ptr(p).to_owned())
                    });
                }
            }
        }
        // a key number below 0 is one of the map before
        for (k, map) in [(-23, 0), (-23, 1), (-1, 1), (MAX_KEYS as c_int, 0), (-5, 8), (-5, -1)] {
            both("odd", |s| (s.bind)(k, map, c"odd".as_ptr()));
        }
        all("odd");
        command(&[b"unbindall"]);
        assert_eq!(all("unbound"), b"unbindall\n");
    }
}

/// history files: line ends, long lines, more than fits; what gets saved
#[test]
fn history_files() {
    unsafe {
        let mut r = Rng(9);
        let mut files: Vec<Vec<u8>> = vec![b"".to_vec(), b"\n".to_vec(), b"one".to_vec(), b"one\r\ntwo\n\nthree".to_vec(), b"a\0b\n".to_vec(), vec![b'x'; 4096], [vec![b'y'; 4095], b"\nz".to_vec()].concat()];
        // more lines and more text than the history holds
        files.push((0..5000).flat_map(|i| format!("line {i}\n").into_bytes()).collect());
        files.push((0..400).flat_map(|i| [vec![b'a' + (i % 26) as u8; r.n(3000)], b"\n".to_vec()].concat()).collect());
        for f in &files {
            let _guard = start(Some(f));
            command(&[b"history"]);
            command(&[b"history", b"3"]);
            both("console", |s| (s.mode)(0, 1, 0));
            for k in [UPARROW, UPARROW, UPARROW, DOWNARROW, UPARROW, DOWNARROW, DOWNARROW, DOWNARROW] {
                tap(k, 0);
            }
            both("save", |s| {
                (s.shutdown)();
                (s.init)();
            });
            same("history file", file(&C), file(&R));
            println!("{} -> {}", f.len(), file(&C).len());
        }
        // lines that don't fit into the edited line (saving these makes the C read past its arguments)
        let long: Vec<u8> = [vec![b'l'; 16382], b"\n".to_vec(), vec![b'm'; 16383], b"\n".to_vec(), vec![b'n'; 20000]].concat();
        let _guard = start(Some(&long));
        both("console", |s| (s.mode)(0, 1, 0));
        for k in [UPARROW, UPARROW, UPARROW, DOWNARROW, DOWNARROW, DOWNARROW] {
            tap(k, 0);
        }
        command(&[b"history", b"-c"]);
    }
}

/// searching: patterns, going on, getting a match, and texts too long for the search
#[test]
fn history_search() {
    unsafe {
        let _guard = start(Some(b"map a\nsay Hello\nmap b\nset x 1\nMAP c\nsay map\n"));
        both("console", |s| (s.mode)(0, 1, 0));
        let long = vec![b's'; 1500];
        for search in [&b"map"[..], b"", b"m*b", b"say ?", b"s*", b"nothing", &long, &long[..1021], &long[..1022]] {
            for shift in [false, true] {
                set_line(false, &[b"]", search].concat(), 1);
                key(CTRL, 0, true);
                tap('f' as c_int, 0);
                tap('r' as c_int, 0);
                tap('r' as c_int, 0);
                if shift {
                    key(SHIFT, 0, true);
                }
                for _ in 0..4 {
                    tap('r' as c_int, 0);
                }
                key(SHIFT, 0, false);
                key(CTRL, 0, false);
                tap(if shift { UPARROW } else { DOWNARROW }, 0);
                tap(UPARROW, 0);
            }
        }
    }
}

/// the same search again after the history has got a new line: starts from the end
#[test]
fn search_again() {
    unsafe {
        let _guard = start(Some(b"map a\nmap b\nsay x\n"));
        both("console", |s| (s.mode)(0, 1, 0));
        key(CTRL, 0, true);
        for _ in 0..3 {
            set_line(false, b"]map", 4);
            let out = key('r' as c_int, 0, true);
            assert!(out.starts_with(b"print [^2"), "{}", out.escape_ascii());
            tap('q' as c_int, 0);
            key('r' as c_int, 0, false);
        }
        key(CTRL, 0, false);
    }
}

/// every way to move the cursor and to delete, from every position of lines full of color codes and wide characters
#[test]
fn cursor_moves() {
    unsafe {
        let _guard = start(None);
        let mut r = Rng(3);
        let mut lines: Vec<Vec<u8>> = [&b"a^xf80b^1^2c^^d"[..], b"^xf80", b"^1", b"^xf80^xabcx", b"^", b"^^^xf80^^^1", "é^xf80€^3\u{1f600}^".as_bytes(), b"say \"a;  b' c\"", b" ;' "].map(|l| l.to_vec()).to_vec();
        lines.extend((0..400).map(|_| text(&mut r, 9)));
        for utf8 in [1, 0] {
            xrs_test_set_utf8(utf8);
            for (chat, l) in lines.iter().flat_map(|l| [(false, l), (true, l)]) {
                both("mode", |s| (s.mode)(1, !chat as c_int, 0));
                let l = if chat { l.clone() } else { [b"]", &l[..]].concat() };
                for pos in !chat as usize..=l.len() {
                    for (modifier, k) in [CTRL, SHIFT, ALT].iter().flat_map(|m| [LEFTARROW, RIGHTARROW].map(|k| (Some(*m), k))).chain([LEFTARROW, RIGHTARROW, BACKSPACE, DEL, HOME, END].map(|k| (None, k))) {
                        set_line(chat, &l, pos);
                        modifier.iter().for_each(|m| _ = key(*m, 0, true));
                        tap(k, 0);
                        tap(k, 0);
                        modifier.iter().for_each(|m| _ = key(*m, 0, false));
                    }
                }
            }
        }
    }
}

/// what the engine's users see: a few things checked by hand, so that both can't be wrong in the same way
#[test]
fn by_hand() {
    unsafe {
        let _guard = start(None);
        both("bind", |s| (s.bind)('w' as c_int, 0, c"+forward".as_ptr()));
        both("bind", |s| (s.bind)('t' as c_int, 0, c"messagemode".as_ptr()));
        assert_eq!(key('w' as c_int, 'w' as c_int, true), b"csqc 0 0x1.dcp+6 0x1.dcp+6\ninsert [+forward 119\n]\n");
        assert_eq!(key('w' as c_int, 'w' as c_int, true), b"csqc 0 0x1.dcp+6 0x1.dcp+6\n"); // repeats
        // the console opens in between; the release still ends the movement
        both("console", |s| (s.mode)(0, 1, 0));
        assert_eq!(key('w' as c_int, 'w' as c_int, false), b"csqc 1 0x1.dcp+6 0x1.dcp+6\nadd [-forward 119\n]\n");
        for c in "map ^1é".chars() {
            tap(1, c as c_int);
        }
        assert_eq!(line(false), ("]map ^1é".as_bytes().to_vec(), 9));
        tap(LEFTARROW, 0);
        assert_eq!(line(false).1, 7);
        key(CTRL, 0, true);
        tap(LEFTARROW, 0);
        assert_eq!(line(false).1, 5);
        key(CTRL, 0, false);
        tap(HOME, 0);
        tap(DEL, 0);
        assert_eq!(line(false).0, "]ap ^1é".as_bytes());
        assert_eq!(key(ENTER, 13, true), "insert [ap ^1é]\nprint []ap ^1é\n]\n".as_bytes());
        key(ENTER, 13, false);
        assert_eq!(line(false), (b"]".to_vec(), 1));
        // chat
        both("chat", |s| (s.mode)(1, 0, 0));
        tap(1, 'x' as c_int);
        assert_eq!(key(ENTER, 13, true), b"server [say  x]\n");
        assert_eq!(state().n[3], 0);
        assert_eq!(all("saved"), b"unbindall\nbind t \"messagemode\"\nbind w \"+forward\"\n");
    }
}

/// more events than wait: the first 32 are handled, in order
#[test]
fn blocked_events() {
    unsafe {
        let _guard = start(None);
        for on in [1, 0] {
            both("block", |s| (s.block)(on));
            for i in 0..40 {
                let out = key(97 + i / 2, 97 + i / 2, i % 2 == 0);
                assert_eq!(out.is_empty(), on == 1);
            }
        }
        both("block", |s| (s.block)(1));
        (0..40).for_each(|i| _ = key(100 + i, 0, true));
        let out = both("unblock", |s| (s.block)(0)).0;
        assert_eq!(out.iter().filter(|c| **c == b'\n').count(), 32);
        all("after");
    }
}

/// where the C is unsafe, the port alone
#[test]
fn port_only() {
    unsafe {
        let _guard = start(None);
        // CSQC binds the key it is asked about: the new command runs, or none
        (R.bind)('g' as c_int, 0, c"old command that is freed".as_ptr());
        (R.rebind)(c"new".as_ptr());
        (R.event)('g' as c_int, 0, 1);
        assert_eq!(log(&R), b"csqc 0 0x1.9cp+6 0x0p+0\ninsert [new]\n");
        (R.event)('g' as c_int, 0, 0);
        (R.rebind)(c"".as_ptr());
        (R.event)('g' as c_int, 0, 1);
        (R.event)('g' as c_int, 0, 0);
        assert!(!log(&R).windows(6).any(|w| w == b"insert"));
        (R.rebind)(std::ptr::null());
        // a binding made from a part of the old one
        (R.bind)('g' as c_int, 0, c"say part".as_ptr());
        let old = (R.getbind)('g' as c_int, 0);
        (R.bind)('g' as c_int, 0, old.add(4));
        assert_eq!(CStr::from_ptr((R.getbind)('g' as c_int, 0)), c"part");
        (R.bind)('g' as c_int, 0, c"".as_ptr());
        // no room for keys
        (R.find)(c"x".as_ptr(), std::ptr::null_mut(), 0, 0);
    }
}

/// C and Rust in turns, the shortest times
#[test]
#[ignore]
fn bench() {
    unsafe {
        let _guard = start(None);
        for s in [&C, &R] {
            (s.quiet)(1);
            for i in 0..100 {
                (s.bind)(if i < 60 { 33 + i } else { 460 + i }, i % 3, c"+attack".as_ptr());
            }
            (s.bind)('w' as c_int, 0, c"+forward".as_ptr());
        }
        let run = |what: &str, n: usize, f: &dyn Fn(&Side)| {
            let mut best = [f64::MAX; 2];
            for _ in 0..40 {
                for (i, s) in [&C, &R].iter().enumerate() {
                    let t = Instant::now();
                    for _ in 0..n {
                        f(s);
                    }
                    best[i] = best[i].min(t.elapsed().as_secs_f64() / n as f64 * 1e9);
                }
            }
            println!("{what:32} C {:10.1} ns  Rust {:10.1} ns  ratio {:.2}", best[0], best[1], best[1] / best[0]);
        };
        run("bound key, press and release", 2000, &|s| {
            (s.event)('w' as c_int, 0, 1);
            (s.event)('w' as c_int, 0, 0);
        });
        run("unbound key", 2000, &|s| {
            (s.event)('z' as c_int, 0, 1);
            (s.event)('z' as c_int, 0, 0);
        });
        run("release all", 50, &|s| (s.release)());
        run("find keys for a command", 20, &|s| {
            let mut keys = [0; 5];
            (s.find)(c"+nothing".as_ptr(), keys.as_mut_ptr(), 5, -1);
        });
        run("names of 1024 keys", 20, &|s| {
            let mut buf = [0; 4];
            for k in 0..1024 {
                std::hint::black_box((s.tostring)(k, buf.as_mut_ptr(), 4));
            }
        });
        run("key of a name", 2000, &|s| {
            std::hint::black_box((s.fromstring)(c"MWHEELDOWN".as_ptr()));
        });
        run("write bindings", 3, &|s| (s.write)());
        for s in [&C, &R] {
            (s.mode)(0, 1, 0);
        }
        run("type and delete in the console", 1000, &|s| {
            for _ in 0..2 {
                (s.event)(1, 0x20ac, 1);
                (s.event)(1, 0x20ac, 0);
            }
            for _ in 0..2 {
                (s.event)(BACKSPACE, 0, 1);
                (s.event)(BACKSPACE, 0, 0);
            }
        });
        let long = CString::new([&b"]"[..], &[b'a'; 300]].concat()).unwrap();
        for s in [&C, &R] {
            (s.line)(0, long.as_ptr(), 150);
        }
        run("the same in a long line", 1000, &|s| {
            (s.event)(1, 'x' as c_int, 1);
            (s.event)(1, 'x' as c_int, 0);
            (s.event)(BACKSPACE, 0, 1);
            (s.event)(BACKSPACE, 0, 0);
            (s.event)(LEFTARROW, 0, 1);
            (s.event)(LEFTARROW, 0, 0);
            (s.event)(RIGHTARROW, 0, 1);
            (s.event)(RIGHTARROW, 0, 0);
        });
        for s in [&C, &R] {
            (s.quiet)(0);
        }
    }
}
