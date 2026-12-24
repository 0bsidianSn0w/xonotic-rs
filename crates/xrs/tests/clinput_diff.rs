// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Input, movement prediction and move packets: src/clinput against cl_input.c. The engine's source runs twice, as the
//! original C and with the glue that calls the Rust (difftest/clinput.rs, clinput_harness.c), through the same random
//! games in every protocol. Compared after every frame: each packet with its rate, each trace and other call into the
//! engine with its arguments, in order, the whole history of moves, cl, buttons and mouse.
#![cfg(feature = "difftest")]

use std::collections::BTreeMap;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::sync::Mutex;

macro_rules! sides {
    ($($name:ident $c:ident $r:ident ($($a:ident: $t:ty),*) $(-> $ret:ty)?;)*) => {
        extern "C" {
            $(fn $c($($a: $t),*) $(-> $ret)?; fn $r($($a: $t),*) $(-> $ret)?;)*
        }
        $(unsafe fn $name(rust: bool, $($a: $t),*) $(-> $ret)? { if rust { $r($($a),*) } else { $c($($a),*) } })*
    };
}
sides! {
    setup clinref_test_setup clinxrs_test_setup(seed: u64, protocol: c_int, chaos: c_int);
    frame clinref_test_frame clinxrs_test_frame();
    log clinref_test_log clinxrs_test_log(len: *mut usize) -> *const u8;
    counts clinref_test_counts clinxrs_test_counts() -> *const c_uint;
    part clinref_test_part clinxrs_test_part(i: c_int, data: *mut *const c_void, len: *mut usize) -> *const c_char;
    smalltest clinref_test_smalltest clinxrs_test_smalltest();
    bench clinref_test_bench clinxrs_test_bench(what: c_int, rounds: c_int) -> f64;
}

/// msg::buffer calls it for a full buffer, which a move never makes
#[no_mangle]
unsafe extern "C" fn SZ_GetSpace(_: *mut c_void, _: c_int) -> *mut c_void {
    eprintln!("a packet overflowed");
    std::process::abort()
}

// so the linker finds the port the C glue calls
macro_rules! keep {
    ($($f:path),* $(,)?) => {
        #[used]
        static KEEP: [Keep; [$(stringify!($f)),*].len()] = [$(Keep($f as *const ())),*];
    };
}
struct Keep(#[allow(dead_code)] *const ());
unsafe impl Sync for Keep {}
use xrs::clinput::{buttons::*, input::*, movevars::*, replay::*, send::*};
keep!(
    xrs_cl_key_down, xrs_cl_key_up, xrs_cl_key_unstick, xrs_cl_key_state, xrs_cl_input, xrs_cl_update_move_vars, xrs_cl_playermove_frame,
    xrs_cl_movement_replay, xrs_cl_rotate_moves, xrs_cl_send_move, xrs_cl_new_frame_received
);

/// both engines are made of globals
static LOCK: Mutex<()> = Mutex::new(());

const PACKET: u32 = 1;
const TAGS: [&str; 14] = ["", "packet", "box trace", "line trace", "point trace", "cursor trace", "print", "CSQC event", "stop drift", "IN_Move", "can send", "disconnect", "state", "start drift"];

/// Where two pieces of memory differ. `nan`: a NaN equals any other (which one it is, is up to the compiler).
fn difference(c: &[u8], r: &[u8], nan: bool) -> Option<String> {
    if c == r {
        return None;
    }
    if c.len() != r.len() {
        return Some(format!("length: C {}, Rust {}\nC    {c:02x?}\nRust {r:02x?}", c.len(), r.len()));
    }
    let word = |b: &[u8], i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    for i in (0..c.len() / 4 * 4).step_by(4) {
        let (a, b) = (word(c, i), word(r, i));
        if a != b && !(nan && f32::from_bits(a).is_nan() && f32::from_bits(b).is_nan()) {
            return Some(format!("at byte {i} of {}: C {a:08x} ({:?}), Rust {b:08x} ({:?})", c.len(), f32::from_bits(a), f32::from_bits(b)));
        }
    }
    let tail = c.len() / 4 * 4;
    (c[tail..] != r[tail..]).then(|| format!("in the last bytes: C {:02x?}, Rust {:02x?}", &c[tail..], &r[tail..]))
}

/// Whether packets differ only in the signs of NaNs. Two protocols send view angles as floats, and once those are NaN (only
/// nonsense makes them so) the sign depends on the order in which a compiler puts the two sides of a sum.
fn only_nan_signs(c: &[u8], r: &[u8]) -> bool {
    let nan = |b: &[u8], last: usize| last >= 3 && f32::from_le_bytes(b[last - 3..=last].try_into().unwrap()).is_nan();
    c.len() == r.len() && (0..c.len()).all(|i| c[i] == r[i] || c[i] ^ r[i] == 0x80 && nan(c, i) && nan(r, i))
}

unsafe fn records<'a>(rust: bool) -> Vec<(u32, &'a [u8])> {
    let mut len = 0;
    let data = log(rust, &mut len);
    let mut rest = if len == 0 { &[][..] } else { std::slice::from_raw_parts(data, len) };
    let mut out = Vec::new();
    while !rest.is_empty() {
        let tag = u32::from_le_bytes(rest[..4].try_into().unwrap());
        let n = u32::from_le_bytes(rest[4..8].try_into().unwrap()) as usize;
        out.push((tag, &rest[8..8 + n]));
        rest = &rest[8 + n..];
    }
    out
}

