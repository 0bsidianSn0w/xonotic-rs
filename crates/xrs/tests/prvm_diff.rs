// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The QuakeC VM around the interpreter: prvm/*.rs with the wrappers of prvm_edict.c and prvm_exec.c against the
//! original files. Entities and their reuse, maps, console commands, break- and watchpoints, line numbers, the leak
//! test, and random functions run by the interpreter (the same C in both builds) with everything that prints about them.
#![cfg(feature = "difftest")]

mod progs_common;

use progs_common::*;
use std::ffi::{c_int, CStr, CString};
use std::ptr::null;
use std::time::Instant;

fn command(what: &str, args: &[&str]) -> bool {
    let words: Vec<CString> = args.iter().map(|a| c(a.as_bytes())).collect();
    let argv: Vec<S> = words.iter().map(|w| w.as_ptr()).collect();
    let line = c(args[1..].join(" ").as_bytes());
    let ok = both(&format!("{what} {args:?}"), |s| unsafe { (s.command)(argv.len() as c_int, argv.as_ptr(), if argv.len() > 1 { line.as_ptr() } else { null() }) });
    for s in &SIDES {
        // a command that failed may have left the VM where it was
        for w in 0..3 {
            unsafe { (s.restart)(w) };
        }
    }
    ok
}
const PROGRAMS: [&str; 3] = ["server", "client", "menu"];

fn load_file(what: &str, w: c_int, f: &File, leaktest: bool) -> bool {
    for s in &SIDES {
        unsafe { (s.clearcvars)() };
    }
    load(what, w, &f.build(), true, leaktest)
}
/// a program with random contents
fn random_program(r: &mut Rng, w: c_int, leaktest: bool) {
    settings(Settings::default());
    while !load_file("random", w, &random_file(r, 6, 0), leaktest) {}
}

/// entities made and removed while time goes on, up to their limit
#[test]
fn entities() {
    let _l = lock();
    let mut r = Rng(21);
    let (mut reused, mut full, mut early) = (0, 0, 0);
    for round in 0..400 {
        let w = r.n(3) as c_int;
        let mut time = r.pick(&[0.0, 1.0, 50.0]);
        for s in &SIDES {
            unsafe { (s.time)(time) };
        }
        let leaktest = r.one_in(4);
        random_program(&mut r, w, leaktest);
        configure(Config { neverinsameframe: r.n(2) as c_int, startuptime: r.pick(&[0.0, 2.0, -1.0]), seed: r.n(2) as u32, ..Default::default() });
        let growing = r.pick(&[2, 3, 8, 1000]);
        for step in 0..300 {
            let what = format!("round {round} step {step}");
            let num = unsafe { (*(SIDES[0].prog)(w)).num_edicts } as usize;
            match r.n(12) {
                n @ 0..=9 if n < 5 && !r.one_in(growing) || n > 4 && growing == 1000 && step < 200 => {
                    let e = both(&what, |s| unsafe { (s.alloc)(w) });
                    reused += (e >= 0 && (e as usize) < num) as usize;
                    full += (e < 0) as usize;
                }
                // the world and the clients too
                0..=7 => {
                    let e = r.n(num) as c_int;
                    both(&what, |s| unsafe { (s.free)(w, e) });
                }
                8 => {
                    let e = r.n(num) as c_int;
                    if both(&what, |s| unsafe { (s.canalloc)(w, e) }) {
                        early += 1;
                    }
                }
                9 => both(&what, |s| unsafe { (s.shrink)(w) }),
                10 => {
                    // ClearEdict brings an entity back, and an empty text frees one
                    let e = r.n(num) as c_int;
                    if r.one_in(2) {
                        both(&what, |s| unsafe { (s.clear)(w, e) });
                    } else {
                        both(&what, |s| unsafe { (s.parseedict)(w, e, c"}".as_ptr(), false) });
                    }
                }
                _ => {
                    time += r.pick(&[0.0, 0.01, 0.1, 0.5, 1.0, 3.0]);
                    for s in &SIDES {
                        unsafe { (s.time)(time) };
                    }
                }
            }
            if step % 20 == 0 {
                same_state(&what, w);
            }
        }
        same_state("end", w);
    }
    assert!(reused > 5000 && full > 100 && early > 500, "{reused} reused, {full} times full, {early} reusable");
}

