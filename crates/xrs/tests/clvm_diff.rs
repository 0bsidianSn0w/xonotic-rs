// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Client QuakeC builtins and CSQC entities: src/clvm against clvm_cmds.c and csprogs.c. The engine's source runs twice,
//! as the original C and with the glue that calls the Rust (difftest/clvm.rs, clvm_driver.c), on a small client with
//! models, skeletons, and edicts attached to each other. Random calls with good and bad parameters; think and predraw
//! functions free, change and spawn edicts, move the fields, draw entities and fail. Compared after every call: all
//! globals, fields, private parts of edicts, render entities, scene, view, fog, meshes, themes and skeletons, a log of
//! every message and call into the engine, now and then all of `cl`.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, CStr};

extern "C" {
    fn clvm_test(seed: u64, steps: c_int, only: c_int) -> c_int;
    fn clvm_bench(side: c_int, what: c_int, rounds: c_int) -> f64;
    fn clvm_failure_text() -> *const c_char;
    fn clvm_numcalls() -> c_int;
    fn clvm_count(i: c_int, n: *mut [c_int; 3]) -> *const c_char;
}

// so the linker finds the port the C glue calls
macro_rules! keep {
    ($($f:ident)*) => {
        #[used]
        static KEEP: [Keep; [$(stringify!($f)),*].len()] = [$(Keep(xrs::clvm::$f as *const ())),*];
    };
}
struct Keep(#[allow(dead_code)] *const ());
unsafe impl Sync for Keep {}
keep!(xrs_clvm_addentities xrs_clvm_addentity xrs_clvm_setview xrs_clvm_unproject xrs_clvm_project xrs_clvm_polygonbegin xrs_clvm_polygonvertex xrs_clvm_polygonend
    xrs_clvm_findradius xrs_clvm_findbox xrs_clvm_getstatf xrs_clvm_getstati xrs_clvm_getstats xrs_clvm_getinputstate xrs_clvm_getentity xrs_clvm_setattachment
    xrs_clvm_gettagindex xrs_clvm_gettaginfo xrs_clvm_tagmatrix xrs_clvm_entitymatrix xrs_clvm_pitchsign xrs_clvm_initparticlespawner xrs_clvm_resetparticle
    xrs_clvm_particletheme xrs_clvm_particlethemesave xrs_clvm_particlethemefree xrs_clvm_spawnparticle xrs_clvm_delayedparticle xrs_clvm_skel_build
    xrs_clvm_skel_get_numbones xrs_clvm_skel_get_bonename xrs_clvm_skel_get_boneparent xrs_clvm_skel_find_bone xrs_clvm_skel_get_bonerel xrs_clvm_skel_get_boneabs
    xrs_clvm_skel_set_bone xrs_clvm_skel_mul_bone xrs_clvm_skel_mul_bones xrs_clvm_skel_copybones xrs_clvm_frameforname xrs_clvm_frameduration
    xrs_csqc_readentities xrs_csqc_setglobals);

/// the tests share the C side's globals: one at a time
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// the first difference of each seed is added to `failures`
fn run(failures: &mut Vec<String>, seeds: std::ops::Range<u64>, steps: c_int, only: c_int) {
    for seed in seeds {
        if failures.len() < 12 && unsafe { clvm_test(seed, steps, only) } != 0 {
            failures.push(format!("seed {seed}: {}", unsafe { CStr::from_ptr(clvm_failure_text()) }.to_string_lossy()));
        }
    }
}

/// everything mixed, then each builtin alone
#[test]
fn calls() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut failures = Vec::new();
    run(&mut failures, 0..150, 400, -1);
    let n = unsafe { clvm_numcalls() };
    for i in 0..n - 1 {
        run(&mut failures, 1000..1006, 200, i);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    for i in 0..n {
        let mut count = [0; 3];
        let name = unsafe { CStr::from_ptr(clvm_count(i, &mut count)) }.to_string_lossy();
        println!("{name:22} {:6} calls, {:5} errors, {:6} logged", count[0], count[1], count[2]);
        assert!(count[0] - count[1] > 200, "{name} was hardly tested: {count:?}");
    }
}

/// C and Rust in turn, the least time of each: `cargo test --release --features difftest --test clvm_diff -- --ignored --nocapture`
#[test]
#[ignore]
fn bench() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let what = [
        ("addentities, 1000 edicts, 24 drawn", 50), ("addentities, 1000 edicts, 249 drawn", 10), ("addentity", 2000), ("gettaginfo", 2000), ("setproperty", 20000), ("R_PolygonVertex", 20000), ("particle", 10000),
        ("findradius", 200), ("getstati", 20000), ("skel_get_boneabs", 10000),
    ];
    for (i, (name, rounds)) in what.into_iter().enumerate() {
        let mut best = [f64::MAX; 2];
        for _ in 0..15 {
            for side in 0..2 {
                best[side] = best[side].min(unsafe { clvm_bench(side as c_int, i as c_int, rounds) } * 1e9);
            }
        }
        println!("{name:38} C {:9.1} ns, Rust {:9.1} ns: {:.2}x", best[0], best[1], best[0] / best[1]);
    }
}
