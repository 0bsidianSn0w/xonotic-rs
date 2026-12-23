// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Programs: progs/*.rs with the wrappers of prvm_edict.c against the original prvm_edict.c. Both builds run the same
//! calls on programs of their own; compared are results, raised errors, console output and the whole program state
//! (strings by content, since their addresses differ).
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_long, c_uint, c_void, CStr, CString};
use std::hint::black_box;
use std::ptr::null;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
use xrs::progs::types::{Prog, KNOWNBASE};
use xrs::progs::{load::Required, po};

macro_rules! api {
    ($($field:ident $c:ident $r:ident ($($a:ident: $t:ty),*) $(-> $ret:ty)?;)*) => {
        extern "C" { $(fn $c($($a: $t),*) $(-> $ret)?; fn $r($($a: $t),*) $(-> $ret)?;)* }
        /// the drivers of one build (progs_harness.c)
        #[derive(Clone, Copy)]
        struct Side { $($field: unsafe extern "C" fn($($t),*) $(-> $ret)?,)* }
        static SIDES: [Side; 2] = [Side { $($field: $c,)* }, Side { $($field: $r,)* }];
    };
}
type S = *const c_char;
api! {
    prog Cprogs_t_prog Rprogs_t_prog (w: c_int) -> *mut Prog;
    settings Cprogs_t_settings Rprogs_t_settings (e: c_int, i: c_int, d: c_int, n: c_int, f: c_int, noescapes: S, language: S, common: S, own: S);
    gcstrings Cprogs_t_gcstrings Rprogs_t_gcstrings (on: c_int);
    time Cprogs_t_time Rprogs_t_time (t: f64);
    reset Cprogs_t_reset Rprogs_t_reset (w: c_int, leak: bool, max: c_int, limit: c_int, reserved: c_int);
    clearcvars Cprogs_t_clearcvars Rprogs_t_clearcvars ();
    addcvar Cprogs_t_addcvar Rprogs_t_addcvar (n: S, v: S, f: c_uint);
    printcvars Cprogs_t_printcvars Rprogs_t_printcvars ();
    load Cprogs_t_load Rprogs_t_load (w: c_int, d: *const u8, n: usize, nf: c_int, f: *const Required, ng: c_int, g: *const Required) -> bool;
    leaktest Cprogs_t_leaktest Rprogs_t_leaktest (w: c_int);
    getstring Cprogs_t_getstring Rprogs_t_getstring (w: c_int, n: c_int) -> S;
    setenginestring Cprogs_t_setenginestring Rprogs_t_setenginestring (w: c_int, s: S) -> c_int;
    changeenginestring Cprogs_t_changeenginestring Rprogs_t_changeenginestring (w: c_int, n: c_int, s: S) -> S;
    settempstring Cprogs_t_settempstring Rprogs_t_settempstring (w: c_int, s: S, n: usize) -> c_int;
    allocstring Cprogs_t_allocstring Rprogs_t_allocstring (w: c_int, n: usize, p: *mut *mut c_char) -> c_int;
    freestring Cprogs_t_freestring Rprogs_t_freestring (w: c_int, n: c_int) -> c_int;
    gc Cprogs_t_gc Rprogs_t_gc (w: c_int, limit: c_int);
    find Cprogs_t_find Rprogs_t_find (w: c_int, k: c_int, n: S) -> c_int;
    atofs Cprogs_t_atofs Rprogs_t_atofs (w: c_int, g: bool, o: c_uint) -> c_int;
    valuestring Cprogs_t_valuestring Rprogs_t_valuestring (w: c_int, u: bool, t: c_uint, v: *const c_void, l: *mut c_char, n: usize);
    parseepair Cprogs_t_parseepair Rprogs_t_parseepair (w: c_int, e: c_int, d: c_int, s: S, b: bool) -> c_int;
    parseedict Cprogs_t_parseedict Rprogs_t_parseedict (w: c_int, e: c_int, s: S, l: bool) -> c_long;
    parseglobals Cprogs_t_parseglobals Rprogs_t_parseglobals (w: c_int, s: S);
    loadfromfile Cprogs_t_loadfromfile Rprogs_t_loadfromfile (w: c_int, s: S);
    write Cprogs_t_write Rprogs_t_write (w: c_int, e: c_int, t: *mut S) -> usize;
    output Cprogs_t_output Rprogs_t_output (t: *mut S) -> usize;
}
extern "C" {
    fn xrs_test_log_take(out: *mut u8, max: usize) -> usize;
    fn Cprogs_t_po_string(parse: c_int, out: *mut c_char, s: S, size: usize);
}

/// both builds have one set of programs and the log is shared: one test at a time
fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }
    fn n(&mut self, n: usize) -> usize {
        (self.u() >> 3) as usize % n
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.n(n) == 0
    }
    fn pick<T: Copy>(&mut self, a: &[T]) -> T {
        a[self.n(a.len())]
    }
}

/// the console output so far
fn raw_log() -> String {
    let mut b = vec![0u8; 65536];
    let n = unsafe { xrs_test_log_take(b.as_mut_ptr(), b.len()) };
    // when it is full it loses lines, not always the same; `both` allows for this
    b[..n.min(FULL)].iter().map(|&c| c as char).collect()
}
const FULL: usize = 60000;

/// raw_log without what may differ
fn log() -> String {
    normal(raw_log())
}
fn normal(s: String) -> String {
    let mut out = String::new();
    for line in s.split_inclusive('\n') {
        let mut line = line.to_string();
        if let Some(i) = line.find(": src string") {
            let j = line[..i].rfind(':').unwrap();
            line.replace_range(j..i, "");
        }
        // (the number: see progs.rs, the C has none where it would try for ever)
        if let Some(i) = line.find("bad number ") {
            line.truncate(i);
        }
        // The macros of progsvm.h print where in the C they were used, for each access to a field no program lacks
        if let Some(i) = line.find("Invalid fieldoffset at ") {
            line.truncate(i);
        }
        // addresses of cvar strings
        if let Some(i) = line.find("ngine string 0x") {
            let n = line[i + 15..].chars().take_while(|c| c.is_ascii_hexdigit()).count();
            line.replace_range(i + 15..i + 15 + n, "");
        }
        // __func__ of the renamed functions
        out += &line.replace("Cprogs_", "").replace("Rprogs_", "");
    }
    out
}

/// calls both builds and compares results and logs
#[track_caller]
fn both<T: PartialEq + std::fmt::Debug>(what: &str, mut f: impl FnMut(&Side) -> T) -> T {
    log();
    let c = f(&SIDES[0]);
    let cl = raw_log();
    let r = f(&SIDES[1]);
    let rl = raw_log();
    let full = cl.len() == FULL || rl.len() == FULL;
    let (mut cl, mut rl) = (normal(cl), normal(rl));
    if full {
        let n = cl.lines().count().min(rl.lines().count()) - 1;
        for l in [&mut cl, &mut rl] {
            *l = l.lines().take(n).collect::<Vec<_>>().join("\n");
        }
    }
    assert!(c == r, "{what}: C {c:?}\nRust {r:?}");
    if cl != rl {
        let i = cl.lines().zip(rl.lines()).take_while(|(a, b)| a == b).count();
        let from = |s: &str| s.lines().skip(i).take(6).collect::<Vec<_>>().join("\n");
        panic!("{what}: line {i} of {} and {}, C printed\n{}\nRust printed\n{}", cl.lines().count(), rl.lines().count(), from(&cl), from(&rl));
    }
    c
}

unsafe fn bytes<'a, T>(p: *const T, n: usize) -> &'a [u8] {
    if p.is_null() || n == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(p as *const u8, n * size_of::<T>())
    }
}
unsafe fn string(s: S) -> Option<Vec<u8>> {
    (!s.is_null()).then(|| CStr::from_ptr(s).to_bytes().to_vec())
}
fn c(s: &[u8]) -> CString {
    CString::new(s).unwrap()
}