fn random_map(r: &mut Rng) -> String {
    let mut t = String::new();
    for _ in 0..r.n(12) {
        t += "{\n";
        if !r.one_in(8) {
            t += &format!("\"classname\" \"{}\"\n", r.pick(&["door", "wall", "", "name_7", "name_9", "x_3"]));
        }
        for _ in 0..r.n(4) {
            t += &format!("\"{}\" \"{}\"\n", r.pick(&["origin", "angle", "message", "name_3", "solid", "nothing"]), r.pick(&["1", "1 2 3", "a\\nb", ""]));
        }
        t += "}\n";
    }
    t + r.pick(&["", "", "", "", "x", "{", "{ \"origin\" }"])
}

/// maps, with programs that have some of the functions the engine calls, and functions that remove entities
#[test]
fn maps() {
    let _l = lock();
    let mut r = Rng(22);
    let mut called = 0;
    for round in 0..1500 {
        let w = r.n(3) as c_int;
        for s in &SIDES {
            unsafe { (s.time)(5.0 + round as f64) };
        }
        random_program(&mut r, w, false);
        configure(Config { developer: r.n(2) as c_int, seed: r.n(3) as u32 * 77, startuptime: r.pick(&[0.0, 2.0]), ..Default::default() });
        for part in 0..3 {
            let t = c(random_map(&mut r).as_bytes());
            let what = format!("round {round} part {part} {t:?}");
            let world = r.one_in(2);
            both(&what, |s| unsafe {
                (*(s.prog)(w)).loadintoworld = world;
                (s.loadfromfile)(w, t.as_ptr());
                called += ((*(s.prog)(w)).funcoffsets.SV_OnEntityPreSpawnFunction != 0) as usize;
            });
            same_state(&what, w);
        }
    }
    assert!(called > 100, "{called}");
}

const COMMANDS: [&str; 20] = [
    "prvm_edict", "prvm_edicts", "prvm_edictcount", "prvm_profile", "prvm_childprofile", "prvm_callprofile", "prvm_fields", "prvm_globals", "prvm_global", "prvm_globalset", "prvm_edictset",
    "prvm_edictget", "prvm_globalget", "prvm_printfunction", "cl_cmd", "menu_cmd", "sv_cmd", "prvm_breakpoint", "prvm_globalwatchpoint", "prvm_edictwatchpoint",
];

fn random_command(r: &mut Rng, what: &str) -> bool {
    let name = |r: &mut Rng| match r.n(3) {
        0 => r.pick(NAMES).to_string(),
        1 => format!("name_{}", r.n(50)),
        _ => r.pick(&["", "*", "name_*", "*_1?", "O*", "nothing", "f3", "f5", "12", "0"]).to_string(),
    };
    let command_name = r.pick(&COMMANDS);
    let mut args = vec![command_name.to_string()];
    for i in 0..r.pick(&[0, 1, 1, 2, 2, 2, 3, 3, 4, 5]) {
        args.push(match i {
            0 if !r.one_in(12) => r.pick(&PROGRAMS).to_string(),
            1 if command_name.starts_with("prvm_edict") && !r.one_in(8) => format!("{}", r.n(45) as i32 - 1),
            2 | 3 if r.one_in(2) => r.pick(&["v1", "v3", "new", "7", "1 2 3", "text"]).to_string(),
            _ => name(r),
        });
    }
    command(what, &args.iter().map(|a| a.as_str()).collect::<Vec<_>>())
}

#[test]
fn commands() {
    let _l = lock();
    let mut r = Rng(23);
    let mut failed = 0;
    for round in 0..500 {
        for w in 0..3 {
            random_program(&mut r, w, false);
            let map = c(random_map(&mut r).as_bytes());
            configure(Config::default());
            both("map", |s| unsafe { (s.loadfromfile)(w, map.as_ptr()) });
        }
        new_cvars();
        let loaded = !r.one_in(6);
        for s in &SIDES {
            unsafe { (*(s.prog)(1)).loaded = loaded };
        }
        configure(Config { coverage: r.pick(&[0, 0, 0, 1, 4]), timeprofiling: r.n(2) as c_int, statementprofiling: r.n(2) as c_int, seed: 5, ..Default::default() });
        for step in 0..60 {
            failed += !random_command(&mut r, &format!("round {round} step {step}")) as usize;
        }
        for s in &SIDES {
            unsafe { (*(s.prog)(1)).loaded = true };
        }
        both("cvars", |s| unsafe { (s.printcvars)() });
        (0..3).for_each(|w| same_state("commands", w));
        // later programs start without break- and watchpoints
        for p in PROGRAMS {
            for name in ["prvm_breakpoint", "prvm_globalwatchpoint", "prvm_edictwatchpoint"] {
                command("clear", &[name, p]);
            }
        }
    }
    assert!(failed > 50, "{failed}");
}

