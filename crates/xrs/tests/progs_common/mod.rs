// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What the tests of the QuakeC VM share: the drivers of both builds (progs_harness.c, prvm_harness.c), the comparison
//! of results, output and program state, and made-up programs.
#![allow(dead_code)]

use std::ffi::{c_char, c_int, c_long, c_uint, c_void, CStr, CString};
use std::ptr::null;
use std::sync::{Mutex, MutexGuard};
use xrs::progs::types::Prog;
use xrs::progs::load::Required;

macro_rules! api {
    ($($field:ident $c:ident $r:ident ($($a:ident: $t:ty),*) $(-> $ret:ty)?;)*) => {
        extern "C" { $(pub fn $c($($a: $t),*) $(-> $ret)?; pub fn $r($($a: $t),*) $(-> $ret)?;)* }
        /// the drivers of one build (progs_harness.c)
        #[derive(Clone, Copy)]
        pub struct Side { $(pub $field: unsafe extern "C" fn($($t),*) $(-> $ret)?,)* }
        pub static SIDES: [Side; 2] = [Side { $($field: $c,)* }, Side { $($field: $r,)* }];
    };
}
pub type S = *const c_char;
/// t_config_t of prvm_harness.c
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Config {
    pub neverinsameframe: c_int,
    pub startuptime: f32,
    pub developer: c_int,
    pub coverage: c_int,
    pub statementprofiling: c_int,
    pub timeprofiling: c_int,
    pub traceqc: c_int,
    pub breakpointdump: c_int,
    pub errordump: c_int,
    /// run functions, or only print that they are called
    pub interpret: c_int,
    /// what the callbacks do by chance
    pub seed: c_uint,
    pub servertime: f64,
    pub ignore_classnames: S,
    pub lno: *const u8,
    pub lnosize: i64,
}
impl Default for Config {
    fn default() -> Self {
        Config { neverinsameframe: 1, startuptime: 2.0, developer: 0, coverage: 0, statementprofiling: 0, timeprofiling: 0, traceqc: 0, breakpointdump: 0, errordump: 0, interpret: 0, seed: 0, servertime: 3.5, ignore_classnames: c"".as_ptr(), lno: null(), lnosize: 0 }
    }
}
/// sets both builds
pub fn configure(c: Config) {
    for s in &SIDES {
        unsafe { (s.configure)(&c) };
    }
}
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
    // prvm_harness.c
    configure Cprogs_t_configure Rprogs_t_configure (c: *const Config);
    command Cprogs_t_command Rprogs_t_command (argc: c_int, argv: *const S, args: S) -> bool;
    alloc Cprogs_t_alloc Rprogs_t_alloc (w: c_int) -> c_int;
    free Cprogs_t_free Rprogs_t_free (w: c_int, e: c_int);
    clear Cprogs_t_clear Rprogs_t_clear (w: c_int, e: c_int);
    canalloc Cprogs_t_canalloc Rprogs_t_canalloc (w: c_int, e: c_int) -> bool;
    shrink Cprogs_t_shrink Rprogs_t_shrink (w: c_int);
    execute Cprogs_t_execute_function Rprogs_t_execute_function (w: c_int, f: c_int) -> bool;
    crash Cprogs_t_crash Rprogs_t_crash ();
    restart Cprogs_t_restart Rprogs_t_restart (w: c_int);
    shorttrace Cprogs_t_shorttrace Rprogs_t_shorttrace (w: c_int, b: *mut c_char, n: usize);
    globalstring Cprogs_t_globalstring Rprogs_t_globalstring (w: c_int, o: c_int, v: bool, b: *mut c_char, n: usize);
    leaks Cprogs_t_leaks Rprogs_t_leaks (w: c_int, bits: c_uint);
    benchcalls Cprogs_t_benchcalls Rprogs_t_benchcalls (w: c_int, f: c_int, n: c_int);
    benchedicts Cprogs_t_benchedicts Rprogs_t_benchedicts (w: c_int, n: c_int);
}
extern "C" {
    pub fn xrs_test_log_take(out: *mut u8, max: usize) -> usize;
    pub fn Cprogs_t_po_string(parse: c_int, out: *mut c_char, s: S, size: usize);
}