/// compares two programs
#[track_caller]
fn same_state(what: &str, w: c_int) {
    unsafe {
        let (a, b) = (&*(SIDES[0].prog)(w), &*(SIDES[1].prog)(w));
        macro_rules! same { ($($f:ident)*) => { $(assert!(a.$f == b.$f, "{what}: {} C {:?} Rust {:?}", stringify!($f), a.$f, b.$f);)* } }
        same!(starttime inittime profiletime stringssize entityfields entityfieldsarea progs_version progs_crc
            progs_numstatements progs_numglobaldefs progs_numfielddefs progs_numfunctions progs_numstrings progs_numglobals progs_entityfields
            numstatements numglobaldefs numfielddefs numfunctions numstrings numglobals numexplicitcoveragestatements
            numknownstrings firstfreeknownstring filecrc num_edicts max_edicts limit_edicts loaded loadintoworld break_statement);
        macro_rules! same_bytes { ($($f:expr, $a:expr, $b:expr, $n:expr;)*) => { $(assert!(bytes($a, $n as usize) == bytes($b, $n as usize), "{what}: {}", $f);)* } }
        let n = |full: c_int, p: *const c_void| if p.is_null() { 0 } else { full.max(0) };
        // The tables of a file that is refused are filled up to different points; nothing reads them before the reset
        let done = |n: c_int| if a.loaded { n } else { 0 };
        same_bytes! {
            "strings", a.strings, b.strings, n(a.stringssize, a.strings as _);
            "functions", a.functions, b.functions, done(n(a.numfunctions, a.functions as _));
            "globaldefs", a.globaldefs, b.globaldefs, done(n(a.numglobaldefs, a.globaldefs as _));
            "fielddefs", a.fielddefs, b.fielddefs, done(n(a.numfielddefs, a.fielddefs as _));
            "statements", a.statements, b.statements, done(n(a.numstatements, a.statements as _));
            "statement_profile", a.statement_profile, b.statement_profile, n(a.numstatements, a.statement_profile as _);
            "globals", a.globals.ip, b.globals.ip, if a.globals.ip.is_null() { 0 } else { done(a.numglobals + 2) };
            "gc", &a.gc, &b.gc, 1;
            "fieldoffsets", &a.fieldoffsets, &b.fieldoffsets, 1;
            "globaloffsets", &a.globaloffsets, &b.globaloffsets, 1;
            "funcoffsets", &a.funcoffsets, &b.funcoffsets, 1;
            "knownstrings_flags", a.knownstrings_flags, b.knownstrings_flags, a.numknownstrings;
            "edictsfields", a.edictsfields.ip, b.edictsfields.ip, a.entityfieldsarea.max(0);
        }
        assert_eq!((a.tempstringsbuf.cursize, a.tempstringsbuf.maxsize), (b.tempstringsbuf.cursize, b.tempstringsbuf.maxsize), "{what}: tempstringsbuf");
        assert!(bytes(a.tempstringsbuf.data, a.tempstringsbuf.maxsize as usize) == bytes(b.tempstringsbuf.data, a.tempstringsbuf.maxsize as usize), "{what}: tempstrings");
        for i in 0..a.numknownstrings as usize {
            assert_eq!(string(*a.knownstrings.add(i)), string(*b.knownstrings.add(i)), "{what}: string {i}");
            if a.leaktest_active && !(*a.knownstrings.add(i)).is_null() {
                assert_eq!(string(*a.knownstrings_origin.add(i)), string(*b.knownstrings_origin.add(i)), "{what}: origin {i}");
            }
        }
        if !a.edicts.is_null() {
            for i in 0..a.max_edicts as usize {
                let (x, y) = (&*a.edicts.add(i), &*b.edicts.add(i));
                assert_eq!((x.free, x.freetime.to_bits(), (*x.priv_.required).mark), (y.free, y.freetime.to_bits(), (*y.priv_.required).mark), "{what}: edict {i}");
            }
        }
    }
}

// ---- made-up programs ----

const SECONDARY16: i32 = i32::from_le_bytes(*b"1FTE") ^ i32::from_le_bytes(*b"PROG");
const SECONDARY32: i32 = i32::from_le_bytes(*b"1FTE") ^ i32::from_le_bytes(*b"32B ");

/// the opcodes of pr_comp.h, by the operands they have
const ABC: &[(u32, u32)] = &[(1, 30), (37, 42), (62, 65), (116, 123), (126, 127), (130, 135), (138, 139), (141, 151), (153, 174), (179, 181), (183, 203), (205, 211), (216, 216), (225, 228)];
const AB: &[(u32, u32)] = &[(31, 36), (60, 60), (113, 113), (152, 152)];
const AC: &[(u32, u32)] = &[(44, 48)];
const A: &[(u32, u32)] = &[(0, 0), (43, 43), (51, 59)];
fn in_ranges(r: &[(u32, u32)], op: u32) -> bool {
    r.iter().any(|&(a, b)| (a..=b).contains(&op))
}

#[derive(Clone)]
struct File {
    version: i32,
    secondary: i32,
    /// the other values of the extended header
    extended: [i32; 7],
    strings: Vec<u8>,
    /// first_statement, parm_start, locals, profile, s_name, s_file, numparms
    functions: Vec<([i32; 7], [u8; 8])>,
    globaldefs: Vec<(u32, u32, i32)>,
    fielddefs: Vec<(u32, u32, i32)>,
    globals: Vec<i32>,
    statements: Vec<(u32, [i32; 3])>,
    entityfields: i32,
}

impl File {
    fn text(&mut self, s: &[u8]) -> i32 {
        let at = self.strings.len();
        self.strings.extend_from_slice(s);
        self.strings.push(0);
        at as i32
    }