/// long names and many fields: the tables are printed in parts and names cut
#[test]
fn long_tables() {
    let _l = lock();
    let mut r = Rng(24);
    settings(Settings::default());
    configure(Config::default());
    for round in 0..60 {
        let mut f = random_file(&mut r, 6, 0);
        f.entityfields = 700;
        for i in 0..500 {
            let name = format!("{}{}", r.pick(&["n", "", "_"]), "long".repeat(r.pick(&[0, 1, 5, 6, 63, 64, 65, 100])));
            let name = f.text((name + r.pick(&["", "_x", "_q", "z"])).as_bytes());
            f.fielddefs.push((r.pick(&[1, 2, 3, 4, 5, 6, 0]), i, name));
        }
        let text = f.text("value ".repeat(r.pick(&[1, 42, 43, 60, 3000])).as_bytes());
        if !load_file("long", 0, &f, false) {
            continue;
        }
        for s in &SIDES {
            let p = unsafe { &*(s.prog)(0) };
            let mut r = Rng(round);
            for _ in 0..3000 {
                let (e, w) = (r.n(6), r.n(500));
                let v = if r.one_in(2) { text } else { r.n(9) as i32 };
                unsafe { *(*p.edicts.add(e)).fields.ip.add(w) = v };
            }
        }
        command("fields", &["prvm_fields", "server"]);
        for e in ["0", "1", "5"] {
            command("edict", &["prvm_edict", "server", e]);
            command("edict", &["prvm_edict", "server", e, "nlong*"]);
        }
    }
}

// ---- functions that run ----

const COUNTER: i32 = 28;
const ONE: i32 = 29;
const FUNCTIONS: i32 = 31;
const VARS: i32 = 80;
const NUMVARS: usize = 120;
const NUMFUNCTIONS: usize = 24;

/// Functions that call each other and builtins. Each stops early once the counter is at 0, so every run ends.
fn runnable(r: &mut Rng) -> File {
    let mut f = random_file(r, 7, i32::from_le_bytes(*b"1FTE") ^ i32::from_le_bytes(*b"32B "));
    f.statements.clear();
    f.functions.truncate(1);
    f.globals = vec![0; VARS as usize + NUMVARS + 8];
    f.globaldefs.clear();
    for (name, ofs, ty) in [("counter", COUNTER, 2), ("self", 30, 4), ("time", ONE, 2), ("var_a", VARS, 3), ("var_b", VARS + 9, 2), ("fn", FUNCTIONS + 3, 6)] {
        let name = f.text(name.as_bytes());
        f.globaldefs.push((ty, ofs as u32, name));
    }
    f.globals[ONE as usize] = 1f32.to_bits() as i32;
    for i in 0..NUMFUNCTIONS {
        // some calls go nowhere
        f.globals[FUNCTIONS as usize + i] = if r.one_in(300) { r.pick(&[0, -1, 1000]) } else { 1 + i as i32 };
    }
    for i in 0..NUMVARS + 8 {
        f.globals[VARS as usize + i] = (r.n(200) as f32 * 0.5 - 20.0).to_bits() as i32;
    }
    let file = f.text(b"file.qc");
    // DONE, as the first of a real program
    f.statements.push((0, [0; 3]));
    for i in 0..NUMFUNCTIONS {
        let name = f.text(format!("f{}", i + 1).as_bytes());
        let sizes: [u8; 8] = std::array::from_fn(|_| r.pick(&[1, 1, 3, 3, 0, 2]));
        let numparms = r.n(9) as i32;
        if i >= NUMFUNCTIONS - 11 {
            let builtin = [1, 1, 1, 2, 3, 6, 7, 8, 10, if r.one_in(5) { 5 } else { 10 }, if r.one_in(5) { r.pick(&[4, 9, 50]) } else { 10 }][i + 11 - NUMFUNCTIONS];
            f.functions.push(([-builtin, 0, 0, 0, name, file, numparms], sizes));
            continue;
        }
        let parms: i32 = sizes[..numparms as usize].iter().map(|&s| s as i32).sum();
        let locals = parms.max(r.pick(&[0, 1, 2, 3, 4, 5, 7, 8, 9, 15, 40]));
        // locals may lie on those of other functions, and on the parameters
        let start = if locals <= 24 && r.one_in(8) { 1 + r.n(28 - locals as usize) as i32 } else { VARS + r.n(NUMVARS - locals as usize) as i32 };
        let locals = if r.one_in(10) { parms.min(2) } else { locals };
        f.functions.push(([f.statements.len() as i32, start, locals, 0, name, file, numparms], sizes));
        let var = |r: &mut Rng| if r.one_in(4) { 1 + r.n(25) as i32 } else { VARS + r.n(NUMVARS) as i32 };
        let first = f.statements.len();
        f.statements.push((50, [COUNTER, 0, 0])); // to the end
        f.statements.push((8, [COUNTER, ONE, COUNTER]));
        for _ in 0..3 + r.n(12) {
            match r.n(8) {
                0 | 1 => f.statements.push((1 + r.n(9) as u32, [var(r), var(r), var(r)])),
                2 => f.statements.push((31, [var(r), 4 + r.n(24) as i32, 0])),
                3 => f.statements.push((32, [var(r), 4 + 3 * r.n(8) as i32, 0])),
                4 => f.statements.push((49 + r.n(2) as u32, [var(r), 1 + r.n(3) as i32, 0])),
                5 => f.statements.push((61, [1 + r.n(2) as i32, 0, 0])),
                _ => {
                    f.statements.push((51 + r.n(9) as u32, [FUNCTIONS + r.n(NUMFUNCTIONS) as i32, 0, 0]));
                    f.statements.push((32, [1, var(r), 0]));
                }
            }
        }
        // jumps may go this far
        for _ in 0..4 {
            f.statements.push((43, [var(r), 0, 0]));
        }
        let end = f.statements.len() - 1;
        f.statements[first].1[1] = (end - first) as i32;
    }
    f
}

