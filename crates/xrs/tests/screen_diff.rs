// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! src/screen/ against r_sprites.c, r_explosion.c, r_sky.c, view.c, cl_screen.c, cap_avi.c and cap_ogg.c.
//! difftest/screen_harness.c drives both with the same random state; compared is a log of every call into the engine
//! with all its arguments (floats as bits), and the state they leave.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int};
use xrs as _;

macro_rules! sides {
    ($($c:ident $r:ident)*) => { extern "C" { $(fn $c(seed: u64, count: c_int); fn $r(seed: u64, count: c_int);)* } };
}
sides!(screen_C_sprites screen_R_sprites screen_C_explosions screen_R_explosions screen_C_sky screen_R_sky screen_C_view screen_R_view
    screen_C_text screen_R_text screen_C_pixels screen_R_pixels);
extern "C" {
    fn screen_C_log(len: *mut c_int) -> *const c_char;
    fn screen_R_log(len: *mut c_int) -> *const c_char;
    fn screen_C_bench(what: c_int, rounds: c_int);
    fn screen_R_bench(what: c_int, rounds: c_int);
}

type Run = unsafe extern "C" fn(u64, c_int);

/// the harness has global state
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn logs(c: Run, r: Run, seed: u64, count: c_int) -> (String, String) {
    // Safety: one at a time; the logs are copied before the next run
    unsafe {
        c(seed, count);
        r(seed, count);
        [screen_C_log, screen_R_log].map(|f| {
            let mut n = 0;
            let p = f(&mut n) as *const u8;
            String::from_utf8_lossy(std::slice::from_raw_parts(p, n as usize)).into_owned()
        })
    }
    .into()
}

fn compare(c: Run, r: Run, seeds: u64, count: c_int, must_contain: &[&str]) {
    let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut seen = vec![0usize; must_contain.len()];
    for seed in 1..=seeds {
        let (a, b) = logs(c, r, seed, count);
        for (n, text) in seen.iter_mut().zip(must_contain) {
            *n += a.matches(text).count();
        }
        if a == b {
            continue;
        }
        let mut before = std::collections::VecDeque::new();
        for (i, (x, y)) in a.lines().zip(b.lines()).enumerate() {
            assert!(x == y, "seed {seed}, line {i}, after {before:#?}\n   C {x}\nRust {y}");
            before.push_back(x);
            if before.len() > 12 {
                before.pop_front();
            }
        }
        panic!("seed {seed}: one log is longer");
    }
    for (n, text) in seen.iter().zip(must_contain) {
        assert!(*n > 20, "only {n} times \"{text}\"");
    }
}

#[test]
fn sprites() {
    let kinds: Vec<String> = (0..8).map(|k| format!("kind {k}\nt")).collect();
    let mut must: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
    must.push("print R_SpriteSetup: unknown sprite type");
    compare(screen_C_sprites, screen_R_sprites, 300, 400, &must);
}

#[test]
fn explosions() {
    compare(screen_C_explosions, screen_R_explosions, 60, 40, &["trace 1 1", "mesh 0 81 0 128", "clipping 1"]);
}

/// The port leaves out sides of the box that are off the screen; all else is the same. (That they are is tested in
/// src/screen/sky.rs.)
#[test]
fn sky() {
    let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut left_out, mut sides) = (0, 0);
    for seed in 1..=60 {
        let (a, b) = logs(screen_C_sky, screen_R_sky, seed, 100);
        let mut b = b.lines().peekable();
        let mut trippy = false;
        for (i, x) in a.lines().enumerate() {
            if x.starts_with("sky ") {
                trippy = x.ends_with('1');
            }
            let side = x.starts_with("side ");
            sides += side as usize;
            if side && !trippy && b.peek() != Some(&x) {
                left_out += 1;
                continue;
            }
            assert_eq!(Some(x), b.next(), "seed {seed}, line {i}");
        }
        assert_eq!(b.next(), None);
    }
    assert!(left_out * 5 > sides && left_out * 2 < sides * 2, "{left_out} of {sides}");
}

#[test]
fn view() {
    // "main 1": the view's size was worked out
    compare(screen_C_view, screen_R_view, 100, 300, &["persp 1", "persp 0", "main 1"]);
}

#[test]
fn text() {
    compare(screen_C_text, screen_R_text, 300, 40, &["\nline", "\nstring \"incoming", "color -1", "\nloading", "centerprint"]);
}

#[test]
fn pixels() {
    compare(screen_C_pixels, screen_R_pixels, 40, 40, &["avi", "ogg", "shot"]);
}

/// cargo test --release ... --test screen_diff -- --ignored --nocapture bench
#[test]
#[ignore]
fn bench() {
    let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for (what, name, rounds) in [(0, "video frame", 3), (1, "screenshot", 3), (2, "label", 20000), (3, "net graph", 2000), (4, "explosion", 20000), (5, "frame", 20000)] {
        let mut best = [f64::MAX; 2];
        for _ in 0..60 {
            for (b, f) in best.iter_mut().zip([screen_C_bench as unsafe extern "C" fn(c_int, c_int), screen_R_bench]) {
                let t = std::time::Instant::now();
                // Safety: one at a time
                unsafe { f(what, rounds) };
                *b = b.min(t.elapsed().as_secs_f64());
            }
        }
        let [c, r] = best.map(|t| t / rounds as f64 * 1e6);
        println!("{name}: C {c:.3} us, Rust {r:.3} us, C / Rust {:.2}", c / r);
    }
}