    fn build(&self) -> Vec<u8> {
        let wide = self.version == 7 && self.secondary == SECONDARY32;
        let mut out = vec![0u8; if self.version == 7 { 92 } else { 60 }];
        let mut header = [0i32; 15];
        (header[0], header[1], header[14]) = (self.version, 1234, self.entityfields);
        let mut section = |out: &mut Vec<u8>, i: usize, n: usize, f: &mut dyn FnMut(&mut Vec<u8>, usize)| {
            (header[i], header[i + 1]) = (out.len() as i32, n as i32);
            (0..n).for_each(|k| f(out, k));
        };
        // the strings have an odd size, so what follows them is unaligned
        section(&mut out, 10, self.strings.len(), &mut |o, k| o.push(self.strings[k]));
        section(&mut out, 2, self.statements.len(), &mut |o, k| {
            let (op, abc) = self.statements[k];
            if wide {
                o.extend(op.to_le_bytes());
                abc.iter().for_each(|v| o.extend(v.to_le_bytes()));
            } else {
                o.extend((op as u16).to_le_bytes());
                abc.iter().for_each(|v| o.extend((*v as u16).to_le_bytes()));
            }
        });
        for (i, defs) in [(4, &self.globaldefs), (6, &self.fielddefs)] {
            section(&mut out, i, defs.len(), &mut |o, k| {
                let (ty, ofs, name) = defs[k];
                if wide {
                    o.extend(ty.to_le_bytes());
                    o.extend(ofs.to_le_bytes());
                } else {
                    o.extend((ty as u16).to_le_bytes());
                    o.extend((ofs as u16).to_le_bytes());
                }
                o.extend(name.to_le_bytes());
            });
        }
        section(&mut out, 8, self.functions.len(), &mut |o, k| {
            self.functions[k].0.iter().for_each(|v| o.extend(v.to_le_bytes()));
            o.extend(self.functions[k].1);
        });
        section(&mut out, 12, self.globals.len(), &mut |o, k| o.extend(self.globals[k].to_le_bytes()));
        for (i, v) in header.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        if self.version == 7 {
            for (i, v) in self.extended.iter().chain([&self.secondary]).enumerate() {
                out[60 + i * 4..64 + i * 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        out
    }
}

/// names some of which the engine looks for (prvm_offsets.h) and some of which are required defs
const NAMES: &[&str] = &["origin", "angles", "light_lev", "classname", "think", "nextthink", "targetname", "target", "self", "time", "enemy", "owner", "solid", "wad", "model", "effects", "__fullspawndata", "GameCommand", "spawnfunc_door", "door", "CSQC_UpdateView", "req_float", "req_vec", "angle", "message", "alpha"];
const TEXTS: &[&str] = &["", "Hello", "a \"quoted\" \\ text\n", "door", "tab\tcr\r", "K%d", "\x01\x07\x08\x1f\x7f", "na\u{ef}ve"];

fn random_file(r: &mut Rng, version: i32, secondary: i32) -> File {
    let mut f = File { version, secondary, extended: [0; 7], strings: vec![0], functions: vec![], globaldefs: vec![], fielddefs: vec![], globals: vec![], statements: vec![], entityfields: 0 };
    let wide = version == 7 && secondary == SECONDARY32;
    let numglobals = 40 + r.n(300);
    f.entityfields = 20 + r.n(60) as i32;
    let mut pool = vec![0];
    for i in 0..60 {
        let s = match r.n(6) {
            0 | 1 => r.pick(NAMES).to_string(),
            2 => format!("autocvar_v{}{}", r.n(9), r.pick(&["", "_x", "_y"])),
            3 => format!("{}{}", r.pick(&["dotranslate_", "notranslate_", "x_"]), i),
            _ => format!("name_{}", r.n(50)),
        };
        pool.push(f.text(s.as_bytes()));
    }
    let texts: Vec<i32> = TEXTS.iter().map(|t| f.text(t.as_bytes())).collect();
    f.globals = (0..numglobals)
        .map(|_| match r.n(6) {
            0 => r.u() as i32,
            1 => (r.n(2000) as f32 * 0.25).to_bits() as i32,
            2 => r.n(100) as i32,
            3 => (r.n(1000) as f32 / 7.0).to_bits() as i32,
            _ => 0,
        })
        .collect();
    let numfunctions = 1 + r.n(40);
    let numstatements = 1 + r.n(200);
    f.functions.push(([0; 7], [0; 8]));
    for _ in 1..numfunctions {
        let builtin = r.one_in(3);
        let first = if builtin { -r.pick(&[1, 642, 642, 7]) } else { r.n(numstatements) as i32 };
        let numparms = r.n(9) as i32 - 1;
        let sizes = std::array::from_fn(|_| r.pick(&[1, 3]));
        let locals = r.n(10);
        f.functions.push(([first, r.n(numglobals - 30) as i32, locals as i32, 9, r.pick(&pool), r.pick(&pool), numparms], sizes));
    }
    let def = |r: &mut Rng, limit: usize, save: bool| {
        let ty = r.pick(&[0, 1, 1, 1, 2, 2, 3, 4, 5, 6, 7]);
        let size = xrs::progs::types::type_size(ty);
        let save = if save && r.one_in(3) { 1 << 15 } else { 0 };
        (ty | save, r.n(limit - size + 1) as u32, r.pick(&pool))
    };
    f.globaldefs = (0..r.n(120)).map(|_| def(r, numglobals, true)).collect();
    f.fielddefs = (0..1 + r.n(60)).map(|_| def(r, f.entityfields as usize, false)).collect();
    // string globals hold real strings, in range, more often than not
    for &(ty, ofs, _) in &f.globaldefs {
        if ty & 0x7fff == 1 {
            f.globals[ofs as usize] = r.pick(&texts);
        }
    }
    for i in 0..numstatements {
        let op = if r.one_in(40) { r.n(400) as u32 } else { r.n(229) as u32 };
        let op = if i + 1 == numstatements { r.pick(&[0, 43, 61]) } else { op };
        let mut o = [0; 3].map(|_: i32| r.n(numglobals) as i32);
        let to = r.n(numstatements) as i32 - i as i32;
        let clean = !r.one_in(20);
        match op {
            49 | 50 => {
                o[1] = to;
                if clean { o[2] = 0 }
            }
            61 => o = if clean { [to, 0, 0] } else { [to, o[1], o[2]] },
            _ if !clean => {}
            _ if in_ranges(AB, op) => o[2] = 0,
            _ if in_ranges(AC, op) => o[1] = 0,
            _ if in_ranges(A, op) => o = [o[0], 0, 0],
            _ => {}
        }
        if wide && matches!(op, 49 | 50 | 61) && r.one_in(4) {
            // only 16 bits of a jump count
            o[if op == 61 { 0 } else { 1 }] += 65536;
        }
        f.statements.push((op, o));
    }
    f
}

const REQUIRED_FIELDS: [Required; 4] = [Required { type_: 2, name: c"req_float".as_ptr() }, Required { type_: 3, name: c"req_vec".as_ptr() }, Required { type_: 1, name: c"message".as_ptr() }, Required { type_: 4, name: c"dimension".as_ptr() }];
const REQUIRED_GLOBALS: [Required; 3] = [Required { type_: 3, name: c"req_vec".as_ptr() }, Required { type_: 1, name: c"req_string".as_ptr() }, Required { type_: 4, name: c"self".as_ptr() }];

/// loads a file into both, after a reset
fn load(what: &str, w: c_int, data: &[u8], required: bool, leaktest: bool) -> bool {
    let (nf, ng) = if required { (4, 3) } else { (0, 0) };
    let ok = both(what, |s| unsafe {
        (s.reset)(w, leaktest, 40, 100, 2);
        let ok = (s.load)(w, data.as_ptr(), data.len(), nf, REQUIRED_FIELDS.as_ptr(), ng, REQUIRED_GLOBALS.as_ptr());
        (s.printcvars)();
        ok
    });
    same_state(what, w);
    ok
}

struct Settings<'a> {
    flags: [c_int; 5],
    noescapes: &'a CStr,
    language: &'a CStr,
    common: Option<&'a CStr>,
    own: Option<&'a CStr>,
}
impl Default for Settings<'_> {
    fn default() -> Self {
        Settings { flags: [0; 5], noescapes: c"wad", language: c"", common: None, own: None }
    }
}
fn settings(s: Settings) {
    let p = |f: Option<&CStr>| f.map_or(null(), |f| f.as_ptr());
    for side in &SIDES {
        let [a, b, c, d, e] = s.flags;
        unsafe { (side.settings)(a, b, c, d, e, s.noescapes.as_ptr(), s.language.as_ptr(), p(s.common), p(s.own)) };
    }
}
fn new_cvars() {
    for s in &SIDES {
        unsafe {
            (s.clearcvars)();
            (s.addcvar)(c"v1".as_ptr(), c"1.5 2 -3".as_ptr(), 0);
            (s.addcvar)(c"v2".as_ptr(), c"private".as_ptr(), 1 << 9);
            (s.addcvar)(c"v3".as_ptr(), c"".as_ptr(), 0);
        }
    }
}

#[test]
fn loading() {
    let _l = lock();
    let mut r = Rng(1);
    let mut seen = [false; 229];
    let mut loaded = 0;
    for i in 0..1500 {
        let (version, secondary) = r.pick(&[(6, 0), (6, 0), (7, SECONDARY16), (7, SECONDARY32), (7, SECONDARY32)]);
        let f = random_file(&mut r, version, secondary);
        settings(Settings { flags: [0, r.one_in(4) as c_int, r.one_in(4) as c_int, 0, 0], ..Default::default() });
        new_cvars();
        let w = r.n(3) as c_int;
        let what = format!("file {i} version {version} {secondary}");
        if load(&what, w, &f.build(), r.one_in(2), r.one_in(4)) {
            loaded += 1;
            f.statements.iter().filter(|s| s.0 < 229).for_each(|s| seen[s.0 as usize] = true);
            finding(&what, w, &mut r);
        }
    }
    assert!(loaded > 1300, "{loaded} loaded");
    assert!(seen.iter().all(|&s| s));
}

fn finding(what: &str, w: c_int, r: &mut Rng) {
    for kind in 0..4 {
        for _ in 0..12 {
            let name = c(match r.n(4) {
                0 => r.pick(NAMES).to_string(),
                1 => format!("autocvar_v{}", r.n(9)),
                2 => r.pick(&["", "req_string", "dimension", "nothing", "name_"]).to_string(),
                _ => format!("name_{}", r.n(50)),
            }
            .as_bytes());
            both(&format!("{what} find {kind} {name:?}"), |s| unsafe { (s.find)(w, kind, name.as_ptr()) });
        }
    }
    for ofs in 0..80 {
        both(what, |s| unsafe { ((s.atofs)(w, true, ofs), (s.atofs)(w, false, ofs)) });
    }
}

/// names that aren't constant strings: the C looks each one up through PRVM_GetString
#[test]
fn strange_names() {
    let _l = lock();
    let mut r = Rng(2);
    for i in 0..300 {
        settings(Settings { flags: [0, 0, 1, 0, 0], ..Default::default() });
        let mut f = random_file(&mut r, 6, 0);
        let size = f.strings.len() as i32;
        for k in 0..f.fielddefs.len() {
            if r.one_in(8) {
                f.fielddefs[k].2 = r.pick(&[-1, i32::MIN, size + 5, size, KNOWNBASE, KNOWNBASE + 1, KNOWNBASE + 2, KNOWNBASE + 900, 0x2000_0000, i32::MAX]);
            }
        }
        new_cvars();
        let what = format!("strange {i}");
        if !load(&what, 1, &f.build(), r.one_in(2), false) {
            continue;
        }
        both(&what, |s| unsafe { (s.settempstring)(1, c"originsolidthink".as_ptr(), 16) });
        finding(&what, 1, &mut r);
        same_state(&what, 1);
    }
}

/// what the C does with this file is no memory error (the conditions of load.rs, written down again)
fn in_bounds(f: &File, data: &[u8], required: bool) -> bool {
    let h = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap()) as u64;
    let wide = f.version == 7 && f.secondary == SECONDARY32;
    let sizes = if wide { [16, 12, 12, 36, 1, 4] } else { [8, 8, 8, 36, 1, 4] };
    if (0..6).any(|k| h(2 + k * 2) + h(3 + k * 2) * sizes[k] > data.len() as u64) {
        return false;
    }
    let globals = h(13) as i64 + 2 + if required { 5 } else { 0 };
    let fields = h(14) as i64 + if required { 6 } else { 0 };
    let ok = |&(ty, ofs, _): &(u32, u32, i32), limit: i64| {
        let size = match ty & !(1 << 15) { 0 => 0, 3 => 3, 7 => 2, _ => 1 };
        ofs as i64 + size <= limit
    };
    let function = |(v, sizes): &([i32; 7], [u8; 8])| {
        let n = v[6].max(0) as usize;
        v[0] < 0 || (v[2] >= 0 && n <= 8 && {
            let used = (v[2] as i64).max(sizes[..n].iter().map(|&s| s as i64).sum());
            used == 0 || (v[1] >= 0 && v[1] as i64 + used <= globals && (0..n).all(|i| sizes[i] == 0 || (4 + i * 3 + sizes[i] as usize) as i64 <= globals))
        })
    };
    // negative operands pass the C's check, except of jumps
    let statement = |&(op, o): &(u32, [i32; 3])| {
        let used: &[usize] = if op == 61 || op >= 229 { &[] } else if matches!(op, 49 | 50) || in_ranges(A, op) { &[0] } else if in_ranges(AB, op) { &[0, 1] } else if in_ranges(AC, op) { &[0, 2] } else if in_ranges(ABC, op) { &[0, 1, 2] } else { &[] };
        !wide || used.iter().all(|&i| o[i] >= 0)
    };
    (1..1 << 24).contains(&fields) && h(14) < 1 << 24 && f.globaldefs.iter().all(|d| ok(d, globals)) && f.fielddefs.iter().all(|d| ok(d, fields)) && f.functions.iter().all(function) && f.statements.iter().all(statement)
}

