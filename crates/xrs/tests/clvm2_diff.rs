// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The other client QuakeC builtins and those that draw: src/clvm2 against clvm_cmds.c. The original C and the Rust run
//! side by side on a small client (difftest/clvm2.rs, clvm2_driver.c) with random calls, good and bad parameters.
//! Compared after every call: a log of every message and every call into the engine with its arguments, all globals and
//! fields, temporary strings, views, fog, lights, fonts, styles, static entities, the message, how often rand() was
//! called, and now and then all of `cl` and `r_refdef`.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, CStr};

extern "C" {
    fn clvm2_test(seed: u64, steps: c_int, only: c_int) -> c_int;
    fn clvm2_bench(side: c_int, n: c_int, most: c_int, rounds: c_int) -> f64;
    fn clvm2_failure_text() -> *const c_char;
    fn clvm2_numcalls() -> c_int;
    fn clvm2_count(i: c_int, n: *mut [c_int; 3]) -> *const c_char;
}

// so the linker finds the port the C's table points to
macro_rules! keep {
    ($($f:ident)*) => {
        #[used]
        static KEEP: [Keep; [$(stringify!($f)),*].len()] = [$(Keep(xrs::clvm2::$f as *const ())),*];
    };
}
struct Keep(#[allow(dead_code)] *const ());
unsafe impl Sync for Keep {}
keep!(xrs_clvm2_adddynamiclight xrs_clvm2_boxparticles xrs_clvm2_calcrefdef xrs_clvm2_checkbottom xrs_clvm2_checkpvs xrs_clvm2_clearscene
    xrs_clvm2_copyentity xrs_clvm2_drawcharacter xrs_clvm2_drawcolorcodedstring xrs_clvm2_drawfill xrs_clvm2_drawpic xrs_clvm2_drawrotpic
    xrs_clvm2_drawsetcliparea xrs_clvm2_drawstring xrs_clvm2_drawsubpic xrs_clvm2_droptofloor xrs_clvm2_findfont xrs_clvm2_getimagesize xrs_clvm2_getlight
    xrs_clvm2_getmousepos xrs_clvm2_getplayerkey xrs_clvm2_getstatf xrs_clvm2_getstati xrs_clvm2_getstats xrs_clvm2_initparticlespawner
    xrs_clvm2_lightstyle xrs_clvm2_loadfont xrs_clvm2_makestatic xrs_clvm2_makevectors xrs_clvm2_modelnameforindex xrs_clvm2_particletheme
    xrs_clvm2_particlethemefree xrs_clvm2_particlethemesave xrs_clvm2_pointcontents xrs_clvm2_pointparticles xrs_clvm2_pointsound xrs_clvm2_precache_model
    xrs_clvm2_precache_pic xrs_clvm2_project xrs_clvm2_readangle xrs_clvm2_readbyte xrs_clvm2_readchar xrs_clvm2_readcoord xrs_clvm2_readfloat
    xrs_clvm2_readlong xrs_clvm2_readpicture xrs_clvm2_readshort xrs_clvm2_readstring xrs_clvm2_recalcview xrs_clvm2_renderscene xrs_clvm2_resetparticle
    xrs_clvm2_runplayerphysics xrs_clvm2_setlistener xrs_clvm2_setmodel xrs_clvm2_setmodelindex xrs_clvm2_setorigin xrs_clvm2_setsize xrs_clvm2_setview
    xrs_clvm2_sound xrs_clvm2_spawnparticle xrs_clvm2_spawnparticledelayed xrs_clvm2_stringwidth xrs_clvm2_te_beam xrs_clvm2_te_blood
    xrs_clvm2_te_bloodshower xrs_clvm2_te_customflash xrs_clvm2_te_explosion xrs_clvm2_te_explosion2 xrs_clvm2_te_explosionquad xrs_clvm2_te_explosionrgb
    xrs_clvm2_te_flamejet xrs_clvm2_te_gunshot xrs_clvm2_te_gunshotquad xrs_clvm2_te_knightspike xrs_clvm2_te_lavasplash xrs_clvm2_te_lightning1
    xrs_clvm2_te_lightning2 xrs_clvm2_te_lightning3 xrs_clvm2_te_plasmaburn xrs_clvm2_te_smallflash xrs_clvm2_te_spark xrs_clvm2_te_spike
    xrs_clvm2_te_spikequad xrs_clvm2_te_superspike xrs_clvm2_te_superspikequad xrs_clvm2_te_tarexplosion xrs_clvm2_te_teleport xrs_clvm2_te_wizspike
    xrs_clvm2_tracebox xrs_clvm2_traceline xrs_clvm2_tracetoss xrs_clvm2_trailparticles xrs_clvm2_unproject xrs_clvm2_walkmove);

/// the tests share the C side's globals: one at a time
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn name(i: c_int, count: &mut [c_int; 3]) -> String {
    unsafe { CStr::from_ptr(clvm2_count(i, count)) }.to_string_lossy().into_owned()
}

/// the first difference of each seed is added to `failures`
fn run(failures: &mut Vec<String>, seeds: std::ops::Range<u64>, steps: c_int, only: c_int) {
    for seed in seeds {
        if failures.len() < 12 && unsafe { clvm2_test(seed, steps, only) } != 0 {
            failures.push(format!("seed {seed}: {}", unsafe { CStr::from_ptr(clvm2_failure_text()) }.to_string_lossy()));
        }
    }
}

/// everything mixed, then each builtin alone
#[test]
fn calls() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut failures = Vec::new();
    run(&mut failures, 0..400, 600, -1);
    let n = unsafe { clvm2_numcalls() };
    for i in 0..n - 1 {
        run(&mut failures, 1000..1026, 200, i);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    for i in 0..n {
        let mut count = [0; 3];
        let name = name(i, &mut count);
        println!("{name:30} {:6} calls, {:5} errors, {:6} logged", count[0], count[1], count[2]);
        assert!(count[0] - count[1] > 200, "{name} was hardly tested: {count:?}");
    }
}

/// C and Rust in turn, the least time of each: `cargo test --release --features difftest --test clvm2_diff -- --ignored --nocapture`
#[test]
#[ignore]
fn bench() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for i in 0..unsafe { clvm2_numcalls() } - 1 {
        for most in 0..2 {
            let mut best = [f64::MAX; 2];
            for _ in 0..25 {
                for side in 0..2 {
                    best[side as usize] = best[side as usize].min(unsafe { clvm2_bench(side, i, most, 4000) } * 1e9);
                }
            }
            let parms = if most == 1 { "most" } else { "least" };
            println!("{:30} {parms:5} parameters: C {:8.1} ns, Rust {:8.1} ns: {:.2}x", name(i, &mut [0; 3]), best[0], best[1], best[0] / best[1]);
        }
    }
}
