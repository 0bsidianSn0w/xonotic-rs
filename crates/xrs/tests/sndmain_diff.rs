// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Sound channels and files: sndmain/*.rs, called through the engine's C around it, against the original C. Most of
//! the test is difftest/sndmain_harness.c, compiled around both: random calls of the engine's sound functions, with
//! every channel, the ring buffer, the console output, the calls into the rest of the engine (locks included) and the
//! state of rand() written to a log after each. The logs must be the same.
//!
//! Files: the original C runs with unmapped memory behind every block. Where it crashes, the Rust must have refused the
//! file, and only there.
#![cfg(feature = "difftest")]
#![allow(non_snake_case)]

use std::ffi::{c_char, c_int, c_uint, CString};
use std::time::Instant;

/// the engine's C calls the Rust: naming one function links the crate (and with it the C)
#[used]
static LINK: extern "C" fn(c_uint, c_uint) -> i64 = xrs::sndmain::ogg::xrs_ogg_decoded_size;

macro_rules! both {
    ($($c:ident $r:ident ($($a:ident: $t:ty),*) $(-> $ret:ty)?;)*) => { extern "C" { $(fn $c($($a: $t),*) $(-> $ret)?; fn $r($($a: $t),*) $(-> $ret)?;)* } }
}
both! {
    C_sndm_log R_sndm_log(n: *mut usize) -> *const u32;
    C_sndm_scenario R_sndm_scenario(which: c_int, seed: u64);
    C_sndm_file R_sndm_file(data: *const u8, size: usize, name: *const c_char, open: c_int, streaming: c_int, seed: c_uint, reallib: c_int) -> c_int;
    C_sndm_bench R_sndm_bench(which: c_int, n: c_int);
    C_sndm_benchend R_sndm_benchend();
}

extern "C" {
    fn C_sndm_slack(n: usize);
}

/// the C has one state: one test at a time
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn log(f: unsafe extern "C" fn(*mut usize) -> *const u32) -> &'static [u32] {
    let mut n = 0;
    unsafe {
        let p = f(&mut n);
        std::slice::from_raw_parts(p, n)
    }
}

fn compare(what: &str) -> usize {
    let (c, r) = (log(C_sndm_log), log(R_sndm_log));
    if let Some(i) = (0..c.len().max(r.len())).find(|&i| c.get(i) != r.get(i)) {
        let from = i.saturating_sub(30);
        panic!("{what}: logs of {} and {} words differ at {i}\nC    {:x?}\nRust {:x?}", c.len(), r.len(), &c[from.min(c.len())..(i + 12).min(c.len())], &r[from.min(r.len())..(i + 12).min(r.len())]);
    }
    c.len()
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }
    fn n(&mut self, n: u32) -> u32 {
        (self.u() >> 3) % n
    }
    fn pick<T: Copy>(&mut self, s: &[T]) -> T {
        s[self.n(s.len() as u32) as usize]
    }
}

fn scenario(which: c_int, seeds: std::ops::Range<u64>) {
    let _l = lock();
    let mut words = 0;
    for seed in seeds {
        unsafe {
            C_sndm_scenario(which, seed);
            R_sndm_scenario(which, seed);
        }
        words += compare(&format!("scenario {which}, seed {seed}"));
    }
    assert!(words > 1000);
}

#[test]
fn channels() {
    scenario(0, 0..1500);
}

#[test]
fn names() {
    scenario(1, 0..60);
}

#[test]
fn ring_size() {
    scenario(2, 0..20);
}

/// runs both on a file: (C, Rust) with 0 not loaded, 1 loaded, 2 crashed (for the Rust: too much memory wanted)
fn file(data: &[u8], name: &str, open: c_int, streaming: c_int, seed: u32, reallib: bool, what: &str) -> (c_int, c_int) {
    let n = CString::new(name).unwrap();
    let c = unsafe { C_sndm_file(data.as_ptr(), data.len(), n.as_ptr(), open, streaming, seed, reallib as c_int) };
    let r = unsafe { R_sndm_file(data.as_ptr(), data.len(), n.as_ptr(), open, streaming, seed, reallib as c_int) };
    if c != 2 {
        assert_eq!(c, r, "{what}: C and Rust, {:x?}", &data[..data.len().min(200)]);
        compare(what);
    }
    (c, r)
}