#[test]
fn broken_files() {
    let _l = lock();
    let mut r = Rng(3);
    let mut refused = std::collections::BTreeMap::<String, usize>::new();
    let mut only_rust = 0;
    for i in 0..6000 {
        settings(Settings::default());
        let (version, secondary) = r.pick(&[(6, 0), (7, SECONDARY16), (7, SECONDARY32)]);
        let mut f = random_file(&mut r, version, secondary);
        let odd = [-1, 0, 1, 40, 65535, 70000, 339, 342, i32::MAX, i32::MIN, r.u() as i32];
        let (ns, nf, ngd, nfd) = (f.statements.len(), f.functions.len(), f.globaldefs.len(), f.fielddefs.len());
        let k = r.n(16);
        match k {
            0 => f.version = r.pick(&[0, 5, 7, 8]),
            1 => f.secondary = r.pick(&[0, 1, SECONDARY16 + 1]),
            2 => f.extended[r.n(7)] = 1,
            3 | 4 => f.statements[r.n(ns)].1[r.n(3)] = r.pick(&odd),
            5 => f.statements[ns - 1].0 = r.n(300) as u32,
            6 => f.statements.clear(),
            7 => f.functions[r.n(nf)].0[r.n(7)] = r.pick(&odd),
            8 => f.functions[r.n(nf)].1[r.n(8)] = r.u() as u8,
            9 if ngd > 0 => f.globaldefs[r.n(ngd)].1 = r.pick(&odd) as u32,
            10 => f.fielddefs[r.n(nfd)].1 = r.pick(&odd) as u32,
            11 => f.fielddefs[r.n(nfd)].0 |= 1 << 15,
            12 => f.entityfields = r.pick(&[-5, 0, 3, 20, 1 << 30, i32::MAX]),
            13 if ngd > 0 => f.globaldefs[r.n(ngd)].0 = r.n(20) as u32,
            _ => {}
        }
        if f.version != 7 || f.secondary != SECONDARY32 {
            // what the file can hold
            f.globaldefs.iter_mut().chain(&mut f.fielddefs).for_each(|d| (d.0, d.1) = (d.0 & 0xffff, d.1 & 0xffff));
            f.statements.iter_mut().for_each(|s| (s.0, s.1) = (s.0 & 0xffff, s.1.map(|v| v & 0xffff)));
        }
        let mut data = f.build();
        if k >= 14 {
            // the header
            let at = 4 * (2 + r.n(13));
            let any = r.u() as i32;
            let v = r.pick(&[0, 1, 60, data.len() as i32 - 1, data.len() as i32, i32::MAX, -1, any]);
            data[at..at + 4].copy_from_slice(&v.to_le_bytes());
            if data[8..60] != f.build()[8..60] {
                // The records are no longer those of `f`: only the Rust reads this
                unsafe {
                    log();
                    (SIDES[1].reset)(0, false, 40, 100, 2);
                    if !(SIDES[1].load)(0, data.as_ptr(), data.len(), 4, REQUIRED_FIELDS.as_ptr(), 3, REQUIRED_GLOBALS.as_ptr()) {
                        only_rust += 1;
                        let l = log();
                        *refused.entry(l[l.find("ERROR").unwrap()..].chars().filter(|c| !c.is_ascii_digit()).collect()).or_default() += 1;
                    }
                }
                continue;
            }
        }
        new_cvars();
        let required = r.one_in(2);
        let header_ok = (f.version == 6 || f.version == 7 && matches!(f.secondary, SECONDARY16 | SECONDARY32)) && [3, 5, 6].iter().all(|&i| f.extended[i] == 0 || f.version == 6);
        let what = format!("broken {i} ({k})");
        let error = if header_ok && !in_bounds(&f, &data, required) {
            only_rust += 1;
            let (nf, ng) = if required { (4, 3) } else { (0, 0) };
            unsafe {
                log();
                (SIDES[1].reset)(0, false, 40, 100, 2);
                assert!(!(SIDES[1].load)(0, data.as_ptr(), data.len(), nf, REQUIRED_FIELDS.as_ptr(), ng, REQUIRED_GLOBALS.as_ptr()), "{what} loaded");
            }
            log()
        } else {
            let ok = load(&what, 0, &data, required, false);
            unsafe {
                (SIDES[1].reset)(0, false, 40, 100, 2);
                (SIDES[1].load)(0, data.as_ptr(), data.len(), required as c_int * 4, REQUIRED_FIELDS.as_ptr(), required as c_int * 3, REQUIRED_GLOBALS.as_ptr());
            }
            let l = log();
            if ok { continue } else { l }
        };
        let error = error[error.find("ERROR").unwrap()..].chars().filter(|c| !c.is_ascii_digit() && *c != '-').collect();
        *refused.entry(error).or_default() += 1;
    }
    println!("{only_rust} only refused by the Rust: {refused:#?}");
    assert!(refused.len() >= 18, "{} kinds of errors", refused.len());
}

