// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The server's physics: sv_phys.c and sv_move.c as the original C, and with XRS_RUST on top of svphys.rs. Both run the
//! same random maps (difftest/svphys_driver.c) frame by frame, with QuakeC functions that change, move, remove and spawn
//! entities. After each frame the log of all calls (with a hash of the whole state at each call into QuakeC), every
//! field, global, link and the private data must be the same. `bench` (ignored) compares the speed.
#![cfg(feature = "difftest")]
// links the crate
extern crate xrs;

use std::ffi::c_int;
use std::sync::Mutex;

struct Side {
    new: unsafe extern "C" fn(u64, c_int, c_int, c_int, c_int),
    frame: unsafe extern "C" fn(c_int),
    log: unsafe extern "C" fn(*mut c_int) -> *const u32,
    benchframes: unsafe extern "C" fn(c_int),
    benchcalls: unsafe extern "C" fn(c_int, c_int, *const f32) -> f64,
}
macro_rules! side {
    ($name:ident $new:ident $frame:ident $log:ident $benchframes:ident $benchcalls:ident) => {
        static $name: Side = {
            extern "C" {
                fn $new(seed: u64, odd: c_int, cvars: c_int, entities: c_int, calm: c_int);
                fn $frame(kind: c_int);
                fn $log(n: *mut c_int) -> *const u32;
                fn $benchframes(n: c_int);
                fn $benchcalls(kind: c_int, n: c_int, points: *const f32) -> f64;
            }
            Side { new: $new, frame: $frame, log: $log, benchframes: $benchframes, benchcalls: $benchcalls }
        };
    };
}
side!(C svphys_C_test_new svphys_C_test_frame svphys_C_test_log svphys_C_test_benchframes svphys_C_test_benchcalls);
side!(R svphys_R_test_new svphys_R_test_frame svphys_R_test_log svphys_R_test_benchframes svphys_R_test_benchcalls);

// the engines are globals
static LOCK: Mutex<()> = Mutex::new(());

fn log(side: &Side) -> &[u32] {
    let mut n = 0;
    unsafe {
        let p = (side.log)(&mut n);
        std::slice::from_raw_parts(p, n as usize)
    }
}

/// the readable part of a log around a place: texts, numbers as hex
fn show(log: &[u32], at: usize) -> String {
    let from = at.saturating_sub(60);
    log[from..log.len().min(at + 12)].iter().enumerate().map(|(i, &v)| {
        let mark = if from + i == at { " >>" } else { "" };
        match char::from_u32(v) {
            Some(c) if (' '..='~').contains(&c) => format!("{mark}{c}"),
            _ => format!("{mark} {v:x}({}) ", f32::from_bits(v)),
        }
    }).collect()
}

fn compare(what: &str) -> usize {
    let (c, r) = (log(&C), log(&R));
    if c != r {
        let at = c.iter().zip(r).position(|(a, b)| a != b).unwrap_or(c.len().min(r.len()));
        panic!("{what}: differs at {at} of {} / {}\nC {}\nR {}", c.len(), r.len(), show(c, at), show(r, at));
    }
    c.len()
}

fn run(seeds: std::ops::Range<u64>, odd: c_int, cvars: c_int, frames: usize) {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut total = 0;
    for seed in seeds {
        let entities = [8, 30, 60, 100][seed as usize % 4];
        unsafe {
            (C.new)(seed, odd, cvars, entities, 0);
            (R.new)(seed, odd, cvars, entities, 0);
        }
        compare(&format!("seed {seed} at the start"));
        for frame in 0..frames {
            let kind = [0, 0, 0, 1, 2][frame % 5];
            unsafe {
                (C.frame)(kind);
                (R.frame)(kind);
            }
            total += compare(&format!("seed {seed} odd {odd} cvars {cvars} frame {frame} kind {kind}"));
        }
    }
    assert!(total > 1000);
}

fn seeds(n: u64) -> std::ops::Range<u64> {
    // more with SVPHYS_SEEDS=factor
    let factor = std::env::var("SVPHYS_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    1..1 + n * factor
}

#[test]
fn usual_cvars() {
    run(seeds(150), 0, 0, 100);
}

#[test]
fn random_cvars() {
    run(seeds(250), 0, 60, 100);
}

#[test]
fn some_cvars() {
    run(seeds(150), 0, 8, 100);
}

/// NaN, infinities, denormals and huge numbers in fields and parameters
#[test]
fn strange_numbers() {
    run(seeds(150), 40, 20, 60);
    run(seeds(100), 400, 20, 100);
}

#[test]
#[ignore]
fn bench() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut x = 12345u32;
    let mut points = vec![0f32; 1024 * 6];
    for (i, p) in points.iter_mut().enumerate() {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        let u = (x >> 8) as f32 / (1 << 24) as f32;
        *p = if i % 3 == 2 { u * 200.0 + 30.0 } else { u * 700.0 - 350.0 };
    }
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        f();
        t.elapsed().as_secs_f64()
    };
    for (kind, name) in ["boxes", "lines", "points", "contents", "links", "frames"].iter().enumerate() {
        let mut best = [f64::MAX; 2];
        for round in 0..60 {
            for side in [round % 2, 1 - round % 2] {
                let s = [&C, &R][side];
                unsafe { (s.new)(7 + round as u64 / 20, 0, 0, 100, 1) };
                let t = if kind == 5 { time(&|| unsafe { (s.benchframes)(30) }) } else { time(&|| unsafe { std::hint::black_box((s.benchcalls)(kind as c_int, 4000, points.as_ptr())); }) };
                best[side] = best[side].min(t);
            }
        }
        println!("{name}: C {:.1} us, Rust {:.1} us, {:.3} of the C's time", best[0] * 1e6, best[1] * 1e6, best[1] / best[0]);
    }
}