/// both builds have one set of programs and the log is shared: one test at a time
pub fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Rng(pub u64);
impl Rng {
    pub fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }
    pub fn n(&mut self, n: usize) -> usize {
        (self.u() >> 3) as usize % n
    }
    pub fn one_in(&mut self, n: usize) -> bool {
        self.n(n) == 0
    }
    pub fn pick<T: Copy>(&mut self, a: &[T]) -> T {
        a[self.n(a.len())]
    }
}

/// the console output so far
pub fn raw_log() -> String {
    let mut b = vec![0u8; 65536];
    let n = unsafe { xrs_test_log_take(b.as_mut_ptr(), b.len()) };
    // when it is full it loses lines, not always the same; `both` allows for this
    b[..n.min(FULL)].iter().map(|&c| c as char).collect()
}
pub const FULL: usize = 60000;

/// raw_log without what may differ
pub fn log() -> String {
    normal(raw_log())
}
pub fn normal(s: String) -> String {
    let mut out = String::new();
    for line in s.split_inclusive('\n') {
        let mut line = line.to_string();
        // The line number of a cut text's warning. The log cuts a message to 4095 characters, which the number moves, so
        // that end goes too. The next message is in the same line then.
        let mut from = 0;
        while let Some(i) = line[from..].find(": src string").map(|i| from + i) {
            let end = line[from..i].rfind("^3").map_or(0, |j| from + j) + 4095;
            if line.len() >= end {
                line.replace_range(i + 3900..end, "");
            }
            from = i + 1;
            if let Some(j) = line[..i].rfind(':').filter(|j| line[j + 1..i].bytes().all(|b| b.is_ascii_digit())) {
                line.replace_range(j..i, "");
                from = j + 1;
            }
        }
        // where in the source it was called
        if let Some(i) = line.find(" (called at ") {
            line.replace_range(i.., "\n");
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
pub fn both<T: PartialEq + std::fmt::Debug>(what: &str, mut f: impl FnMut(&Side) -> T) -> T {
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
    if c != r {
        let end = |s: &str| s[s.len().saturating_sub(1500)..].to_string();
        panic!("{what}: C {c:?}\nRust {r:?}\nC printed\n{}\nRust printed\n{}", end(&cl), end(&rl));
    }
    if cl != rl {
        let i = cl.lines().zip(rl.lines()).take_while(|(a, b)| a == b).count();
        let from = |s: &str| s.lines().skip(i).take(6).collect::<Vec<_>>().join("\n");
        // (a line can be long)
        let at = cl.bytes().zip(rl.bytes()).take_while(|(a, b)| a == b).count();
        let near = |s: &str| String::from_utf8_lossy(&s.as_bytes()[at.saturating_sub(60).min(s.len())..(at + 60).min(s.len())]).into_owned();
        println!("byte {at} of {} and {}: C {:?} Rust {:?}", cl.len(), rl.len(), near(&cl), near(&rl));
        panic!("{what}: line {i} of {} and {}, C printed\n{}\nRust printed\n{}", cl.lines().count(), rl.lines().count(), from(&cl), from(&rl));
    }
    c
}

pub unsafe fn bytes<'a, T>(p: *const T, n: usize) -> &'a [u8] {
    if p.is_null() || n == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(p as *const u8, n * size_of::<T>())
    }
}
pub unsafe fn string(s: S) -> Option<Vec<u8>> {
    (!s.is_null()).then(|| CStr::from_ptr(s).to_bytes().to_vec())
}
pub fn c(s: &[u8]) -> CString {
    CString::new(s).unwrap()
}

/// compares two programs
#[track_caller]
pub fn same_state(what: &str, w: c_int) {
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

pub const SECONDARY16: i32 = i32::from_le_bytes(*b"1FTE") ^ i32::from_le_bytes(*b"PROG");
pub const SECONDARY32: i32 = i32::from_le_bytes(*b"1FTE") ^ i32::from_le_bytes(*b"32B ");

/// the opcodes of pr_comp.h, by the operands they have
pub const ABC: &[(u32, u32)] = &[(1, 30), (37, 42), (62, 65), (116, 123), (126, 127), (130, 135), (138, 139), (141, 151), (153, 174), (179, 181), (183, 203), (205, 211), (216, 216), (225, 228)];
pub const AB: &[(u32, u32)] = &[(31, 36), (60, 60), (113, 113), (152, 152)];
pub const AC: &[(u32, u32)] = &[(44, 48)];
pub const A: &[(u32, u32)] = &[(0, 0), (43, 43), (51, 59)];
pub fn in_ranges(r: &[(u32, u32)], op: u32) -> bool {
    r.iter().any(|&(a, b)| (a..=b).contains(&op))
}

#[derive(Clone)]
pub struct File {
    pub version: i32,
    pub secondary: i32,
    /// the other values of the extended header
    pub extended: [i32; 7],
    pub strings: Vec<u8>,
    /// first_statement, parm_start, locals, profile, s_name, s_file, numparms
    pub functions: Vec<([i32; 7], [u8; 8])>,
    pub globaldefs: Vec<(u32, u32, i32)>,
    pub fielddefs: Vec<(u32, u32, i32)>,
    pub globals: Vec<i32>,
    pub statements: Vec<(u32, [i32; 3])>,
    pub entityfields: i32,
}

impl File {
    pub fn text(&mut self, s: &[u8]) -> i32 {
        let at = self.strings.len();
        self.strings.extend_from_slice(s);
        self.strings.push(0);
        at as i32
    }

    pub fn build(&self) -> Vec<u8> {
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
pub const NAMES: &[&str] = &["origin", "angles", "light_lev", "classname", "think", "nextthink", "targetname", "target", "self", "time", "enemy", "owner", "solid", "wad", "model", "effects", "__fullspawndata", "GameCommand", "spawnfunc_door", "door", "CSQC_UpdateView", "req_float", "req_vec", "angle", "message", "alpha", "SV_OnEntityPreSpawnFunction", "SV_OnEntityPostSpawnFunction", "SV_OnEntityNoSpawnFunction", "require_spawnfunc_prefix", "modelindex", "takedamage"];
pub const TEXTS: &[&str] = &["", "Hello", "a \"quoted\" \\ text\n", "door", "tab\tcr\r", "K%d", "\x01\x07\x08\x1f\x7f", "na\u{ef}ve"];

pub fn random_file(r: &mut Rng, version: i32, secondary: i32) -> File {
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
    // (for 1 to 3 the C reads def 3, which isn't there)
    f.globaldefs = (0..Some(r.n(120)).filter(|n| !(1..4).contains(n)).unwrap_or(4)).map(|_| def(r, numglobals, true)).collect();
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

pub const REQUIRED_FIELDS: [Required; 4] = [Required { type_: 2, name: c"req_float".as_ptr() }, Required { type_: 3, name: c"req_vec".as_ptr() }, Required { type_: 1, name: c"message".as_ptr() }, Required { type_: 4, name: c"dimension".as_ptr() }];
pub const REQUIRED_GLOBALS: [Required; 3] = [Required { type_: 3, name: c"req_vec".as_ptr() }, Required { type_: 1, name: c"req_string".as_ptr() }, Required { type_: 4, name: c"self".as_ptr() }];

/// loads a file into both, after a reset
pub fn load(what: &str, w: c_int, data: &[u8], required: bool, leaktest: bool) -> bool {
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

pub struct Settings<'a> {
    pub flags: [c_int; 5],
    pub noescapes: &'a CStr,
    pub language: &'a CStr,
    pub common: Option<&'a CStr>,
    pub own: Option<&'a CStr>,
}
impl Default for Settings<'_> {
    fn default() -> Self {
        Settings { flags: [0; 5], noescapes: c"wad", language: c"", common: None, own: None }
    }
}
pub fn settings(s: Settings) {
    let p = |f: Option<&CStr>| f.map_or(null(), |f| f.as_ptr());
    for side in &SIDES {
        let [a, b, c, d, e] = s.flags;
        unsafe { (side.settings)(a, b, c, d, e, s.noescapes.as_ptr(), s.language.as_ptr(), p(s.common), p(s.own)) };
    }
}
pub fn new_cvars() {
    for s in &SIDES {
        unsafe {
            (s.clearcvars)();
            (s.addcvar)(c"v1".as_ptr(), c"1.5 2 -3".as_ptr(), 0);
            (s.addcvar)(c"v2".as_ptr(), c"private".as_ptr(), 1 << 11);
            (s.addcvar)(c"v3".as_ptr(), c"".as_ptr(), 0);
        }
    }
}