/// the installed game's programs; nothing if they aren't there
fn real_progs() -> Vec<(&'static str, Vec<u8>)> {
    let pack = "/usr/share/xonotic/data/xonotic-rsync-data.pk3";
    ["csprogs.dat", "menu.dat", "progs.dat"]
        .into_iter()
        .filter_map(|n| {
            let out = std::process::Command::new("unzip").args(["-p", pack, n]).output().ok()?;
            (out.status.success() && out.stdout.len() > 1000).then_some((n, out.stdout))
        })
        .collect()
}

#[test]
fn real_files() {
    let _l = lock();
    settings(Settings::default());
    for (name, data) in real_progs() {
        for s in &SIDES {
            unsafe { (s.clearcvars)() };
        }
        // twice: the second time every autocvar has its cvar
        assert!(load(name, 1, &data, true, false));
        assert!(load(name, 1, &data, true, false));
        let p = unsafe { &*(SIDES[0].prog)(1) };
        println!("{name}: {} globaldefs, {} fields, {} functions", p.numglobaldefs, p.numfielddefs, p.numfunctions);
        for i in (0..p.numfunctions).step_by(97) {
            let n = unsafe { (*p.functions.add(i as usize)).s_name };
            both(name, |s| unsafe { (s.find)(1, 2, (s.getstring)(1, n)) });
        }
    }
}

// ---- strings and the collector ----

/// a program whose string globals and fields the test fills
fn plain_program(r: &mut Rng, w: c_int, leaktest: bool) {
    loop {
        let f = random_file(r, 6, 0);
        for s in &SIDES {
            unsafe { (s.clearcvars)() };
        }
        if load("plain", w, &f.build(), true, leaktest) {
            return;
        }
    }
}

#[test]
fn strings() {
    let _l = lock();
    let mut r = Rng(4);
    // addresses that both builds get
    let engine: Vec<CString> = (0..400).map(|i| c(format!("engine string {i}").as_bytes())).collect();
    for round in 0..60 {
        let w = round % 3;
        settings(Settings { flags: [0, r.one_in(6) as c_int, r.one_in(2) as c_int, 1, 0], ..Default::default() });
        for s in &SIDES {
            unsafe { (s.time)(1.0) };
        }
        let leaktest = r.one_in(3);
        plain_program(&mut r, w, leaktest);
        for s in &SIDES {
            unsafe { (*(s.prog)(w)).num_edicts = 40 };
        }
        let mut zone = vec![];
        let grow = r.pick(&[1, 3, 8]);
        for step in 0..3000 {
            let what = format!("round {round} step {step}");
            let any = match r.n(8) {
                0 => r.u() as c_int,
                1 => KNOWNBASE + r.n(3000) as c_int - 10,
                2 => r.n(70000) as c_int,
                3 => 0,
                _ if !zone.is_empty() => r.pick(&zone),
                _ => KNOWNBASE,
            };
            match r.n(14) {
                0..=3 if r.n(8) < grow => {
                    let n = r.n(40);
                    let i = both(&what, |s| unsafe {
                        let mut p = std::ptr::null_mut();
                        let i = (s.allocstring)(w, n, &mut p);
                        assert_eq!(p.is_null(), n == 0);
                        for k in 0..n.saturating_sub(1) {
                            *p.add(k) = b'a' as c_char + (step + k) as c_char % 26;
                        }
                        i
                    });
                    if i != 0 {
                        zone.push(i);
                    }
                }
                0..=4 => {
                    // only zone strings: an engine string can't be freed here
                    let engine = any >= KNOWNBASE && !zone.contains(&any);
                    if !engine || unsafe { (*(SIDES[0].prog)(w)).numknownstrings } <= any - KNOWNBASE {
                        let done = both(&what, |s| unsafe { (s.freestring)(w, any) });
                        if done == 0 {
                            zone.retain(|&z| z != any);
                        }
                    }
                }
                5 | 6 => {
                    let e = &engine[r.n(if round % 2 == 0 { 400 } else { 30 })];
                    both(&what, |s| unsafe { (s.setenginestring)(w, e.as_ptr()) });
                }
                7 => {
                    let e = &engine[r.n(400)];
                    let i = if r.one_in(3) { any } else { both(&what, |s| unsafe { (s.setenginestring)(w, engine[r.0 as usize % 7].as_ptr()) }) };
                    both(&what, |s| unsafe { string((s.changeenginestring)(w, i, if step % 50 == 0 && !zone.contains(&i) { null() } else { e.as_ptr() })) });
                }
                8 => {
                    let t = &engine[r.n(400)];
                    let n = r.n(t.as_bytes().len() + 1);
                    both(&what, |s| unsafe { (s.settempstring)(w, t.as_ptr(), n) });
                }
                9 if r.one_in(3) => {
                    // a tempstring of the buffer, which may have to grow
                    both(&what, |s| unsafe {
                        let p = &*(s.prog)(w);
                        let long = vec![b'x'; 16000];
                        let long = CString::new(long).unwrap();
                        let i = (s.settempstring)(w, long.as_ptr(), 16000 + (step as usize % 2) * 5000);
                        let j = (s.settempstring)(w, (s.getstring)(w, i), 15000.min(CStr::from_ptr((s.getstring)(w, i)).to_bytes().len()));
                        (i, j, (s.setenginestring)(w, (s.getstring)(w, j)), (s.setenginestring)(w, p.strings))
                    });
                    if r.one_in(3) {
                        for s in &SIDES {
                            unsafe { (*(s.prog)(w)).tempstringsbuf.cursize = 0 };
                        }
                    }
                }
                10 => {
                    both(&what, |s| unsafe { string((s.getstring)(w, any)) });
                }
                11 => unsafe {
                    // a reference in a global or a field, now and then to nothing. The C reads out of bounds for numbers
                    // of no string in a field.
                    let p = &*(SIDES[0].prog)(w);
                    if r.one_in(2) {
                        let d = &*p.globaldefs.add(r.n(p.numglobaldefs as usize));
                        for s in &SIDES {
                            *(*(s.prog)(w)).globals.ip.add(d.ofs as usize) = any;
                        }
                    } else {
                        let d = &*p.fielddefs.add(r.n(p.numfielddefs as usize));
                        let ofs = r.n(40) * p.entityfields as usize + d.ofs as usize;
                        let v = if any & KNOWNBASE != 0 && !(KNOWNBASE..KNOWNBASE + p.numknownstrings).contains(&any) { 0 } else { any };
                        for s in &SIDES {
                            *(*(s.prog)(w)).edictsfields.ip.add(ofs) = v;
                        }
                    }
                },
                12 if r.one_in(8) => {
                    // The engine never takes the mark away; the sweep must be right if it did
                    let k = 1 + r.n(3);
                    for s in &SIDES {
                        unsafe {
                            let p = &*(s.prog)(w);
                            for i in (0..p.numknownstrings as usize).step_by(k) {
                                *p.knownstrings_flags.add(i) &= !2;
                            }
                        }
                    }
                }
                _ => {
                    let limit = r.pick(&[0, -3, 1, 7, 64, 100, 900, 5000]);
                    let strings = !r.one_in(20);
                    both(&what, |s| unsafe {
                        (s.gcstrings)(strings as c_int);
                        (s.gc)(w, limit)
                    });
                    let p = unsafe { &*(SIDES[0].prog)(w) };
                    zone.retain(|&z| unsafe { !(*p.knownstrings.add((z - KNOWNBASE) as usize)).is_null() });
                    if step % 16 == 0 {
                        same_state(&what, w);
                    }
                }
            }
        }
        same_state(&format!("round {round}"), w);
        both("leaktest", |s| unsafe { (s.leaktest)(w) });
    }
}