fn line_file(r: &mut Rng, f: &File) -> Vec<u8> {
    let n = f.statements.len();
    let mut d = b"LNOF".to_vec();
    for v in [1, f.globaldefs.len(), f.globals.len(), f.fielddefs.len(), n] {
        d.extend((v as i32).to_le_bytes());
    }
    let more = r.pick(&[n, 2 * n, 2 * n + 1, 2 * n + 9]);
    (0..more).for_each(|i| d.extend((i as i32 * 3 + 100).to_le_bytes()));
    match r.n(8) {
        0 => d.truncate(r.n(d.len())),
        1 => d[r.n(24)] ^= 1,
        _ => {}
    }
    d
}

/// sets the counter in both builds; returns whether the run ended without an error
fn run(what: &str, w: c_int, f: c_int, count: usize) -> bool {
    both(what, |s| unsafe {
        *(*(s.prog)(w)).globals.fp.add(COUNTER as usize) = count as f32;
        (s.execute)(w, f)
    })
}

#[test]
fn running() {
    let _l = lock();
    let mut r = Rng(25);
    let (mut done, mut failed, mut lines) = (0, 0, 0);
    for round in 0..1200 {
        let w = r.n(3) as c_int;
        settings(Settings::default());
        let f = runnable(&mut r);
        let lno = line_file(&mut r, &f);
        let mut config = Config { lno: if r.one_in(3) { null() } else { lno.as_ptr() }, lnosize: lno.len() as i64, ..Default::default() };
        configure(config);
        let what = format!("round {round}");
        assert!(load_file(&what, w, &f, r.one_in(6)), "{what}");
        both(&what, |s| unsafe {
            let p = &*(s.prog)(w);
            let numbers = |n: *const c_int| (0..if n.is_null() { 0 } else { p.numstatements as usize }).map(|i| *n.add(i)).collect::<Vec<_>>();
            lines += !p.statement_linenums.is_null() as usize;
            (numbers(p.statement_linenums), numbers(p.statement_columnnums))
        });
        let slow = r.one_in(5);
        config = Config { interpret: 1, errordump: r.n(2) as c_int, breakpointdump: r.n(2) as c_int, coverage: r.pick(&[0, 0, 0, 1, 2, 4, 7]), timeprofiling: r.n(2) as c_int, statementprofiling: r.n(2) as c_int, traceqc: (slow && r.one_in(6)) as c_int, ..config };
        configure(config);
        if slow {
            let function = format!("f{}", 1 + r.n(13));
            command(&what, &["prvm_breakpoint", PROGRAMS[w as usize], r.pick(&["1", "20", &function, "f22"])]);
            command(&what, &["prvm_globalwatchpoint", PROGRAMS[w as usize], r.pick(&["var_a", "var_b", "counter"])]);
            command(&what, &["prvm_edictwatchpoint", PROGRAMS[w as usize], r.pick(&["1", "30", "300"]), r.pick(&["origin", "name_3", "think"])]);
        }
        for step in 0..4 {
            // (not a builtin: the interpreter, in both, would read statements from before the first)
            let function = r.pick(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 13, 0, 90]);
            let count = r.pick(&[5, 40, if slow { 10 } else { 4000 }]);
            let what = format!("{what} step {step} f{function} {count}");
            if run(&what, w, function, count) {
                done += 1;
            } else {
                failed += 1;
                let size = r.pick(&[1, 5, 12, 30, 100, 448, 4000]);
                both(&what, |s| unsafe {
                    let mut b = vec![0i8 as std::ffi::c_char; size];
                    (s.shorttrace)(w, b.as_mut_ptr(), size);
                    CStr::from_ptr(b.as_ptr()).to_bytes().to_vec()
                });
                if r.one_in(2) {
                    both(&what, |s| unsafe { (s.crash)() });
                    break;
                }
                for s in &SIDES {
                    unsafe { (s.restart)(w) };
                }
            }
            same_state(&what, w);
            if r.one_in(3) {
                let name = PROGRAMS[w as usize];
                let function = format!("f{}", 1 + r.n(25));
                command(&what, &[r.pick(&["prvm_profile", "prvm_childprofile", "prvm_callprofile"]), name]);
                command(&what, &["prvm_profile", name, "3"]);
                command(&what, &["prvm_printfunction", name, &function]);
            }
        }
        for name in ["prvm_breakpoint", "prvm_globalwatchpoint", "prvm_edictwatchpoint"] {
            for p in PROGRAMS {
                command("clear", &[name, p]);
            }
        }
    }
    assert!(done > 1500 && failed > 300 && lines > 400, "{done} done, {failed} failed, {lines} with line numbers");
    // no program at all
    both("no program", |s| unsafe {
        let mut b = [1 as std::ffi::c_char; 8];
        (s.shorttrace)(-1, b.as_mut_ptr(), 8);
        b[..7].to_vec()
    });
}

