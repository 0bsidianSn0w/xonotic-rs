// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Fonts: src/font/ against ft2.c. difftest/font_harness.c drives both with the same random calls, on a made-up FreeType
//! with random glyphs (every kind of bitmap, too big ones, failing ones, missing ones), and on the system's FreeType
//! and fonts where they are installed. Compared: a log of all calls into the engine and FreeType's rendering, with a
//! hash of every texture's pixels, all results as bits, and all maps, glyphs, kerning tables and incremental maps.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, CStr, CString};
use std::time::Instant;
use xrs as _;

mod c {
    use super::*;
    extern "C" {
        #[link_name = "font_C_run"]
        pub fn run(seed: u64, ops: c_int);
        #[link_name = "font_C_dump_log"]
        pub fn dump_log(len: *mut c_int) -> *const c_char;
        #[link_name = "font_C_real_font"]
        pub fn real_font(path: *const c_char, fallback: *const c_char, seed: u64);
        #[link_name = "font_C_bench_text"]
        pub fn bench_text(first: c_int, range: c_int, rounds: c_int) -> f32;
        #[link_name = "font_C_bench_setup"]
        pub fn bench_setup(path: *const c_char, size: f32, outline: f32, blur: f32);
        #[link_name = "font_C_bench_load"]
        pub fn bench_load(rounds: c_int);
    }
}
mod r {
    use super::*;
    extern "C" {
        #[link_name = "font_R_run"]
        pub fn run(seed: u64, ops: c_int);
        #[link_name = "font_R_dump_log"]
        pub fn dump_log(len: *mut c_int) -> *const c_char;
        #[link_name = "font_R_hostile"]
        pub fn hostile(seed: u64) -> c_int;
        #[link_name = "font_R_real_font"]
        pub fn real_font(path: *const c_char, fallback: *const c_char, seed: u64);
        #[link_name = "font_R_has_freetype"]
        pub fn has_freetype() -> bool;
        #[link_name = "font_R_bench_text"]
        pub fn bench_text(first: c_int, range: c_int, rounds: c_int) -> f32;
        #[link_name = "font_R_bench_setup"]
        pub fn bench_setup(path: *const c_char, size: f32, outline: f32, blur: f32);
        #[link_name = "font_R_bench_load"]
        pub fn bench_load(rounds: c_int);
    }
}

// the engine and the port have global state: one test at a time
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

unsafe fn text(f: unsafe extern "C" fn(*mut c_int) -> *const c_char) -> String {
    let mut n = 0;
    let p = f(&mut n) as *const u8;
    String::from_utf8_lossy(std::slice::from_raw_parts(p, n as usize)).into_owned()
}

/// the C's log, after comparing
unsafe fn same_logs(what: &str) -> String {
    let (a, b) = (text(c::dump_log), text(r::dump_log));
    if a != b {
        let (la, lb): (Vec<_>, Vec<_>) = (a.lines().collect(), b.lines().collect());
        let i = la.iter().zip(&lb).position(|(x, y)| x != y).unwrap_or(la.len().min(lb.len()));
        let line = |l: &[&str]| l.get(i).map_or("(end)".into(), |s| s.to_string());
        panic!("{what}, line {i}, after\n{}\n   C {}\nRust {}", la[i.saturating_sub(8)..i].join("\n"), line(&la), line(&lb));
    }
    a
}

/// fonts of this system, with a second one as the fallback
fn system_fonts() -> Vec<[CString; 2]> {
    const FONTS: [&str; 8] = [
        "/usr/share/fonts/TTF/DejaVuSans", "/usr/share/fonts/truetype/dejavu/DejaVuSans", "/usr/share/fonts/noto/NotoSans-Regular",
        "/usr/share/fonts/liberation/LiberationSans-Regular", "/usr/share/fonts/truetype/liberation/LiberationSans-Regular",
        "/usr/share/fonts/gsfonts/D050000L", "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", "/System/Library/Fonts/Supplemental/Arial",
    ];
    // SAFETY: only looks for the library
    if !unsafe { r::has_freetype() } {
        return vec![];
    }
    let there: Vec<_> = FONTS.iter().filter(|f| ["", ".ttf", ".otf"].iter().any(|e| std::path::Path::new(&format!("{f}{e}")).is_file())).collect();
    let name = |i: usize| CString::new(*there[i % there.len()]).unwrap();
    (0..there.len()).map(|i| [name(i), name(i + 1)]).collect()
}