/// the same address in several slots: the engine frees a string and the memory comes back
#[test]
fn reused_addresses() {
    let _l = lock();
    settings(Settings::default());
    let mut r = Rng(5);
    plain_program(&mut r, 0, false);
    let text: Vec<CString> = (0..12).map(|i| c(&[b'a' + i])).collect();
    let mut known = vec![];
    for (i, t) in text.iter().enumerate() {
        known.push(both("set", |s| unsafe { (s.setenginestring)(0, t.as_ptr()) }));
        assert!(i == 0 || known[i] > known[i - 1]);
    }
    for step in 0..5000 {
        let (k, t) = (r.pick(&known), &text[r.n(3)]);
        both("change", |s| unsafe { (s.changeenginestring)(0, k, t.as_ptr()) });
        both("lookup", |s| unsafe { (s.setenginestring)(0, text[step % 3].as_ptr()) });
    }
    same_state("reused", 0);
}

#[test]
fn leak_test() {
    let _l = lock();
    let mut r = Rng(6);
    for round in 0..400 {
        let w = r.n(3) as c_int;
        settings(Settings { flags: [0, 0, 0, 0, r.one_in(2) as c_int], ..Default::default() });
        for s in &SIDES {
            unsafe { (s.time)(100.0) };
        }
        plain_program(&mut r, w, true);
        let n = 3 + r.n(37);
        for s in &SIDES {
            unsafe {
                (*(s.prog)(w)).num_edicts = n as c_int;
                (*(s.prog)(w)).depth = 1;
                (*(s.prog)(w)).inittime = 50.0;
            }
        }
        let mut strings = vec![0];
        for _ in 0..r.n(150) {
            let long = r.n(4);
            strings.push(both("alloc", |s| unsafe {
                let mut p = std::ptr::null_mut();
                let i = (s.allocstring)(w, 5, &mut p);
                *p = b'a' as c_char + long as c_char;
                i
            }));
        }
        for j in 0..n {
            let (free, new, refs) = (r.one_in(6), r.one_in(2), r.n(6));
            let origin = r.one_in(2);
            for s in &SIDES {
                unsafe {
                    let ed = &mut *(*(s.prog)(w)).edicts.add(j);
                    ed.free = free;
                    ed.freetime = if new { 70.0 } else { 100.0 };
                    if origin {
                        (s.allocstring)(w, 9, &mut (*ed.priv_.required).allocation_origin as *mut _ as *mut *mut c_char);
                        *((*ed.priv_.required).allocation_origin as *mut c_char) = b'O' as c_char;
                    }
                }
            }
            for _ in 0..refs {
                let p = unsafe { &*(SIDES[0].prog)(w) };
                let d = unsafe { &*p.fielddefs.add(r.n(p.numfielddefs as usize)) };
                let v = if d.type_ == 1 { r.pick(&strings) } else if d.type_ == 4 { r.n(n + 1) as c_int } else { r.one_in(8) as c_int };
                for s in &SIDES {
                    unsafe { *(*(*(s.prog)(w)).edicts.add(j)).fields.ip.add(d.ofs as usize) = v };
                }
            }
        }
        // the globals are random numbers: entity globals get valid ones, or once in a while an error
        let p = unsafe { &*(SIDES[0].prog)(w) };
        let bad = r.one_in(8);
        for i in 0..p.numglobaldefs as usize {
            let d = unsafe { &*p.globaldefs.add(i) };
            if d.type_ & 0x7fff == 4 {
                let v = if bad { r.pick(&[-1, 5, 3, 1000]) } else if r.one_in(3) { r.n(n) as c_int } else { 0 };
                for s in &SIDES {
                    unsafe { *(*(s.prog)(w)).globals.ip.add(d.ofs as usize) = v };
                }
            }
        }
        both(&format!("leaktest {round}"), |s| unsafe {
            (s.leaktest)(w);
            let p = &*(s.prog)(w);
            (0..n).map(|j| (*(*p.edicts.add(j)).priv_.required).mark).collect::<Vec<_>>()
        });
    }
}

// ---- text ----

fn random_value(r: &mut Rng) -> String {
    match r.n(14) {
        0 => format!("{}", r.n(50)),
        1 => format!("{} {} {}", r.n(100), r.n(100) as f32 / 3.0, -(r.n(9) as i32)),
        2 => "1e3 0x10 nan".into(),
        3 => r.pick(&["", " ", "  7", "-1", "1 2", "1\t2  3 4", "inf", "99999999999", "abc", "60", "99", "100", "100", "101"]).into(),
        4 => format!(".{}", r.pick(NAMES)),
        5 => r.pick(NAMES).into(),
        6 => r.pick(&["a\\nb", "\\\\", "c:\\maps\\x", "end\\", "\\r\\t\\q", "\\\\n"]).into(),
        7 => "z".repeat(r.n(300)),
        8 => format!("{}.{:05}", r.u() % 1000, r.u() % 100000),
        9 => format!("{}e{}", r.u(), r.n(60) as i32 - 30),
        10 => ".name_7".into(),
        _ => format!("name_{}", r.n(50)),
    }
}
fn random_key(r: &mut Rng) -> String {
    match r.n(8) {
        0 => r.pick(&["angle", "light", "_comment", "", "wad", "origin  ", " ", "angles", "}"]).into(),
        1 | 2 => format!("name_{}", r.n(50)),
        3 => "k".repeat(r.n(400)),
        _ => r.pick(NAMES).into(),
    }
}
fn random_entity(r: &mut Rng, closed: bool) -> String {
    let mut t = String::new();
    for _ in 0..r.n(8) {
        t += &format!("\"{}\"{}\"{}\"\n", random_key(r), r.pick(&[" ", "\t", "", " // x\n", "/* y */"]), random_value(r));
    }
    if r.one_in(30) {
        t += "\"origin\" }";
    }
    t + if closed { "}\n" } else { "" }
}

#[test]
fn parsing() {
    let _l = lock();
    let mut r = Rng(7);
    let mut done = 0;
    for round in 0..1500 {
        let w = r.n(3) as c_int;
        settings(Settings { flags: [r.one_in(4) as c_int, 0, 0, 0, 0], noescapes: r.pick(&[c"wad", c"", c"wad message \"model\" // x", c"name_3 name_4"]), ..Default::default() });
        for s in &SIDES {
            unsafe { (s.time)(5.0 + round as f64) };
        }
        plain_program(&mut r, w, false);
        let what = format!("round {round}");
        for _ in 0..4 {
            let closed = !r.one_in(12);
            let t = c(random_entity(&mut r, closed).as_bytes());
            let (ent, saveload) = (3 + r.n(30) as c_int, r.one_in(2));
            let end = both(&format!("{what} {t:?}"), |s| unsafe { (s.parseedict)(w, ent, t.as_ptr(), saveload) });
            done += (end > 0) as usize;
            let t = c(random_entity(&mut r, closed).as_bytes());
            both(&format!("{what} globals {t:?}"), |s| unsafe { (s.parseglobals)(w, t.as_ptr()) });
            same_state(&what, w);
        }
        for _ in 0..12 {
            let p = unsafe { &*(SIDES[0].prog)(w) };
            let ent = r.n(35) as c_int - 1;
            let def = r.n(if ent < 0 { p.numglobaldefs } else { p.numfielddefs } as usize) as c_int;
            let t = c(random_value(&mut r).as_bytes());
            let backslash = r.one_in(2);
            both(&format!("{what} def {def} of {ent} = {t:?}"), |s| unsafe { (s.parseepair)(w, ent, def, t.as_ptr(), backslash) });
        }
        same_state(&what, w);
        if w == 0 {
            let mut t = String::new();
            for _ in 0..r.n(6) {
                t += &format!("{{\n\"classname\" \"{}\"\n{}", r.pick(&["door", "wall", ""]), random_entity(&mut r, true));
            }
            t += r.pick(&["", "", "", "x"]);
            let t = c(t.as_bytes());
            both(&format!("{what} map {t:?}"), |s| unsafe { (s.loadfromfile)(w, t.as_ptr()) });
            same_state(&what, w);
        }
    }
    assert!(done > 1000, "{done} entities parsed");
}