fn chunk(out: &mut Vec<u8>, name: &[u8; 4], body: &[u8]) {
    out.extend(name);
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

/// a WAV file, nearly right or with some of its values odd
fn wav(r: &mut Rng) -> Vec<u8> {
    let odd = r.n(3) == 0;
    let mut body = b"WAVE".to_vec();
    let (channels, bits) = if odd { (r.pick(&[0i16, 1, 2, 3, -1]), r.pick(&[0i16, 7, 8, 16, 24, 32, -8, -16, 64, -1])) } else { (1 + r.n(2) as i16, r.pick(&[8, 16])) };
    let mut fmt = vec![];
    fmt.extend(if odd && r.n(8) == 0 { 2i16 } else { 1 }.to_le_bytes());
    fmt.extend(channels.to_le_bytes());
    fmt.extend(r.pick(&[44100i32, 48000, 11025, -5, 0]).to_le_bytes());
    fmt.extend([0; 6]);
    fmt.extend(bits.to_le_bytes());
    fmt.resize(r.pick(&[16, 16, 18, 40]), 0);
    if odd && r.n(4) == 0 {
        fmt.truncate(r.n(17) as usize);
    }
    let len = r.pick(&[0, 1, 2, 7, 100, 4000, 30000]) + r.n(9);
    let data: Vec<u8> = (0..len).map(|_| r.u() as u8).collect();
    let mut cue = vec![0u8; 24];
    cue.extend(r.pick(&[0i32, 10, 500, 100000, -1, -7, i32::MAX]).to_le_bytes());
    if r.n(8) == 0 {
        cue.truncate(r.n(30) as usize);
    }
    let mut list = vec![0u8; 16];
    list.extend(r.pick(&[0i32, 5, 300, 1 << 20, -3, i32::MIN, i32::MAX]).to_le_bytes());
    list.extend(if r.n(4) == 0 { b"mork" } else { b"mark" });
    if r.n(8) == 0 {
        list.truncate(r.n(26) as usize);
    }
    let mut chunks: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"fmt ", fmt)];
    if !(odd && r.n(8) == 0) {
        chunks.push((b"data", data));
    }
    if r.n(2) == 0 {
        chunks.insert(r.n(1 + chunks.len() as u32) as usize, (b"cue ", cue));
        if r.n(2) == 0 {
            chunks.insert(r.n(1 + chunks.len() as u32) as usize, (b"LIST", list));
        }
    }
    if r.n(3) == 0 {
        chunks.insert(r.n(1 + chunks.len() as u32) as usize, (b"junk", vec![1; r.n(40) as usize]));
    }
    if odd && r.n(4) == 0 {
        let i = r.n(chunks.len() as u32) as usize;
        let c = chunks.remove(i);
        chunks.push(c);
    }
    for (name, c) in &chunks {
        chunk(&mut body, name, c);
    }
    let mut out = vec![];
    chunk(&mut out, b"RIFF", &body);
    if r.n(4) == 0 {
        for _ in 0..1 + r.n(4) {
            let at = r.n(out.len().min(200) as u32) as usize;
            out[at] = r.pick(&[0, 1, 0x7f, 0x80, 0xff, r.0 as u8]);
        }
    }
    if r.n(5) == 0 {
        out.truncate(r.n(out.len() as u32 + 1) as usize);
    }
    out
}

#[test]
fn wav_files() {
    let _l = lock();
    let mut r = Rng(1);
    let mut count = [[0; 3]; 2];
    let mut short = 0;
    for i in 0..30000 {
        let data = wav(&mut r);
        let (c, rust) = file(&data, "sound/a.wav", 0, 1, i, false, &format!("wav {i}"));
        // The C reads a few bytes behind the file, but what is there doesn't matter: a LIST chunk after the cue chunk
        // too short for the marker looked for, or less than a chunk header at the end. The Rust plays these like the
        // C does if it may read there.
        if c == 2 && rust == 1 {
            let name = CString::new("sound/a.wav").unwrap();
            let c = unsafe {
                C_sndm_slack(64);
                let c = C_sndm_file(data.as_ptr(), data.len(), name.as_ptr(), 0, 1, i, 0);
                C_sndm_slack(0);
                c
            };
            assert_eq!(c, 1, "wav {i}: the C crashes, the Rust loads {data:x?}");
            compare(&format!("wav {i}, read past the end"));
            short += 1;
        }
        count[rust as usize][c as usize] += 1;
    }
    eprintln!("Rust not loaded: C [not loaded, loaded, crashed] {:?}, Rust loaded: {:?}, of these read past the end by the C {short}", count[0], count[1]);
    assert!(count[1][1] > 10000 && count[0][0] > 1000 && count[0][2] > 1000 && short > 0);
}

/// a file for the harness's own decoder
fn ogg(r: &mut Rng) -> Vec<u8> {
    let mut out = vec![];
    let frames = if r.n(40) == 0 { r.pick(&[-1i32, i32::MIN, i32::MIN + 100, -100000, i32::MAX / 2 + 1]) } else { r.pick(&[0, 100, 5000, 40000, 100000]) + r.n(50) as i32 };
    for v in [r.pick(&[1i32, 1, 1, 2, 2, 2, 0, 3, 77]), r.pick(&[44100, 48000, 8000]), frames, r.u() as i32 >> 1] {
        out.extend(v.to_le_bytes());
    }
    let names = ["REPLAYGAIN_TRACK_PEAK", "REPLAYGAIN_TRACK_GAIN", "LOOP_START", "LOOP_END", "LOOP_LENGTH", "LOOPSTART", "LOOPLENGTH", "LOOPEND", "LOOPPOINT", "TITLE"];
    let share = r.n(4);
    for n in names {
        if r.n(4) >= share {
            continue;
        }
        let v = match r.n(9) {
            0 => r.pick(&["nan", "inf", "-inf", "", "x", "1e300", "-1e300", "0x10", " 12", "-0", "0"]).to_string(),
            1..=4 => format!("{}.{} dB", r.n(30) as i32 - 15, r.n(100)),
            5 => format!("0.{}", r.n(1000)),
            6 => format!("-{}", r.n(1000)),
            _ => format!("{}", r.n(110000)),
        };
        out.extend(format!("{n}={v}\0").bytes());
    }
    out
}

