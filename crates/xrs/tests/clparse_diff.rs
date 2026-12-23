// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Networking: netconn.c, lhnet.c's addresses, hmac.c and mdfour.c as they were (netref_*) against the same files with
//! Messages of the server and demos: cl_parse.c and cl_demo.c as they were (clpref_*) against the same files with the
//! port (clpxrs_*). The drivers in difftest/clparse_harness.c run both on the same random input: messages of every
//! type in every protocol, whole, cut and corrupt. Their logs hold every call into the engine with its arguments, all
//! console output, every reply to the server, and after every message a hash of the client's state.
#![cfg(feature = "difftest")]

use std::ffi::c_int;
use std::time::Instant;
use xrs::clparse::demo::{summary, Run};

type Fuzz = unsafe extern "C" fn(u64, c_int);

macro_rules! both {
    ($($reference:ident $port:ident ($($a:ident: $t:ty),*);)*) => {
        extern "C" { $(fn $reference($($a: $t),*); fn $port($($a: $t),*);)* }
    };
}
both! {
    clpref_clp_fuzz_messages clpxrs_clp_fuzz_messages(seed: u64, rounds: c_int);
    clpref_clp_fuzz_download clpxrs_clp_fuzz_download(seed: u64, rounds: c_int);
    clpref_clp_fuzz_quakeworld clpxrs_clp_fuzz_quakeworld(seed: u64, rounds: c_int);
    clpref_clp_fuzz_benchmark clpxrs_clp_fuzz_benchmark(seed: u64, rounds: c_int);
    clpref_clp_demo_record clpxrs_clp_demo_record(seed: u64, messages: c_int, out: *mut *const u8, size: *mut usize);
    clpref_clp_demo_play clpxrs_clp_demo_play(seed: u64, data: *const u8, size: usize, timedemo: c_int);
    clpref_clp_bench_setup clpxrs_clp_bench_setup(protocol: c_int, kind: c_int);
    clpref_clp_bench_run clpxrs_clp_bench_run();
    clpref_clp_bench_demo clpxrs_clp_bench_demo();
}

extern "C" {
    static mut clpref_clp_verbose: c_int;
    static mut clpxrs_clp_verbose: c_int;
    fn clpref_clp_log_take(p: *mut *const u8) -> usize;
    fn clpxrs_clp_log_take(p: *mut *const u8) -> usize;
}

/// the engine's globals exist once per copy
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

unsafe fn logs() -> (&'static [u8], &'static [u8]) {
    let take = |f: unsafe extern "C" fn(*mut *const u8) -> usize| {
        let mut p = std::ptr::null();
        let n = f(&mut p);
        std::slice::from_raw_parts(p, n)
    };
    (take(clpref_clp_log_take), take(clpxrs_clp_log_take))
}

fn difference(a: &[u8], b: &[u8]) -> Option<String> {
    if a == b {
        return None;
    }
    let at = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
    let show = |s: &[u8]| String::from_utf8_lossy(&s[at.saturating_sub(1500)..(at + 300).min(s.len())]).into_owned();
    Some(format!("byte {at} of {} and {}:\n--- C\n{}\n--- Rust\n{}", a.len(), b.len(), show(a), show(b)))
}

/// Runs `f` (both copies on the same input) and compares the logs; what isn't in one of them yet is left in `wanted`.
unsafe fn check(name: &str, seed: u64, wanted: &mut Vec<&str>, f: impl Fn()) {
    f();
    let (a, b) = logs();
    assert!(!a.is_empty());
    if let Some(mut text) = difference(a, b) {
        // again, with all of the state in the log
        clpref_clp_verbose = 1;
        clpxrs_clp_verbose = 1;
        f();
        let (a, b) = logs();
        text += &difference(a, b).unwrap_or_default();
        clpref_clp_verbose = 0;
        clpxrs_clp_verbose = 0;
        panic!("{name} seed {seed}, {text}");
    }
    if !wanted.is_empty() {
        let text = String::from_utf8_lossy(a);
        wanted.retain(|w| !text.contains(w));
    }
}

