// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The client's frame: src/clmain against cl_main.c and view.c. The engine's source is compiled twice, as the original
//! C and with the glue that calls the Rust (difftest/clmain.rs, clmain_stubs.c, clmain_driver.c). Both run from the same
//! memory: a random client with entities, lights, beams, effects, light styles and settings, the odd values of
//! damaged packets included. Compared after every step: all of `cl` and `r_refdef`, every entity, light and
//! effect, the order of the scene, each call into the rest of the engine with its arguments, and the next rand().
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, CStr};

extern "C" {
    fn clmain_test_frames(seed: u64, plain: c_int, frames: c_int) -> c_int;
    fn clmain_test_view(seed: u64, plain: c_int, frames: c_int) -> c_int;
    fn clmain_test_events(seed: u64, plain: c_int, count: c_int) -> c_int;
    fn clmain_bench(side: c_int, what: c_int, rounds: c_int) -> f64;
    fn clmain_error_text() -> *const c_char;
}

// so the linker finds the port the C glue calls
macro_rules! keep {
    ($($m:ident::$f:ident)*) => {
        #[used]
        static KEEP: [Keep; [$(stringify!($f)),*].len()] = [$(Keep(xrs::$m::$f as *const ())),*];
    };
}
struct Keep(#[allow(dead_code)] *const ());
unsafe impl Sync for Keep {}
keep!(clmain::xrs_cl_reset clmain::xrs_cl_default_states clmain::xrs_cl_moved_csqc clmain::xrs_cl_new_tempentity clmain::xrs_cl_effect
    clmain::xrs_cl_alloc_lightflash clmain::xrs_cl_decay_lightflashes clmain::xrs_cl_update_view_entities
    clmain::xrs_cl_update_collision_entities clmain::xrs_cl_update_entities clmain::xrs_cl_beam_positions clmain::xrs_cl_relink
    clmain::xrs_cl_shading clmain::xrs_v_drift_pitch clmain::xrs_v_damage clmain::xrs_v_fade_flashes clmain::xrs_v_blend
    clmain::xrs_v_calcrefdef
    clents::xrs_frameblend clents::xrs_ent_update_render clents::xrs_ent_update_network clents::xrs_cl_lerp_point clents::xrs_cl_lerp_player
    clents::xrs_cl_viewmodel_state);

/// the tests share the C side's globals and rand(): one at a time
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn run(name: &str, seeds: u64, f: impl Fn(u64, c_int) -> c_int) {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for seed in 0..seeds {
        // every third with only the values of a game
        if f(seed, (seed % 3 == 0) as c_int) != 0 {
            panic!("{name}, seed {seed}: {}", unsafe { CStr::from_ptr(clmain_error_text()) }.to_string_lossy());
        }
    }
}

#[test]
fn frames() {
    run("frames", 250, |seed, plain| unsafe { clmain_test_frames(seed, plain, 6) });
}

#[test]
fn view() {
    run("view", 200, |seed, plain| unsafe { clmain_test_view(seed, plain, 20) });
}

#[test]
fn events() {
    run("events", 120, |seed, plain| unsafe { clmain_test_events(seed, plain, 60) });
}

#[test]
#[ignore]
fn bench() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for (what, name, rounds) in [(0, "relink", 300), (6, " beams", 1000), (7, " static entities, effects", 1000), (8, " network entities", 1000), (9, " lights, styles", 1000), (1, "update entities", 100), (5, "update, few entities", 1000), (2, "shading", 300), (3, "view", 5000), (4, "view blend", 5000)] {
        let mut best = [f64::MAX; 2];
        for _ in 0..40 {
            for (side, b) in best.iter_mut().enumerate() {
                *b = b.min(unsafe { clmain_bench(side as c_int, what, rounds) });
            }
        }
        let [c, r] = best.map(|t| t * 1e9 / rounds as f64);
        println!("{name}: C {c:.0} ns, Rust {r:.0} ns, {:.2}x", c / r);
    }
}