unsafe fn compare(packets: &mut BTreeMap<usize, u32>) -> Result<(), String> {
    let (c, r) = (records(false), records(true));
    for (i, (a, b)) in c.iter().zip(&r).enumerate() {
        if a.0 != b.0 {
            return Err(format!("call {i}: C {}, Rust {}", TAGS[a.0 as usize], TAGS[b.0 as usize]));
        }
        if a.0 == PACKET && a.1 != b.1 && only_nan_signs(a.1, b.1) {
            println!("a NaN with another sign in a packet: {:02x?}", &a.1[24..]);
        } else if let Some(d) = difference(a.1, b.1, a.0 != PACKET) {
            return Err(format!("call {i}, {}: {d}", TAGS[a.0 as usize]));
        }
        if a.0 == PACKET {
            *packets.entry(a.1.len() - 24).or_default() += 1;
        }
    }
    if c.len() != r.len() {
        return Err(format!("C makes {} calls, Rust {}", c.len(), r.len()));
    }
    for i in 0.. {
        let (mut a, mut b, mut n) = (std::ptr::null(), std::ptr::null(), 0);
        let name = part(false, i, &mut a, &mut n);
        if name.is_null() {
            return Ok(());
        }
        part(true, i, &mut b, &mut n);
        let bytes = |p: *const c_void| std::slice::from_raw_parts(p as *const u8, n);
        if let Some(d) = difference(bytes(a), bytes(b), true) {
            return Err(format!("{}: {d}", CStr::from_ptr(name).to_str().unwrap()));
        }
    }
    unreachable!()
}

/// `seeds` games of 400 frames in each protocol
fn play(first: u64, seeds: u64, chaos: c_int) {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let start = *(counts(false) as *const [c_uint; 32]);
        for protocol in 0..16 {
            let mut packets = BTreeMap::new();
            // most games in the protocols that predict
            for seed in 0..if (1..=3).contains(&protocol) { seeds * 3 } else { seeds } {
                let seed = first + seed * 16 + protocol as u64;
                for rust in [false, true] {
                    setup(rust, seed, protocol, chaos);
                }
                for f in 0..400 {
                    frame(false);
                    frame(true);
                    if let Err(e) = compare(&mut packets) {
                        panic!("protocol {protocol} seed {seed} chaos {chaos} frame {f}: {e}");
                    }
                }
            }
            println!("protocol {protocol}: {} packets, sizes {:?}..{:?}", packets.values().sum::<u32>(), packets.keys().next(), packets.keys().last());
            // (nothing is sent in protocol 0 but download acknowledgements)
            assert!(protocol == 0 || packets.values().sum::<u32>() > 50 * seeds as u32, "hardly any packets");
        }
        let (c, r) = (*(counts(false) as *const [c_uint; 32]), *(counts(true) as *const [c_uint; 32]));
        assert_eq!(c, r);
        let n: Vec<u32> = c.iter().zip(start).map(|(a, b)| a - b).collect();
        println!("calls {:?}", TAGS.iter().zip(&n).skip(1).collect::<Vec<_>>());
        println!("predicted frames {}, CSQC moves on ground {}, in air {}, swimming {}, jumping out of water {}, crouched {}, split {}", n[20], n[21], n[22], n[23], n[24], n[25], n[26]);
        assert!(n[1..14].iter().all(|&n| n > 0) && n[20..27].iter().all(|&n| n > 0), "something never happened: {n:?}");
    }
}