fn compare(name: &str, reference: Fuzz, port: Fuzz, seeds: u64, rounds: c_int, wanted: &[&str]) {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut missing = wanted.to_vec();
    for seed in 0..seeds {
        unsafe {
            check(name, seed, &mut missing, || {
                reference(seed, rounds);
                port(seed, rounds);
            })
        }
    }
    assert!(missing.is_empty(), "{name}: never seen: {missing:?}");
}

#[test]
fn messages_match() {
    let wanted = [
        "Illegible server message", "Bad server message", "Bad QW server message", "invalid QW service command", "packet dump: ", ":entity ", "<unknown>", "END OF MESSAGE(-1)", ":fast update(", "------------------",
        "server to client keepalive", "Server disconnected", "svc_updatestat: ", "unrecognized protocol number", "MAX_EDICTS", "invalid client index", "Received signon", "CL_SignonReply: 4", "svc_lightstyle: invalid", "svc_precache: index",
        "Mod_ForName(\"missing.mdl\") failed", "S_PrecacheSound(\"missing.wav\") failed", "Too many static entities", "static entity without model", "invalid entity number", "beam list overflow!", "sound_num", "bad type", "D:--- cl.time < ", "D:--- cl.time > ",
        "set cl_nettimesyncboundmode", "Client ping times:", "didn't match", "ping reply but empty", "logfile darkplaces_iplog.txt", "Server sent a precache name of", "Bad maxclients", "Server protocol is ", "server gamedir is ", "unable to switch", "bad player number",
        "Auto-recording to", "Too many players", "src string unterminated", "SERVERINFO:", "invalid client slot", "cd pause", "cd resume", "cd ", "File not found.", "corrupt download message", "with no download active", "explosion2", "cube", "rain", "effect", "trail", "light", "hexdump", "inserttext", "execute 4 \"help\"",
        "hidelmp", "showlmp", "sky \"", "center \"", "vm_center ", "stuff ", "stopsound", "intermission 3", "print ", "parse particle", "parse damage", "quake entity", "frame5", "frame4", "frame ", "frameqw", "csqc ", "player ",
    ];
    // (cl.maxclients can't be too large: a byte)
    let wanted: Vec<&str> = wanted.into_iter().filter(|w| *w != "Too many players").collect();
    compare("messages", clpref_clp_fuzz_messages, clpxrs_clp_fuzz_messages, 300, 600, &wanted);
}

#[test]
fn downloads_match() {
    let wanted = [
        "Downloaded \"dlcache/", "Downloaded \"x.pk3\"", "rescan", "is corrupt (", "is corrupt (see above!)", "Inflated download", "Cannot inflate", "Buffered \"dlcache/csprogs.dat", "aborted", "bogus information", "Malformed cl_downloadfinished", "corrupt download message",
        "forward sv_startdownload", "write file dlcache/",
    ];
    compare("download", clpref_clp_fuzz_download, clpxrs_clp_fuzz_download, 150, 200, &wanted);
}

#[test]
fn quakeworld_signon_matches() {
    let wanted = ["Checking models...", "Checking sounds...", "Checking skins...", "Downloading skins/", "Downloading sound/", "Downloading progs/", "Downloaded \"", "Unknown download type.", "File not found.", "could not be found or downloaded", "setinfo pmodel", "corrupt download message"];
    compare("quakeworld", clpref_clp_fuzz_quakeworld, clpxrs_clp_fuzz_quakeworld, 150, 400, &wanted);
}