#[test]
fn values() {
    let _l = lock();
    let mut r = Rng(8);
    for round in 0..300 {
        settings(Settings { flags: [r.one_in(4) as c_int, 0, r.one_in(4) as c_int, 0, 0], ..Default::default() });
        plain_program(&mut r, 1, false);
        let what = format!("round {round}");
        let mut strings = vec![0, 1, 60];
        for _ in 0..20 {
            let t = random_value(&mut r) + r.pick(TEXTS);
            strings.push(both(&what, |s| unsafe {
                let mut p = std::ptr::null_mut();
                let i = (s.allocstring)(1, t.len() + 1, &mut p);
                std::ptr::copy_nonoverlapping(t.as_ptr(), p as *mut u8, t.len());
                i
            }));
        }
        for _ in 0..150 {
            let v = [0; 3].map(|_: i32| match r.n(5) {
                0 => r.u() as i32,
                1 => r.n(60) as i32,
                2 => (r.n(1000) as f32 / 9.0).to_bits() as i32,
                3 => -(r.n(5) as i32),
                _ => r.pick(&strings),
            });
            let (ty, size, ugly) = (r.n(10) as c_uint | if r.one_in(2) { 1 << 15 } else { 0 }, r.pick(&[2, 3, 5, 17, 40, 500]), r.one_in(2));
            both(&format!("{what} type {ty} {v:?} in {size}"), |s| unsafe {
                let mut line = [0x55 as c_char; 512];
                (s.valuestring)(1, ugly, ty, v.as_ptr() as _, line.as_mut_ptr(), size);
                assert!(line[size..].iter().all(|&c| c == 0x55));
                string(line.as_ptr())
            });
        }
        // savegame text, and back
        for ent in -1..12 {
            let p = unsafe { &*(SIDES[0].prog)(1) };
            for _ in 0..12 {
                let d = unsafe { if ent < 0 { *p.globaldefs.add(r.n(p.numglobaldefs as usize)) } else { *p.fielddefs.add(r.n(p.numfielddefs as usize)) } };
                let v = if d.type_ & 0x7fff == 1 { r.pick(&strings) } else { r.pick(&[0, 1, 5, 0x3fc00000, -7]) };
                for s in &SIDES {
                    unsafe {
                        let p = &*(s.prog)(1);
                        *(if ent < 0 { p.globals.ip } else { (*p.edicts.add(ent as usize)).fields.ip }).add(d.ofs as usize) = v;
                    }
                }
            }
            let free = ent == 7;
            both(&format!("{what} write {ent}"), |s| unsafe {
                if ent >= 0 {
                    (*(*(s.prog)(1)).edicts.add(ent as usize)).free = free;
                }
                let mut t = null();
                let n = (s.write)(1, ent, &mut t);
                assert!((*(s.prog)(1)).statestring.is_null());
                String::from_utf8_lossy(bytes(t, n)).into_owned()
            });
        }
        same_state(&what, 1);
    }
}

// ---- translations ----

#[test]
fn po_strings() {
    let _l = lock();
    let mut r = Rng(9);
    let alphabet = b"ab\\\\\\ntr017\"9\n\t\r\x07\x08\x01\x1f\x7f\xe9 ";
    for i in 0..60000 {
        let text: Vec<u8> = (0..r.n(24)).map(|_| r.pick(alphabet)).collect();
        // The C writes its terminator behind a full buffer, and looks behind the text after a backslash at its end
        let size = r.pick(&[0, 1, 2, 5, 100]);
        for parse in [false, true] {
            if parse && text.iter().rev().take_while(|&&c| c == b'\\').count() % 2 == 1 {
                continue;
            }
            let mut rust = vec![];
            if parse { po::parse(&mut rust, &text, size) } else { po::unparse(&mut rust, &text, size) }
            let mut buf = [0x55 as c_char; 128];
            let t = c(&text);
            let cs = unsafe {
                Cprogs_t_po_string(parse as c_int, buf.as_mut_ptr(), t.as_ptr(), size);
                string(buf.as_ptr()).unwrap()
            };
            assert_eq!(cs, rust, "{i} {parse} {size} {t:?}");
        }
    }
}

fn random_po(r: &mut Rng) -> String {
    let mut t = String::new();
    for _ in 0..r.n(30) {
        let nl = r.pick(&["\n", "\n", "\r\n"]);
        let text = r.pick(&["Hello", "a \\\"quoted\\\" \\\\ text\\n", "door", "tab\\tcr\\r", "K%d", "", "\\001\\a\\b\\037\\177", "Hallo\\101\\7", "zero\\000cut", "unfinished", "x_1"]);
        t += &match r.n(14) {
            0 => format!("# comment{nl}"),
            1 => nl.to_string(),
            2 => format!("msgid_plural \"{text}\"{nl}"),
            3 => format!("msgid \"\"{nl}\"{text}\"{nl}\"more\"{nl}"),
            4 => format!("msgstr \"{text}\"{nl}\"{text}\"{nl}"),
            5 => format!("msgid \"{text}{nl}"),
            6 => format!("msgstr \"{text}\" {nl}"),
            7..=9 => format!("msgstr \"{text}\"{nl}"),
            _ => format!("msgid \"{text}\"{nl}"),
        };
    }
    // the C copies -1 bytes for a line of just one quote
    let t = t.replace("\"\n\"\n", "\"\n").replace(" \"\n", "\n").replace(" \"\r\n", "\r\n");
    if r.one_in(5) { t.trim_end().to_string() } else { t }
}

#[test]
fn translations() {
    let _l = lock();
    let mut r = Rng(10);
    let mut translated = 0;
    for i in 0..3000 {
        let files = [0; 2].map(|_| (!r.one_in(4)).then(|| c(random_po(&mut r).as_bytes())));
        let f = random_file(&mut r, 6, 0);
        let mut f = f;
        if r.one_in(2) {
            // without names that choose
            for (_, _, n) in &mut f.globaldefs {
                *n = r.pick(&[0, f.functions[0].0[4]]);
            }
        }
        let language = r.pick(&[c"de", c"de", c"dump"]);
        settings(Settings { language, common: files[0].as_deref(), own: files[1].as_deref(), ..Default::default() });
        new_cvars();
        let what = format!("translation {i} {language:?} {files:?}");
        load(&what, r.n(3) as c_int, &f.build(), r.one_in(2), false);
        let out = both(&what, |s| unsafe {
            let mut t = null();
            let n = (s.output)(&mut t);
            bytes(t, n).to_vec()
        });
        translated += (!out.is_empty()) as usize;
        translated += unsafe { ((*(SIDES[0].prog)(0)).numknownstrings > 10) as usize };
    }
    assert!(translated > 300, "{translated}");
}

// ---- where the C has no defined answer ----