/// the last program goes on until its calls or locals have no more room
#[test]
fn overflows() {
    let _l = lock();
    let mut r = Rng(26);
    let mut errors = [0; 2];
    settings(Settings::default());
    for round in 0..60 {
        let mut f = runnable(&mut r);
        // f1 calls itself
        let first = f.functions[1].0[0] as usize;
        let locals = r.pick(&[0, 3, 15, 16, 17, 40]);
        f.functions[1].0[1] = VARS;
        f.functions[1].0[2] = locals;
        f.functions[1].0[6] = 0;
        f.statements[first] = (51, [FUNCTIONS, 0, 0]);
        f.globals[FUNCTIONS as usize] = 1;
        configure(Config { interpret: 1, ..Default::default() });
        assert!(load_file("overflow", 0, &f, false));
        let what = format!("round {round} locals {locals}");
        assert!(!run(&what, 0, 1, 1));
        same_state(&what, 0);
        errors[(locals > 16) as usize] += 1;
        unsafe {
            let (a, b) = (&*(SIDES[0].prog)(0), &*(SIDES[1].prog)(0));
            assert!(a.localstack[..] == b.localstack[..], "{what}");
        }
    }
    assert!(errors.iter().all(|&n| n > 5), "{errors:?}");
}

#[test]
fn leaks() {
    let _l = lock();
    let mut r = Rng(27);
    let mut origins = 0;
    for round in 0..300 {
        let w = r.n(3) as c_int;
        for s in &SIDES {
            unsafe { (s.time)(round as f64) };
        }
        settings(Settings { flags: [0, 0, 0, 0, r.one_in(2) as c_int], ..Default::default() });
        let f = runnable(&mut r);
        configure(Config { interpret: 1, ignore_classnames: r.pick(&[c"".as_ptr(), c"door wall".as_ptr(), c"value".as_ptr()]), ..Default::default() });
        assert!(load_file("leaks", w, &f, true));
        for s in &SIDES {
            unsafe { (s.time)(round as f64 + 0.5) };
        }
        let what = format!("round {round}");
        for function in 1..6 {
            run(&what, w, function, 30);
            for s in &SIDES {
                unsafe { (s.restart)(w) };
            }
        }
        // some entities do something
        for i in 0..40 {
            let (e, word) = (r.n(30), r.n(f.entityfields as usize));
            let value = if i < r.n(40) { r.pick(&[0, 1, 9]) } else { 1.5f32.to_bits() as i32 };
            for s in &SIDES {
                unsafe { *(*(*(s.prog)(w)).edicts.add(e)).fields.ip.add(word) = value };
            }
            origins += unsafe { !(*(*(*(SIDES[0].prog)(w)).edicts.add(e)).priv_.required).allocation_origin.is_null() } as usize;
        }
        let bits = if r.one_in(3) { 0 } else { r.u() };
        both(&what, |s| unsafe {
            (s.leaks)(w, bits);
            (s.leaktest)(w);
            (s.leaks)(w, 0);
        });
        same_state(&what, w);
    }
    assert!(origins > 300, "{origins}");
}

