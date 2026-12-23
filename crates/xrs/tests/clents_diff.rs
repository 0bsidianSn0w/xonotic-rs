// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Networked entities: src/clents against com_ents*.c, cl_ents*.c, sv_ents*.c and the entity functions of cl_main.c,
//! cl_parse.c and prvm_cmds.c. The engine's source runs twice, as the original C and with the glue that calls the
//! Rust (difftest/clents.rs, clents_driver.c). A random server of up to 159 entities sends frames in every protocol,
//! some are lost, acknowledged late, truncated, damaged or replaced by random bytes, the client reads them, and
//! updates, links and draws trails of what it got. Compared after every step: every byte written, readcount and
//! badread, the databases of both ends, all of `cl` with its entities and skeletons, stats, and a log of every print
//! and call back into the engine, and the next rand().
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_void, CStr};

extern "C" {
    fn ents_test5(seed: u64, protocol: c_int, steps: c_int) -> c_int;
    fn ents_test4(seed: u64, protocol: c_int, steps: c_int) -> c_int;
    fn ents_test1(seed: u64, protocol: c_int, steps: c_int) -> c_int;
    fn ents_testnq(seed: u64, protocol: c_int, steps: c_int) -> c_int;
    fn ents_testqw(seed: u64, steps: c_int) -> c_int;
    fn ents_testcsqc(seed: u64, steps: c_int) -> c_int;
    fn ents_testblend(seed: u64, count: c_int) -> c_int;
    fn ents_bench(side: c_int, what: c_int, rounds: c_int) -> f64;
    fn ents_error_text() -> *const c_char;
    fn ents_getspace(b: *mut c_void, n: c_int) -> *mut c_void;
}

/// what the Rust calls when it writes: the engine's, with this test's Host_Error
#[no_mangle]
unsafe extern "C" fn SZ_GetSpace(b: *mut c_void, n: c_int) -> *mut c_void {
    ents_getspace(b, n)
}

// so the linker finds the port the C glue calls
macro_rules! keep {
    ($($f:ident)*) => {
        #[used]
        static KEEP: [Keep; [$(stringify!($f)),*].len()] = [$(Keep(xrs::clents::$f as *const ())),*];
    };
}
struct Keep(#[allow(dead_code)] *const ());
unsafe impl Sync for Keep {}
keep!(xrs_entframe_ack xrs_entframe_fetch xrs_entframe_read xrs_entframe_write xrs_entframe4_reset xrs_entframe4_ack xrs_entframe4_read xrs_entframe4_write
    xrs_entframe5_read xrs_entframe5_write xrs_entframe5_lost xrs_entframe5_ack xrs_entcsqc_lost xrs_entcsqc_write xrs_entquake_read xrs_entquake_dead
    xrs_entquake_write xrs_entqw_player xrs_entqw_read xrs_frameblend xrs_ent_update_render xrs_ent_update_network xrs_ent_link xrs_ent_trail
    xrs_ent_light_matrix xrs_cl_lerp_point xrs_cl_lerp_player xrs_cl_viewmodel_state);

/// the tests share the C side's globals and rand(): one at a time
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn run(name: &str, seeds: std::ops::Range<u64>, f: impl Fn(u64) -> c_int) {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for seed in seeds {
        if f(seed) != 0 {
            panic!("{name}, seed {seed}: {}", unsafe { CStr::from_ptr(ents_error_text()) }.to_string_lossy());
        }
    }
}

// protocolversion_t
const DP: [c_int; 9] = [0, 8, 7, 6, 5, 4, 3, 2, 1];

#[test]
fn darkplaces5_and_up() {
    for v in 5..=8 {
        run(&format!("DP{v}"), 0..25, |seed| unsafe { ents_test5(seed * 4 + v as u64, DP[v], 60) });
    }
}

#[test]
fn darkplaces4() {
    run("DP4", 0..50, |seed| unsafe { ents_test4(seed, DP[4], 60) });
}

#[test]
fn darkplaces1_to_3() {
    for v in 1..=3 {
        run(&format!("DP{v}"), 0..5, |seed| unsafe { ents_test1(seed * 3 + v as u64, DP[v], 25) });
    }
}

#[test]
fn quake() {
    // QUAKEDP, NEHAHRAMOVIE, QUAKE, NEHAHRABJP, BJP2, BJP3
    for p in [9, 10, 11, 13, 14, 15] {
        run(&format!("protocol {p}"), 0..30, |seed| unsafe { ents_testnq(seed * 16 + p as u64, p, 50) });
    }
}

#[test]
fn quakeworld() {
    run("QW", 0..100, |seed| unsafe { ents_testqw(seed, 80) });
}

#[test]
fn csqc() {
    run("CSQC", 0..80, |seed| unsafe { ents_testcsqc(seed, 100) });
}

#[test]
fn blend_and_lerp() {
    run("blend", 0..40, |seed| unsafe { ents_testblend(seed, 3000) });
}

/// C and Rust in turn, the least time of each: `cargo test --release --features difftest --test clents_diff -- --ignored --nocapture`
#[test]
#[ignore]
fn bench() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for (what, name) in ["DP7 write", "DP7 read", "DP4 write", "DP4 read", "update entities", "CSQC write", "Quake write", "Quake read", "trail and link"].iter().enumerate() {
        let mut best = [f64::MAX; 2];
        for _ in 0..25 {
            for side in 0..2 {
                best[side] = best[side].min(unsafe { ents_bench(side as c_int, what as c_int, 100) } * 1e4);
            }
        }
        println!("{name:16} C {:8.2} us, Rust {:8.2} us: {:.2}x", best[0], best[1], best[0] / best[1]);
    }
}
