// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! QuakeC builtins of all programs and of the server: src/vmcmds and src/svvm against prvm_cmds.c and svvm_cmds.c. The
//! engine's source runs twice, as the original C and with the glue that calls the Rust (difftest/vmcmds.rs,
//! vmcmds_driver.c), on a small program with edicts, strings of all kinds, string buffers, files, cvars, models with
//! surfaces, and skeletons. Random calls with good and bad parameters. Compared after every call: all globals, fields,
//! private parts of edicts, tempstrings, tokens, string buffers, skeletons, stats, the profiler's count, how much memory
//! is in use, and a log of every message, error and call into the engine.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, CStr};

extern "C" {
    fn vmc_test(seed: u64, steps: c_int, only: c_int) -> c_int;
    fn vmc_bench(side: c_int, what: c_int, rounds: c_int) -> f64;
    fn vmc_failure_text() -> *const c_char;
    fn vmc_numcalls() -> c_int;
    fn vmc_count(i: c_int, n: *mut [c_int; 3]) -> *const c_char;
}

// so the linker finds the port the C glue calls
macro_rules! keep {
    ($($m:ident: $($f:ident)*;)*) => {
        #[used]
        static KEEP: [Keep; [$($(stringify!($f)),*),*].len()] = [$($(Keep(xrs::$m::$f as *const ())),*),*];
    };
}
struct Keep(#[allow(dead_code)] *const ());
unsafe impl Sync for Keep {}
keep!(
    vmcmds: xrs_vm_find xrs_vm_findfloat xrs_vm_findflags xrs_vm_findchain xrs_vm_findchainfloat xrs_vm_findchainflags xrs_vm_nextent
        xrs_vm_tokenize xrs_vm_tokenize_console xrs_vm_varstring xrs_vm_strcat xrs_vm_strlen
        xrs_vm_cvar xrs_vm_cvar_string xrs_vm_cvar_defstring xrs_vm_cvar_description xrs_vm_fgets
        xrs_vm_bufstr_get xrs_vm_bufstr_set xrs_vm_bufstr_add xrs_vm_bufstr_free xrs_vm_buf_loadfile xrs_vm_buf_cvarlist
        xrs_vm_getsurfacenumpoints xrs_vm_getsurfacepoint xrs_vm_getsurfacepointattribute xrs_vm_getsurfacenormal xrs_vm_getsurfacetexture
        xrs_vm_getsurfacenearpoint xrs_vm_getsurfaceclippedpoint xrs_vm_getsurfacenumtriangles xrs_vm_getsurfacetriangle;
    svvm: xrs_svvm_findradius xrs_svvm_findbox xrs_svvm_updatecustomstats xrs_svvm_entitymatrix xrs_svvm_gettaginfo xrs_svvm_skel_build xrs_svvm_frameforname;
    clvm: xrs_clvm_skel_get_bonerel xrs_clvm_skel_get_boneabs xrs_clvm_skel_set_bone xrs_clvm_skel_mul_bone xrs_clvm_skel_mul_bones;
);

/// the tests share the C side's globals: one at a time
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// the first difference of each seed is added to `failures`
fn run(failures: &mut Vec<String>, seeds: std::ops::Range<u64>, steps: c_int, only: c_int) {
    for seed in seeds {
        if failures.len() < 12 && unsafe { vmc_test(seed, steps, only) } != 0 {
            failures.push(format!("seed {seed}: {}", unsafe { CStr::from_ptr(vmc_failure_text()) }.to_string_lossy()));
        }
    }
}

/// everything mixed, then each builtin alone. More of it: XRS_SEEDS=10
#[test]
fn calls() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let more: u64 = std::env::var("XRS_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut failures = Vec::new();
    run(&mut failures, 0..150 * more, 500, -1);
    let n = unsafe { vmc_numcalls() };
    for i in 0..n - 1 {
        run(&mut failures, 100_000..100_000 + 6 * more, 200, i);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    for i in 0..n {
        let mut count = [0; 3];
        let name = unsafe { CStr::from_ptr(vmc_count(i, &mut count)) }.to_string_lossy();
        println!("{name:26} {:6} calls, {:5} errors, {:6} logged", count[0], count[1], count[2]);
        assert!(count[0] - count[1] > 200, "{name} was hardly tested: {count:?}");
    }
}

/// C and Rust in turn, the least time of each: `cargo test --release --features difftest --test vmcmds_diff -- --ignored --nocapture`
#[test]
#[ignore]
fn bench() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for i in 0..unsafe { vmc_numcalls() } - 1 {
        let name = unsafe { CStr::from_ptr(vmc_count(i, &mut [0; 3])) }.to_string_lossy();
        let mut best = [f64::MAX; 2];
        for _ in 0..15 {
            for side in 0..2 {
                best[side] = best[side].min(unsafe { vmc_bench(side as c_int, i, 1000) } * 1e9);
            }
        }
        println!("{name:26} C {:9.1} ns, Rust {:9.1} ns: {:.2}x", best[0], best[1], best[0] / best[1]);
    }
}