#[test]
fn global_strings() {
    let _l = lock();
    let mut r = Rng(28);
    for _ in 0..200 {
        random_program(&mut r, 0, false);
        let n = unsafe { (*(SIDES[0].prog)(0)).numglobals } as usize;
        for _ in 0..50 {
            let (ofs, contents, size) = (r.n(n) as c_int, r.one_in(2), r.pick(&[1, 9, 40, 2000]));
            both(&format!("global {ofs}"), |s| unsafe {
                let mut b = vec![0 as std::ffi::c_char; size];
                (s.globalstring)(0, ofs, contents, b.as_mut_ptr(), size);
                CStr::from_ptr(b.as_ptr()).to_bytes().to_vec()
            });
        }
    }
}

// ---- speed ----

fn race(what: &str, per: usize, mut f: impl FnMut(&Side)) {
    let mut best = [f64::MAX; 2];
    for _ in 0..40 {
        for (s, best) in SIDES.iter().zip(&mut best) {
            let t = Instant::now();
            f(s);
            *best = best.min(t.elapsed().as_secs_f64());
        }
    }
    let [c, r] = best.map(|t| t * 1e9 / per as f64);
    println!("{what:40} C {c:9.2} ns  Rust {r:9.2} ns  {:.2}x", c / r);
}

/// cargo test --release -p xrs --features difftest --test prvm_diff -- --ignored --nocapture
#[test]
#[ignore]
fn bench() {
    let _l = lock();
    let mut r = Rng(30);
    settings(Settings::default());
    configure(Config { interpret: 1, ..Default::default() });
    for (locals, numparms, size) in [(0, 0, 1), (2, 2, 1), (4, 2, 1), (6, 2, 3), (12, 4, 3), (40, 8, 3)] {
        let mut f = runnable(&mut r);
        // f1 calls f2 100 times, which returns
        let at = f.statements.len() as i32;
        f.statements.extend([(52, [FUNCTIONS + 1, 0, 0]); 100]);
        f.statements.extend([(43, [VARS, 0, 0]); 2]);
        f.functions[1].0 = [at, VARS, 0, 0, 0, 0, 0];
        f.functions[2].0 = [at + 101, VARS, locals, 0, 0, 0, numparms];
        f.functions[2].1 = [size; 8];
        f.globals[FUNCTIONS as usize + 1] = 2;
        assert!(load_file("bench", 0, &f, false));
        race(&format!("call, {locals} locals, {numparms} parameters of {size}"), 100_000, |s| unsafe { (s.benchcalls)(0, 1, 1000) });
    }
    for used in [40, 1000] {
        let f = runnable(&mut r);
        for s in &SIDES {
            unsafe {
                (s.time)(10.0);
                (s.reset)(0, false, 40, 2000, 2);
                let d = f.build();
                assert!((s.load)(0, d.as_ptr(), d.len(), 0, null(), 0, null()));
                (0..used).for_each(|_| assert!((s.alloc)(0) > 0));
            }
        }
        race(&format!("entity made and removed, {used} in use"), 1000, |s| unsafe { (s.benchedicts)(0, 1000) });
    }
    for s in &SIDES {
        unsafe { (s.time)(10.0) };
    }
    random_program(&mut r, 0, false);
    let map = c("{\n\"classname\" \"door\"\n\"origin\" \"1 2 3\"\n\"message\" \"text\"\n}\n".repeat(30).as_bytes());
    configure(Config { startuptime: 1e9, ..Default::default() });
    race("entity of a map", 30, |s| unsafe { (s.loadfromfile)(0, map.as_ptr()) });
    log();
}
