// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! GL state and textures: gl_backend.c and gl_textures.c as the original C, and with XRS_RUST on top of glstate/.
//! difftest/glstate_driver.c makes the same random calls to both, on a GL that remembers its state. At every draw
//! and clear all state that has an effect on it must be the same (arrays only if enabled, the blend function only
//! while blending, the current color only without a color array), as must all buffer and texture contents, the
//! engine's texture records, what is printed, and the files written. `counts` compares the number of GL calls of a
//! frame, `bench` (ignored) the speed.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_uint, CStr};
use std::sync::{Mutex, MutexGuard};
use xrs as _;

extern "C" {
    fn glstate_usegl(fake: c_int);
    fn glstate_makedata(seed: u64);
    fn glstate_compare(seed: u64) -> c_int;
    fn glstate_numevents(what: *const c_char) -> c_int;
    fn glstate_totalcalls(side: c_int) -> c_uint;
    fn glstate_printcalls(title: *const c_char);
    fn glstate_seconds() -> f64;
    fn glstate_C_test_state(seed: u64, side: c_int, n: c_int);
    fn glstate_R_test_state(seed: u64, side: c_int, n: c_int);
    fn glstate_C_test_viewports(seed: u64, side: c_int, n: c_int);
    fn glstate_R_test_viewports(seed: u64, side: c_int, n: c_int);
    fn glstate_C_test_frames(seed: u64, side: c_int, n: c_int);
    fn glstate_R_test_frames(seed: u64, side: c_int, n: c_int);
    fn glstate_C_test_dds(seed: u64, side: c_int, n: c_int, wild: c_int);
    fn glstate_R_test_dds(seed: u64, side: c_int, n: c_int, wild: c_int);
    fn glstate_R_test_leaks(seed: u64, side: c_int) -> c_int;
    fn glstate_R_test_hostile(seed: u64, side: c_int) -> c_int;
    fn glstate_C_test_benchstart(side: c_int);
    fn glstate_R_test_benchstart(side: c_int);
    fn glstate_C_test_bench(what: c_int, n: c_int);
    fn glstate_R_test_bench(what: c_int, n: c_int);
    fn glstate_C_test_benchstop();
    fn glstate_R_test_benchstop();
}

// the harness and both sides are full of globals
static LOCK: Mutex<()> = Mutex::new(());

fn setup() -> MutexGuard<'static, ()> {
    let lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: nothing else uses the harness while it is locked
    unsafe { glstate_usegl(1) };
    lock
}

fn events(what: &CStr) -> c_int {
    // SAFETY: only counts
    unsafe { glstate_numevents(what.as_ptr()) }
}

type Test = unsafe extern "C" fn(u64, c_int, c_int);

fn both(c: Test, rust: Test, seeds: u64, n: c_int, needed: &[&CStr]) {
    let _lock = setup();
    let mut seen = vec![0; needed.len()];
    for seed in 1..=seeds {
        // SAFETY: the harness is locked
        let different = unsafe {
            glstate_makedata(seed);
            c(seed, 0, n);
            rust(seed, 1, n);
            glstate_compare(seed)
        };
        assert_eq!(different, 0, "see stderr");
        for (s, what) in seen.iter_mut().zip(needed) {
            *s += events(what);
        }
    }
    for (s, what) in seen.iter().zip(needed) {
        assert!(*s > 50, "only {s} events of {what:?}");
    }
}

#[test]
fn state_and_textures() {
    both(glstate_C_test_state, glstate_R_test_state, 500, 600, &[c"draw", c"clear", c"teximage", c"texsubimage", c"bufferdata", c"write file", c"delete texture", c"print", c"modified"]);
}

#[test]
fn viewports() {
    both(glstate_C_test_viewports, glstate_R_test_viewports, 50, 2000, &[c"viewport"]);
}

#[test]
fn dds() {
    unsafe extern "C" fn c(seed: u64, side: c_int, n: c_int) {
        glstate_C_test_dds(seed, side, n, 0)
    }
    unsafe extern "C" fn rust(seed: u64, side: c_int, n: c_int) {
        glstate_R_test_dds(seed, side, n, 0)
    }
    both(c, rust, 700, 20, &[c"teximage", c"no texture", c"write file", c"print"]);
}

/// Broken files don't make the port read or write anywhere it shouldn't (the harness has guards behind all memory).
#[test]
fn hostile() {
    let _lock = setup();
    // SAFETY: the harness is locked
    unsafe {
        glstate_makedata(1);
        for seed in 1..=1000 {
            glstate_R_test_dds(seed, 1, 20, 1);
        }
        for seed in 1..=20 {
            assert_eq!(glstate_R_test_hostile(seed, 1), 12);
            assert_eq!(glstate_R_test_leaks(seed, 1), 0);
        }
    }
}

#[test]
fn counts() {
    both(glstate_C_test_frames, glstate_R_test_frames, 3, 10, &[c"draw"]);
    let _lock = setup();
    // SAFETY: the harness is locked
    unsafe {
        glstate_C_test_frames(1, 0, 10);
        glstate_R_test_frames(1, 1, 10);
        glstate_printcalls(c"10 frames of 1250 draws".as_ptr());
        assert!(glstate_totalcalls(1) < glstate_totalcalls(0));
    }
}

#[test]
#[ignore]
fn bench() {
    let _lock = setup();
    let cases = [("frame", 20), ("unchanged state", 100), ("streamed quad", 100), ("viewport", 100), ("mipmapped 256x256", 5), ("premultiplied 256x256", 10), ("palette 256x256", 10), ("DXT5 512x512", 5), ("DXT1 512x512", 10), ("lightmap update", 2000), ("index check", 1000)];
    // SAFETY: the harness is locked
    unsafe {
        glstate_makedata(1);
        glstate_usegl(0);
        glstate_C_test_benchstart(0);
        glstate_R_test_benchstart(1);
        for (what, (name, n)) in cases.iter().enumerate() {
            let mut best = [f64::MAX; 2];
            for _ in 0..200 {
                for (side, run) in [glstate_C_test_bench as unsafe extern "C" fn(c_int, c_int), glstate_R_test_bench].iter().enumerate() {
                    let t = glstate_seconds();
                    run(what as c_int, *n);
                    best[side] = best[side].min(glstate_seconds() - t);
                }
            }
            println!("{name:24} C {:10.4} us  Rust {:10.4} us  {:.2}x", best[0] / *n as f64 * 1e6, best[1] / *n as f64 * 1e6, best[0] / best[1]);
        }
        glstate_R_test_benchstop();
        glstate_C_test_benchstop();
    }
}
