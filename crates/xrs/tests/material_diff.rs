// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later)

//! src/material/ against the original C (difftest/material.rs): both draw the same random scenes, and the state of
//! OpenGL at every draw call, everything passed to the engine and all state written must be the same.
#![cfg(feature = "difftest")]

use xrs as _;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct Counts {
    words: usize,
    used: usize,
    uniformcalls: u64,
    bindcalls: u64,
    draws: u64,
    batches: u64,
}

type Run = unsafe extern "C" fn(u64, *mut u8, usize, *mut u64, usize, *mut Counts);
type Bench = unsafe extern "C" fn(i32, i32, i32, i32, *mut u8, usize, *mut Counts);
extern "C" {
    fn C_material_run(seed: u64, arena: *mut u8, size: usize, log: *mut u64, logsize: usize, result: *mut Counts);
    fn R_material_run(seed: u64, arena: *mut u8, size: usize, log: *mut u64, logsize: usize, result: *mut Counts);
    fn C_material_bench(frames: i32, surfaces: i32, materials: i32, what: i32, arena: *mut u8, size: usize, result: *mut Counts);
    fn R_material_bench(frames: i32, surfaces: i32, materials: i32, what: i32, arena: *mut u8, size: usize, result: *mut Counts);
}

/// The scene lives in C globals, so one test at a time.
static SCENE: std::sync::Mutex<()> = std::sync::Mutex::new(());

const ARENA: usize = 16 << 20;
const LOG: usize = 32 << 20;

/// a side's own memory for its results; both sides run in the same arena
struct Side {
    arena: Vec<u64>,
    log: Vec<u64>,
}

fn run(side: Run, seed: u64, arena: &mut [u64], log: &mut [u64]) -> (Side, Counts) {
    let mut c = Counts::default();
    unsafe { side(seed, arena.as_mut_ptr() as *mut u8, ARENA, log.as_mut_ptr(), LOG, &mut c) };
    // (0, 0) are glUniform calls, which the port leaves out when they change nothing
    let log = log[..c.words].chunks_exact(2).filter(|w| w[0] != 0).flatten().copied().collect();
    (Side { arena: arena[..c.used / 8].to_vec(), log }, c)
}

fn name(tag: u64) -> String {
    format!("{}[{}]", String::from_utf8_lossy(&(tag as u32).to_le_bytes()), tag >> 32)
}

/// compares one scene; returns the number of calls of the C and the port
fn compare(seed: u64, arena: &mut [u64], log: &mut [u64]) -> (Counts, Counts) {
    let (c, cc) = run(C_material_run, seed, arena, log);
    let (r, rc) = run(R_material_run, seed, arena, log);
    for (i, (a, b)) in c.log.chunks_exact(2).zip(r.log.chunks_exact(2)).enumerate() {
        if a != b {
            for w in c.log.chunks_exact(2).take(i).rev().take(400).filter(|w| name(w[0]).starts_with(|c: char| c.is_uppercase()) || name(w[0]).starts_with("draw")).take(3) {
                eprintln!("after {} {:x}", name(w[0]), w[1]);
            }
            panic!("seed {seed}, entry {i}: C {} {:x}, port {} {:x}", name(a[0]), a[1], name(b[0]), b[1]);
        }
    }
    assert_eq!(c.log.len(), r.log.len(), "seed {seed}: length of the log");
    assert_eq!(cc.used, rc.used, "seed {seed}");
    if let Some(i) = (0..c.arena.len()).find(|&i| c.arena[i] != r.arena[i]) {
        panic!("seed {seed}: memory at {}: C {:x}, port {:x}", i * 8, c.arena[i], r.arena[i]);
    }
    assert_eq!((cc.draws, cc.batches), (rc.draws, rc.batches), "seed {seed}");
    assert!(rc.uniformcalls <= cc.uniformcalls && rc.bindcalls <= cc.bindcalls, "seed {seed}: more calls than the C");
    (cc, rc)
}

fn scenes() -> u64 {
    std::env::var("XRS_SCENES").ok().and_then(|n| n.parse().ok()).unwrap_or(4000)
}

#[test]
fn random_scenes() {
    let _one = SCENE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut arena, mut log) = (vec![0u64; ARENA / 8], vec![0u64; LOG]);
    let mut total = [0u64; 5];
    for seed in 1..=scenes() {
        let (c, r) = compare(seed, &mut arena, &mut log);
        for (t, n) in total.iter_mut().zip([c.draws, c.uniformcalls, r.uniformcalls, c.bindcalls, r.bindcalls]) {
            *t += n;
        }
    }
    println!("{} draws; glUniform: C {}, port {}; texture binds: C {}, port {}", total[0], total[1], total[2], total[3], total[4]);
    assert!(total[0] > scenes() * 10, "the scenes draw too little");
}

/// what the two sides call in frames like those of the game
#[test]
fn calls_saved() {
    let _one = SCENE.lock().unwrap_or_else(|e| e.into_inner());
    let mut arena = vec![0u64; ARENA / 8];
    let frames = 10;
    let mut calls = |f: Bench| {
        let mut c = Counts::default();
        // the first frames link the programs and set everything
        unsafe {
            f(1, 3000, 80, 0, arena.as_mut_ptr() as *mut u8, ARENA, &mut c);
            f(frames, 3000, 80, 0, arena.as_mut_ptr() as *mut u8, ARENA, &mut c);
        }
        c
    };
    let (c, r) = (calls(C_material_bench), calls(R_material_bench));
    assert_eq!(c.draws, r.draws);
    println!("per frame: {} draws; glUniform: C {}, port {}; texture binds: C {}, port {}", c.draws / frames as u64, c.uniformcalls / frames as u64, r.uniformcalls / frames as u64, c.bindcalls / frames as u64, r.bindcalls / frames as u64);
    assert!(r.uniformcalls < c.uniformcalls);
}

#[test]
#[ignore]
fn bench() {
    let _one = SCENE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut a, mut b) = (vec![0u64; ARENA / 2], vec![0u64; ARENA / 2]);
    for (what, label, frames, surfaces, materials) in [(0, "frame, big map", 60, 12000, 150), (0, "frame, small map", 200, 2000, 60), (1, "RSurf_ActiveModelEntity", 30000, 500, 40), (3, "the same entity again", 30000, 500, 40), (2, "R_GetCurrentTexture", 1000, 2000, 60)] {
        let mut best = [f64::MAX; 2];
        for _ in 0..60 {
            for (i, (f, arena)) in [(C_material_bench as Bench, &mut a), (R_material_bench as Bench, &mut b)].into_iter().enumerate() {
                let mut c = Counts::default();
                let t = std::time::Instant::now();
                unsafe { f(frames, surfaces, materials, what, arena.as_mut_ptr() as *mut u8, ARENA * 4, &mut c) };
                best[i] = best[i].min(t.elapsed().as_secs_f64() / frames as f64);
            }
        }
        println!("{label}: C {:.2} us, port {:.2} us, {:.2} times as fast", best[0] * 1e6, best[1] * 1e6, best[0] / best[1]);
    }
}
