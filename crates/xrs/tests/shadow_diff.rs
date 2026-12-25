// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Realtime light and view culling maths: shadow/ against r_shadow.c, gl_rmain.c, gl_backend.c and model_shared.c.
//! The engine's own functions are compiled as the original and with XRS_RUST, and difftest/shadow.c runs both on
//! random scenes: whole lights are prepared and drawn and whole bounce grids traced, on stand-ins for the traces and
//! the renderer. Memory, every call with its arguments, and the use of rand() must be the same; floats bit for bit,
//! except that any NaN equals any other. The `wild` runs mix in NaN, infinities, denormals and out of range values.
//! `bench` (ignored) compares the speed.
#![cfg(feature = "difftest")]

use std::ffi::{c_int, c_longlong, c_ulonglong};
use std::sync::Mutex;
use xrs as _;

extern "C" {
    fn C_shadow_test_view(seed: c_ulonglong, wild: c_int);
    fn C_shadow_test_visible(seed: c_ulonglong, wild: c_int);
    fn C_shadow_test_lights(seed: c_ulonglong, wild: c_int);
    fn C_shadow_test_scene(seed: c_ulonglong, wild: c_int);
    fn C_shadow_test_files(seed: c_ulonglong, wild: c_int);
    fn C_shadow_test_blocks(seed: c_ulonglong, wild: c_int);
    fn C_shadow_test_models(seed: c_ulonglong, wild: c_int);
    fn C_shadow_test_sides(seed: c_ulonglong, wild: c_int);
    fn C_shadow_test_choose(seed: c_ulonglong, wild: c_int);
    fn C_shadow_test_grid(seed: c_ulonglong, wild: c_int);
    fn C_shadow_covered(i: c_int) -> c_longlong;
    fn C_shadow_bench();
}

// the harness works on the engine's globals
static LOCK: Mutex<()> = Mutex::new(());

/// Runs seeds both ways, then checks that the cases counted in `covered` did come up.
fn run(test: unsafe extern "C" fn(c_ulonglong, c_int), seeds: u64, cases: std::ops::Range<c_int>) {
    let lock = LOCK.lock();
    for seed in 1..=seeds {
        // SAFETY: the harness aborts on a difference, and the lock keeps other tests out of its globals
        unsafe { test(seed, (seed % 3 == 0) as c_int) };
    }
    drop(lock);
    covered(cases);
}

fn covered(cases: std::ops::Range<c_int>) {
    for i in cases {
        // SAFETY: a counter
        assert!(unsafe { C_shadow_covered(i) } > 0, "case {i} never came up");
    }
}

#[test]
fn view() {
    run(C_shadow_test_view, 3000, 0..5);
}

#[test]
fn entity_visible() {
    run(C_shadow_test_visible, 3000, 5..8);
}

#[test]
fn lights() {
    run(C_shadow_test_lights, 600, 8..17);
    covered(31..32);
}

#[test]
fn scene() {
    run(C_shadow_test_scene, 3000, 32..39);
    covered(46..47);
}

#[test]
fn files() {
    run(C_shadow_test_files, 6000, 39..46);
}

#[test]
fn atlas_blocks() {
    run(C_shadow_test_blocks, 1000, 17..19);
}

#[test]
fn model_shadows() {
    run(C_shadow_test_models, 3000, 19..20);
}

#[test]
fn sides() {
    run(C_shadow_test_sides, 3000, 20..23);
}

#[test]
fn choose_sides() {
    run(C_shadow_test_choose, 600, 23..26);
}

#[test]
fn bounce_grid() {
    run(C_shadow_test_grid, 500, 26..31);
}

/// cargo test --release -p xrs --features difftest --test shadow_diff -- --ignored --nocapture
#[test]
#[ignore]
fn bench() {
    let _lock = LOCK.lock();
    // SAFETY: as in run
    unsafe { C_shadow_bench() };
}