#[test]
fn ogg_files() {
    let _l = lock();
    let mut r = Rng(2);
    let mut count = [[0; 3]; 3];
    for i in 0..4000 {
        let data = ogg(&mut r);
        let (c, rust) = file(&data, "sound/a.ogg", 0, r.pick(&[0, 1, 1, 2]), i, false, &format!("ogg {i}"));
        assert!(c != 2 || rust != 1, "ogg {i}: the C crashes, the Rust loads {data:x?}");
        count[rust as usize][c as usize] += 1;
    }
    eprintln!("Rust not loaded: C [not loaded, loaded, crashed] {:?}, Rust loaded: {:?}, too large for both: {}", count[0], count[1], count[2][2]);
    assert!(count[1][1] > 2000 && count[0][0] > 200 && count[0][2] > 0);
}

/// which files are tried for a name
#[test]
fn file_names() {
    let _l = lock();
    let mut r = Rng(3);
    let data = wav(&mut Rng(11));
    for i in 0..3000 {
        let mut name = String::new();
        for _ in 0..1 + r.n(4) {
            name += r.pick(&["sound/", "SOUND/", "sound", "/", "a", "weapons/", ".wav", ".WAV", ".ogg", ".oGg", ".mod", ".", "wav"]);
        }
        if r.n(10) == 0 {
            name = "x".repeat(r.pick(&[100, 117, 118, 123])) + r.pick(&[".wav", ".ogg", ".xm"]);
        }
        file(&data, &name, r.n(5) as c_int, 1, i, false, &format!("name {name}"));
    }
}

/// Sounds that are on this computer, only read: the system's (decoded with the real libvorbisfile) and those of an
/// installed Xonotic.
#[test]
fn installed_sounds() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push(p);
            }
        }
    }
    let _l = lock();
    let mut files = vec![];
    walk("/usr/share/sounds".as_ref(), &mut files);
    walk("/usr/share/xonotic/data".as_ref(), &mut files);
    files.sort();
    let mut sounds = vec![];
    for p in &files {
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        match ext {
            "wav" | "ogg" | "oga" => sounds.extend(std::fs::read(p).ok().map(|d| (p.display().to_string(), d))),
            "pk3" => {
                let run = |args: &[&str]| std::process::Command::new("unzip").arg(args[0]).arg(p).args(&args[1..]).output().map(|o| o.stdout).unwrap_or_default();
                let list = String::from_utf8_lossy(&run(&["-Z1"])).to_string();
                let list: Vec<_> = list.lines().filter(|f| f.ends_with(".wav") || f.ends_with(".ogg")).collect();
                // some from all over the pack, to keep the test short
                for f in list.iter().step_by(list.len() / 100 + 1) {
                    sounds.push((f.to_string(), run(&["-p", *f])));
                }
            }
            _ => {}
        }
    }
    let mut loaded = 0;
    for (i, (path, data)) in sounds.iter().enumerate() {
        let name = if path.ends_with(".wav") { "sound/a.wav" } else { "sound/a.ogg" };
        let (c, r) = file(data, name, 0, i as c_int % 3, i as u32, true, path);
        assert_eq!(c, r, "{path}");
        loaded += r;
    }
    eprintln!("{} sounds, {loaded} loaded", sounds.len());
}

/// cargo test --release -p xrs --features difftest --test sndmain_diff -- --ignored --nocapture bench
#[test]
#[ignore]
fn bench() {
    let _l = lock();
    for (which, what, n) in [(0, "S_Update, 24 entity and 150 static sounds", 3000), (1, "S_FindName, 400 sounds", 30000), (2, "S_StartSound", 20000), (3, "512 samples of a WAV file", 100000), (4, "512 samples of an 8-bit WAV file", 100000)] {
        let mut best = [f64::MAX; 2];
        unsafe {
            C_sndm_bench(which, 0);
            R_sndm_bench(which, 0);
            for _ in 0..25 {
                for (side, f) in [C_sndm_bench, R_sndm_bench].into_iter().enumerate() {
                    let t = Instant::now();
                    f(which, n);
                    best[side] = best[side].min(t.elapsed().as_nanos() as f64 / n as f64);
                }
            }
            C_sndm_benchend();
            R_sndm_benchend();
        }
        eprintln!("{what}: C {:.0} ns, Rust {:.0} ns, {:.2}x", best[0], best[1], best[0] / best[1]);
    }
}