/// Each copy records a demo (the files must be the same), and plays the one of the other.
#[test]
fn demos_match() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut missing = vec!["Completed demo", "Completed and deleted", "cut ", "disconnect 0", "disconnect 1", "cbuf_execute", "Demo message (", "Demo paused", "one-second fps min/avg/max", "signon 4"];
    let record = |seed, record: unsafe extern "C" fn(u64, c_int, *mut *const u8, *mut usize)| unsafe {
        let (mut p, mut n) = (std::ptr::null(), 0);
        record(seed, 80, &mut p, &mut n);
        std::slice::from_raw_parts(p, n).to_vec()
    };
    for seed in 0..400u64 {
        let (mut a, mut b) = (record(seed, clpref_clp_demo_record), record(seed, clpxrs_clp_demo_record));
        unsafe {
            let (x, y) = logs();
            if let Some(d) = difference(x, y) {
                panic!("recording, seed {seed}, {d}");
            }
            let text = String::from_utf8_lossy(x);
            missing.retain(|w| !text.contains(w));
            assert!(a == b, "recorded files, seed {seed}");
            assert!(a.starts_with(b"-1\n"));
            // messages of the client, a message that is too long, and endings that the C never got over
            let mut hurt = |change: &dyn Fn(&mut Vec<u8>)| {
                change(&mut a);
                change(&mut b);
            };
            match seed % 11 {
                1 => hurt(&|d| for size in [0x80000000u32, 0x80000005] { d.splice(3..3, [&size.to_le_bytes()[..], &[7; 12], &vec![9; (size & 0xff) as usize]].concat()); }),
                2 => hurt(&|d| d.extend([&0x80000100u32.to_le_bytes()[..], &[7; 12]].concat())),
                3 => hurt(&|d| d.extend([&70000u32.to_le_bytes()[..], &[7; 12]].concat())),
                4 => hurt(&|d| { d.splice(3..3, [&70000u32.to_le_bytes()[..], &[7; 12]].concat()); }),
                5 => hurt(&|d| { d.splice(0..2, *b"1-2"); }),
                6 => hurt(&|d| { d.truncate(2); }),
                7 => hurt(&|d| d.extend([0; 16])),
                _ => {}
            }
            check("playing", seed, &mut missing, || {
                clpref_clp_demo_play(seed, b.as_ptr(), b.len(), (seed % 4 == 0) as c_int);
                clpxrs_clp_demo_play(seed, a.as_ptr(), a.len(), (seed % 4 == 0) as c_int);
            });
        }
    }
    assert!(missing.is_empty(), "never seen: {missing:?}");
}

#[test]
fn benchmark_statistics_match() {
    compare("statistics", clpref_clp_fuzz_benchmark, clpxrs_clp_fuzz_benchmark, 20, 100, &["MIN: ", "MED: ", "MAX: "]);
}

#[test]
fn summary_of_runs() {
    let run = |n: i32| Run { frames: n, time: n as f64, totalfpsavg: -n as f64, fpsmin: 1.0, fpsavg: 2.0, fpsmax: n as f64 * 2.0 };
    let [worst, median, best] = summary(&mut [run(4), run(1), run(3), run(10)]);
    assert_eq!((worst.frames, median.frames, best.frames), (1, 3, 10));
    assert_eq!((worst.time, median.time, best.time), (10.0, 3.5, 1.0));
    assert_eq!((worst.fpsmax, median.fpsmax, best.fpsmax), (2.0, 7.0, 20.0));
}

/// fastest of many alternating runs, in ns per item
fn bench(name: &str, runs: usize, items: usize, reference: impl Fn(), port: impl Fn()) {
    let (mut c, mut r) = (f64::MAX, f64::MAX);
    for _ in 0..runs {
        for (f, best) in [(&reference as &dyn Fn(), &mut c), (&port, &mut r)] {
            let t = Instant::now();
            f();
            *best = best.min(t.elapsed().as_nanos() as f64 / items as f64);
        }
    }
    println!("{name:40} C {c:9.1} ns  Rust {r:9.1} ns  C/Rust {:.2}", c / r);
}

#[test]
#[ignore]
fn benchmark() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let kinds = [("message of a game, DP7", 2, 0, 2000), ("message of a game, Quake", 11, 0, 2000), ("40 effects and sounds, DP7", 2, 1, 2000), ("download of 1000 bytes", 2, 2, 2000), ("serverinfo, 1800 names", 2, 3, 1)];
    for (name, protocol, kind, items) in kinds {
        unsafe {
            clpref_clp_bench_setup(protocol, kind);
            clpxrs_clp_bench_setup(protocol, kind);
            bench(name, 300, items, || clpref_clp_bench_run(), || clpxrs_clp_bench_run());
            if kind == 0 {
                bench("  written to a demo and read", 300, items, || clpref_clp_bench_demo(), || clpxrs_clp_bench_demo());
            }
        }
    }
}
