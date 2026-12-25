// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What the server sends to its clients and reads from them: sv_send.c, sv_user.c and parts of sv_main.c, sv_ents.c and
//! protocol.c, as the original C, and with XRS_RUST on top of svsend.rs. Both serve the same random clients, entities and
//! models (difftest/svsend_driver.c). After each step the log of all calls and bytes sent, and all state, must be the
//! same. `bench` (ignored) compares the speed.
#![cfg(feature = "difftest")]
// links the crate
extern crate xrs;

use std::ffi::{c_int, c_void};
use std::sync::Mutex;

struct Side {
    new: unsafe extern "C" fn(u64, c_int, c_int, c_int, c_int),
    frame: unsafe extern "C" fn(c_int),
    log: unsafe extern "C" fn(*mut c_int) -> *const u32,
    raw: unsafe extern "C" fn(c_int),
    bench: unsafe extern "C" fn(c_int, c_int),
}
macro_rules! side {
    ($name:ident $new:ident $frame:ident $log:ident $raw:ident $bench:ident) => {
        static $name: Side = {
            extern "C" {
                fn $new(seed: u64, odd: c_int, cvars: c_int, entities: c_int, calm: c_int);
                fn $frame(kind: c_int);
                fn $log(n: *mut c_int) -> *const u32;
                fn $raw(on: c_int);
                fn $bench(kind: c_int, n: c_int);
            }
            Side { new: $new, frame: $frame, log: $log, raw: $raw, bench: $bench }
        };
    };
}
side!(C svsend_C_test_new svsend_C_test_frame svsend_C_test_log svsend_C_test_raw svsend_C_test_bench);
side!(R svsend_R_test_new svsend_R_test_frame svsend_R_test_log svsend_R_test_raw svsend_R_test_bench);

extern "C" {
    fn svsend_R_SZ_GetSpace(buf: *mut c_void, length: c_int) -> *mut u8;
}
/// the engine's, which src/msg calls when there is no room
#[no_mangle]
unsafe extern "C" fn SZ_GetSpace(buf: *mut c_void, length: c_int) -> *mut u8 {
    svsend_R_SZ_GetSpace(buf, length)
}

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
    let from = at.saturating_sub(120);
    log[from..log.len().min(at + 12)].iter().enumerate().map(|(i, &v)| {
        let mark = if from + i == at { " >>" } else { "" };
        match char::from_u32(v) {
            Some(c) if (' '..='~').contains(&c) => format!("{mark}{c}"),
            // tags of the driver begin with C, D, E or F; numbers that look like floats are shown as such
            _ if v >> 28 >= 12 && v < 0xff000000 => format!("{mark}\n   {v:x} "),
            _ if (1e-6..1e9).contains(&f32::from_bits(v & 0x7fffffff)) => format!("{mark} {v:x}({}) ", f32::from_bits(v)),
            _ => format!("{mark} {v:x} "),
        }
    }).collect()
}

/// the length of the log, or where and how the sides differ
fn compare(what: &str) -> Result<usize, String> {
    let (c, r) = (log(&C), log(&R));
    if c == r {
        return Ok(c.len());
    }
    let at = c.iter().zip(r).position(|(a, b)| a != b).unwrap_or(c.len().min(r.len()));
    // in an entity: which field (the tag is 0xed000000 + 2 * number + free)
    let tag = c[..at].iter().rposition(|&v| v >> 24 == 0xed).map_or(String::new(), |i| format!(", {} after {:x}", at - i - 1, c[i]));
    Err(format!("{what}: differs{tag}, at {at} of {} / {}\nC {}\nR {}\n", c.len(), r.len(), show(c, at), show(r, at)))
}

fn run_one(seed: u64, odd: c_int, cvars: c_int, frames: usize) -> Result<usize, String> {
    let entities = [10, 30, 60, 100][seed as usize / 15 % 4];
    unsafe {
        (C.new)(seed, odd, cvars, entities, 0);
        (R.new)(seed, odd, cvars, entities, 0);
    }
    let mut total = compare(&format!("seed {seed} at the start"))?;
    for frame in 0..frames {
        let kind = [0, 1, 4, 0, 1, 2, 0, 1, 3, 0, 1, if frame % 48 == 11 { 5 } else { 2 }][frame % 12];
        unsafe {
            (C.frame)(kind);
            (R.frame)(kind);
        }
        total += compare(&format!("seed {seed} odd {odd} cvars {cvars} frame {frame} kind {kind}"))?;
    }
    Ok(total)
}

fn run(seeds: std::ops::Range<u64>, odd: c_int, cvars: c_int, frames: usize) {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let n = seeds.end - seeds.start;
    let failures: Vec<String> = seeds.filter_map(|seed| {
        run_one(seed, odd, cvars, frames).err()?;
        // once more with every value
        unsafe { ((C.raw)(1), (R.raw)(1)) };
        let error = run_one(seed, odd, cvars, frames).err();
        unsafe { ((C.raw)(0), (R.raw)(0)) };
        error
    }).collect();
    let first: String = failures.iter().take(4).cloned().collect();
    assert!(failures.is_empty(), "{} of {n} seeds differ\n{first}", failures.len());
}

fn seeds(n: u64) -> std::ops::Range<u64> {
    // more with SVSEND_SEEDS=factor
    let factor = std::env::var("SVSEND_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    1..1 + n * factor
}

#[test]
fn usual_cvars() {
    run(seeds(300), 0, 0, 96);
}

#[test]
fn random_cvars() {
    run(seeds(300), 0, 40, 96);
}

/// infinities, NaN, denormals and huge numbers in fields and messages
#[test]
fn strange_numbers() {
    run(seeds(240), 40, 10, 60);
    run(seeds(240), 600, 10, 96);
}

/// more names than there is room for
#[test]
fn full_tables() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // DP7, and QUAKE with its small limits
    for seed in [15, 11] {
        for s in [&C, &R] {
            unsafe {
                (s.new)(seed, 0, 0, 10, 0);
                (s.frame)(6);
            }
        }
        compare("full tables").unwrap();
    }
}

#[test]
#[ignore]
fn bench() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for (kind, name, n) in [(0, "send", 20), (1, "read", 2000), (2, "movement", 5000), (3, "sounds", 20000), (4, "send without traces", 20), (5, "send to one", 50)] {
        // SVSEND_BENCH=send: only that one, and long enough for a profile
        let only = std::env::var("SVSEND_BENCH").ok();
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
        let n = if only.is_some() { n * 100 } else { n };
        let mut best = [f64::MAX; 2];
        for round in 0..60 {
            for side in [round % 2, 1 - round % 2] {
                let s = [&C, &R][side];
                unsafe { (s.new)(7 + round as u64 / 20, 0, 0, 200, 1) };
                let t = std::time::Instant::now();
                unsafe { (s.bench)(kind, n) };
                best[side] = best[side].min(t.elapsed().as_secs_f64() / n as f64);
            }
        }
        println!("{name}: C {:.3} us, Rust {:.3} us, {:.3} of the C's time", best[0] * 1e6, best[1] * 1e6, best[1] / best[0]);
    }
}