#[test]
fn unterminated_and_out_of_range() {
    let _l = lock();
    settings(Settings::default());
    let mut r = Rng(11);
    let rust = &SIDES[1];
    unsafe {
        // the last string without its terminator
        let mut f = random_file(&mut r, 6, 0);
        f.strings.extend(b"lastname");
        f.fielddefs[0].2 = f.strings.len() as i32 - 8;
        let data = f.build();
        (rust.clearcvars)();
        (rust.reset)(0, false, 40, 100, 2);
        assert!((rust.load)(0, data.as_ptr(), data.len(), 4, REQUIRED_FIELDS.as_ptr(), 3, REQUIRED_GLOBALS.as_ptr()));
        assert_eq!((rust.find)(0, 0, c"lastname".as_ptr()), 0);
        assert_eq!((rust.find)(0, 0, c"lastnames".as_ptr()), -1);
        // numbers of no string in the string fields
        let p = &mut *(rust.prog)(0);
        p.num_edicts = 40;
        for v in [KNOWNBASE + 5000, -1, -KNOWNBASE, i32::MAX] {
            for i in 0..p.entityfieldsarea as usize {
                *p.edictsfields.ip.add(i) = v;
            }
            for _ in 0..12 {
                (rust.gc)(0, 100000);
            }
            assert!((0..p.entityfieldsarea as usize).all(|i| *p.edictsfields.ip.add(i) == v));
        }
        // an entity over the limit
        let entity = (0..p.numfielddefs).find(|&i| (*p.fielddefs.add(i as usize)).type_ == 4).unwrap();
        log();
        assert_eq!((rust.parseepair)(0, 5, entity, c"5000".as_ptr(), false), -1);
        assert!(raw_log().contains("ERROR PRVM_EDICT_NUM: server: bad number 5000"));
        // a line of one quote, a backslash before the closing one
        let mut p = po::Po::default();
        p.add(b"msgid \"\n\"\r\nmsgid \"a\\\"\nmsgstr \"b\\\"\nmsgid \"c\"\nmsgstr \"");
        assert_eq!(p.get(b"a"), Some(&b"b"[..]));
        assert_eq!(p.get(b"c"), None);
        // text longer than the C's buffer
        let long = "y".repeat(16000);
        p.add(format!("msgid \"l\"\nmsgstr \"{long}\"\n\"{long}\"\n").as_bytes());
        assert_eq!(p.get(b"l").unwrap().len(), 16384);
    }
}

// ---- speed ----

/// minimum time of `f` on each side, alternating, in ns per `per`
fn race(what: &str, per: usize, mut f: impl FnMut(&Side)) {
    let mut best = [f64::MAX; 2];
    for _ in 0..25 {
        for (i, s) in SIDES.iter().enumerate() {
            let t = Instant::now();
            f(s);
            best[i] = best[i].min(t.elapsed().as_nanos() as f64);
        }
    }
    println!("{what:44} C {:9.2} ns  Rust {:9.2} ns  ratio {:.2}", best[0] / per as f64, best[1] / per as f64, best[0] / best[1]);
}

/// cargo test --release -p xrs --features difftest --test progs_diff -- --ignored --nocapture
#[test]
#[ignore]
fn bench() {
    let _l = lock();
    settings(Settings::default());
    let real = real_progs();
    let Some((_, data)) = real.first() else { return };
    let load = |s: &Side| unsafe {
        (s.reset)(1, false, 3000, 4000, 2);
        assert!((s.load)(1, data.as_ptr(), data.len(), 4, REQUIRED_FIELDS.as_ptr(), 3, REQUIRED_GLOBALS.as_ptr()));
    };
    race("load csprogs.dat", 1, load);
    // as in a game: thousands of known strings, most of them zone strings in use
    let engine: Vec<CString> = (0..1500).map(|i| c(format!("models/some/path{i}.md3").as_bytes())).collect();
    let mut nums = vec![];
    for (i, s) in SIDES.iter().enumerate() {
        unsafe {
            load(s);
            let p = &mut *(s.prog)(1);
            p.num_edicts = 3000;
            for e in &engine {
                (s.setenginestring)(1, e.as_ptr());
                for _ in 0..4 {
                    let n = (s.allocstring)(1, 24, std::ptr::null_mut());
                    if i == 0 {
                        nums.push(n);
                    }
                }
            }
            let strings: Vec<usize> = (0..p.numfielddefs as usize).filter(|&i| (*p.fielddefs.add(i)).type_ == 1).map(|i| (*p.fielddefs.add(i)).ofs as usize).collect();
            let mut r = Rng(3);
            for e in 0..3000 {
                for &o in &strings {
                    if r.one_in(4) {
                        *p.edictsfields.ip.add(e * p.entityfields as usize + o) = nums[r.n(nums.len())];
                    }
                }
            }
        }
    }
    let constants: Vec<c_int> = (0..1000).map(|i| i * 700).collect();
    race("PRVM_GetString constant", 1000, |s| constants.iter().for_each(|&n| unsafe { black_box((s.getstring)(1, n)); }));
    race("PRVM_GetString zone", 1000, |s| nums[..1000].iter().for_each(|&n| unsafe { black_box((s.getstring)(1, n)); }));
    race("PRVM_SetEngineString, known", 1500, |s| engine.iter().for_each(|e| unsafe { black_box((s.setenginestring)(1, e.as_ptr())); }));
    race("PRVM_SetEngineString, one known", 1500, |s| engine.iter().for_each(|_| unsafe { black_box((s.setenginestring)(1, engine[700].as_ptr())); }));
    race("PRVM_SetEngineString, 30 known", 1500, |s| engine.iter().enumerate().for_each(|(i, _)| unsafe { black_box((s.setenginestring)(1, engine[i % 30].as_ptr())); }));
    for len in [8, 40, 400] {
        let t = c(&vec![b'x'; len]);
        race(&format!("PRVM_SetTempString {len}"), 1000, |s| unsafe {
            for _ in 0..1000 {
                black_box((s.settempstring)(1, t.as_ptr(), len));
            }
            (*(s.prog)(1)).tempstringsbuf.cursize = 0;
        });
    }
    race("PRVM_AllocString + PRVM_FreeString", 1000, |s| unsafe {
        for _ in 0..1000 {
            let n = (s.allocstring)(1, 24, std::ptr::null_mut());
            (s.freestring)(1, black_box(n));
        }
    });
    race("two allocated, a low slot freed", 1000, |s| unsafe {
        for _ in 0..1000 {
            (s.freestring)(1, nums[5]);
            assert_eq!((s.allocstring)(1, 24, std::ptr::null_mut()), nums[5]);
            let n = (s.allocstring)(1, 24, std::ptr::null_mut());
            (s.freestring)(1, n);
        }
    });
    let calls = |s: &Side, stage: c_int, limit: c_int| unsafe {
        let p = (s.prog)(1);
        (*p).gc = std::mem::zeroed();
        (*p).gc.stage = stage;
        let mut n = 0;
        while (*p).gc.stage == stage {
            (s.gc)(1, limit);
            n += 1;
        }
        n
    };
    for (stage, name) in [(1, "globals"), (2, "fields"), (3, "sweep")] {
        for limit in [100, 833] {
            let n = calls(&SIDES[0], stage, limit);
            assert_eq!(n, calls(&SIDES[1], stage, limit));
            race(&format!("PRVM_GarbageCollection {name}, {limit} a call"), n, |s| {
                calls(s, stage, limit);
            });
        }
    }
    let names: Vec<CString> = ["origin", "drawmask", "alpha", "think", "nosuchfield", "nextthink", "classname", "modelindex"].map(|n| c(n.as_bytes())).to_vec();
    race("PRVM_ED_FindField", names.len(), |s| names.iter().for_each(|n| unsafe { black_box((s.find)(1, 0, n.as_ptr())); }));
    race("PRVM_ED_FindFunction", names.len(), |s| names.iter().for_each(|n| unsafe { black_box((s.find)(1, 2, n.as_ptr())); }));
    let entity = c(b"\"classname\" \"func_door\"\n\"origin\" \"128 -64 32.5\"\n\"angle\" \"90\"\n\"message\" \"Hello there\"\n\"targetname\" \"t12\"\n\"unknown_key\" \"5\"\n}");
    race("PRVM_ED_ParseEdict, 6 keys", 1, |s| unsafe {
        (s.parseedict)(1, 5, entity.as_ptr(), false);
    });
    log();
    race("PRVM_ED_Write", 1, |s| unsafe {
        let mut t = null();
        black_box((s.write)(1, 9, &mut t));
    });
}