/// what happens in a game
#[test]
fn games() {
    play(1, 24, 0);
}

/// traces with nonsense results, NaN and huge values
#[test]
fn nonsense() {
    play(100_000, 12, 6);
}

/// longer runs with other seeds: SEEDS=... FIRST=... cargo test ... -- --ignored more
#[test]
#[ignore]
fn more() {
    let var = |n: &str, d: u64| std::env::var(n).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let (first, seeds) = (var("FIRST", 1_000_000), var("SEEDS", 100));
    play(first, seeds, 0);
    play(first + 10_000_000, seeds, 20);
}

/// buttons in any state, physics settings with any value
#[test]
fn buttons_and_settings() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        for protocol in [2, 11, 12] {
            for rust in [false, true] {
                setup(rust, 7, protocol, 5);
            }
            for i in 0..20000 {
                smalltest(false);
                smalltest(true);
                if let Err(e) = compare(&mut BTreeMap::new()) {
                    panic!("protocol {protocol} round {i}: {e}");
                }
            }
        }
    }
}

/// The pointers of xrs_clinput_env_t are found by their place: both sides must name them in the same order.
#[test]
fn same_layout() {
    let words = |s: &str| s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>();
    fn between<'a>(s: &'a str, a: &str, b: &str) -> &'a str {
        let i = s.find(a).unwrap() + a.len();
        &s[i..i + s[i..].find(b).unwrap()]
    }
    let h = include_str!("../../../engine/xrs_clinput.h");
    let list = |name: &str| words(between(h, name, "\n\n")).into_iter().filter(|w| w != "X").collect::<Vec<_>>();
    let rs = include_str!("../src/clinput.rs");
    let rs = &rs[rs.find("\nenv! {").unwrap()..];
    assert_eq!(list("#define XRS_CLINPUT_CVARS(X)"), words(between(rs, "cvars {", "}")));
    assert_eq!(list("#define XRS_CLINPUT_BUTTONS(X)"), words(between(rs, "buttons {", "}")));
    let c: Vec<String> = between(h, "\tclient_state_t *client;", "}\n").lines().filter(|l| l.ends_with(';')).map(|l| words(l).pop().unwrap()).collect();
    let r: Vec<String> = between(rs, "globals {", "}").lines().filter_map(|l| l.split_once(':')).map(|(n, _)| n.trim().to_string()).collect();
    assert_eq!(r[0], "client");
    assert_eq!(c, r[1..]);
}

/// ns per call, the fastest of alternating rounds: cargo test ... -- --ignored bench --nocapture
#[test]
#[ignore]
fn bench_all() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for (what, name, rounds) in [(0, "CL_Input", 200_000), (1, "CL_ClientMovement_Replay, 20 moves", 3000), (2, "CL_SendMove with a packet", 50_000)] {
        let mut best = [f64::MAX; 2];
        for _ in 0..15 {
            for side in 0..2 {
                best[side] = best[side].min(unsafe { bench(side == 1, what, rounds) });
            }
        }
        println!("{name}: C {:.1} ns, Rust {:.1} ns, ratio {:.2}", best[0], best[1], best[0] / best[1]);
    }
}