#[test]
fn made_up_fonts_match() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = std::collections::BTreeMap::new();
    let mut full = 0;
    for seed in 0..200u64 {
        // some long runs, which fill incremental maps
        let ops = if seed % 40 == 7 { 1500 } else { 60 };
        let log = unsafe {
            c::run(seed, ops);
            r::run(seed, ops);
            same_logs(&format!("seed {seed}"))
        };
        assert!(log.contains("damaged blocks 0"), "the C itself wrote outside its memory, seed {seed}");
        // sizes whose incremental maps were merged twice
        full += log.lines().filter(|l| l.starts_with(" incmaps") && !l.ends_with(" 0")).count();
        for what in [
            "\npic ", "too big", "Unrecognized", "can't set size", "Failed to generate", "failed to load glyph", "image 1", "fallback ", "attach ",
            "\ntruncated", "legacy load 1", "merged 1 0", "can't create face", "Falling back", "Pixel Mode: GRAY2", "too long font name",
        ] {
            *all.entry(what).or_insert(0) += log.matches(what).count();
        }
    }
    println!("{all:?} full incremental maps: {full}");
    assert!(full > 0);
    for (what, count) in all {
        assert!(count > 0, "never happened: {what}");
    }
}

#[test]
fn system_fonts_match() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let fonts = system_fonts();
    if fonts.is_empty() {
        println!("no FreeType or no fonts here: skipped");
    }
    for [font, fallback] in fonts {
        for seed in 0..6 {
            let log = unsafe {
                c::real_font(font.as_ptr(), fallback.as_ptr(), seed);
                r::real_font(font.as_ptr(), fallback.as_ptr(), seed);
                same_logs(&format!("{font:?} seed {seed}"))
            };
            assert!(log.contains("result 1"), "{font:?} didn't load:\n{}", log.lines().take(10).collect::<Vec<_>>().join("\n"));
        }
        println!("{font:?} matches");
    }
}

#[test]
fn broken_fonts_stay_in_bounds() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for seed in 0..150 {
        assert_eq!(unsafe { r::hostile(seed) }, 0, "seed {seed}");
    }
}

#[test]
#[ignore]
fn bench() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let compare = |what: &str, per: f64, c: &dyn Fn(), r: &dyn Fn()| {
        let mut best = [f64::MAX; 2];
        for _ in 0..12 {
            for (b, f) in best.iter_mut().zip([c, r]) {
                let t = Instant::now();
                f();
                *b = b.min(t.elapsed().as_nanos() as f64);
            }
        }
        println!("{what:46} C {:10.1} ns  Rust {:10.1} ns  C/Rust {:.2}", best[0] / per, best[1] / per, best[0] / best[1]);
    };
    let setup = |font: &CStr, size, outline, blur| unsafe {
        c::bench_setup(font.as_ptr(), size, outline, blur);
        r::bench_setup(font.as_ptr(), size, outline, blur);
    };
    let real = system_fonts();
    let mut fonts = vec![c""];
    fonts.extend(real.first().map(|f| f[0].as_c_str()));
    for font in fonts {
        println!("font {font:?}");
        for (outline, blur) in [(0.0, 0.0), (1.0, 1.0), (3.0, 2.0)] {
            setup(font, 24.0, outline, blur);
            compare(&format!("map of 256 glyphs, outline {outline} blur {blur}"), 1.0, &|| unsafe { c::bench_load(1) }, &|| unsafe { r::bench_load(1) });
        }
        setup(font, 12.0, 0.0, 0.0);
        for (what, first, range, rounds) in [("Latin", 32, 95, 2000), ("Cyrillic", 0x410, 64, 1000), ("mixed below U+0800", 32, 0x7e0, 500), ("300 CJK characters", 0x4e00, 300, 200)] {
            unsafe { assert_eq!(c::bench_text(first, range, 100).to_bits(), r::bench_text(first, range, 100).to_bits(), "{what}") };
            let text = |f: unsafe extern "C" fn(c_int, c_int, c_int) -> f32| move || unsafe {
                std::hint::black_box(f(first, range, rounds));
            };
            compare(&format!("lookup and kerning per letter, {what}"), 100.0 * rounds as f64, &text(c::bench_text), &text(r::bench_text));
        }
        compare("load a font of one size", 1.0, &|| unsafe { c::bench_setup(font.as_ptr(), 12.0, 0.0, 0.0) }, &|| unsafe { r::bench_setup(font.as_ptr(), 12.0, 0.0, 0.0) });
    }
}
