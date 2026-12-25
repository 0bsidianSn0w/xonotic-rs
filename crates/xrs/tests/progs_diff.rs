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

mod progs_common;

use progs_common::*;
use std::ffi::{c_char, c_int, c_uint, CStr, CString};
use std::hint::black_box;
use std::ptr::null;
use std::time::Instant;
use xrs::progs::po;
use xrs::progs::types::KNOWNBASE;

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
