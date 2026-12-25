// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

//! src/rmain2/ against the original gl_rmain.c: random series of calls, with everything that reaches the rest of the
//! engine and OpenGL in a log. difftest/rmain2.rs and rmain2_scene.c have the C.
#![cfg(feature = "difftest")]

extern crate xrs;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Outcome {
    words: usize,
    used: usize,
    counts: [u64; 28],
}

type Run = unsafe extern "C" fn(u64, *mut u8, usize, *mut u64, usize, *mut Outcome);
extern "C" {
    fn C_rmain2_run(seed: u64, arena: *mut u8, size: usize, log: *mut u64, logsize: usize, result: *mut Outcome);
    fn R_rmain2_run(seed: u64, arena: *mut u8, size: usize, log: *mut u64, logsize: usize, result: *mut Outcome);
    fn C_rmain2_bench(what: i32, round: u64, memory: *mut u8, size: usize, log: *mut u64, logsize: usize) -> f64;
    fn R_rmain2_bench(what: i32, round: u64, memory: *mut u8, size: usize, log: *mut u64, logsize: usize) -> f64;
}

/// The scene lives in C globals, so one test at a time.
static SCENE: std::sync::Mutex<()> = std::sync::Mutex::new(());

const ARENA: usize = 256 << 20;
const LOG: usize = 16 << 20;

/// runs one side in the arena, which is all zero before and after
fn run(side: Run, seed: u64, arena: &mut [u64], log: &mut [u64]) -> (Vec<u64>, Outcome) {
    let mut c = Outcome::default();
    unsafe { side(seed, arena.as_mut_ptr() as *mut u8, ARENA, log.as_mut_ptr(), LOG, &mut c) };
    arena[..c.used / 8].fill(0);
    (log[..c.words].to_vec(), c)
}

fn name(tag: u64) -> String {
    format!("{}[{}]", String::from_utf8_lossy(&(tag as u32).to_le_bytes()), tag >> 32)
}

const COUNTS: [&str; 28] = [
    "programs", "programs that don't compile", "programs selected", "uniforms", "textures bound", "models drawn", "without a model", "animations", "cvars changed", "surface lists", "lightmaps", "world without sorted positions", "render targets made", "render targets reused", "textures freed", "quads",
    "ghosts", "trivial copies", "scenes for water", "planes not on the screen", "water turned off", "cameras", "visible sets", "sorted", "decals", "entities with old decals", "entities with decals drawn", "too many triangles for a decal",
];

#[test]
fn random_scenes() {
    let _one = SCENE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut arena, mut log) = (vec![0u64; ARENA / 8], vec![0u64; LOG]);
    let scenes: u64 = std::env::var("XRS_SCENES").ok().and_then(|n| n.parse().ok()).unwrap_or(20000);
    let mut total = [[0u64; 28]; 2];
    let (mut wrong, mut failures) = (std::collections::BTreeSet::new(), 0);
    for seed in 1..=scenes {
        let (clog, c) = run(C_rmain2_run, seed, &mut arena, &mut log);
        let (rlog, r) = run(R_rmain2_run, seed, &mut arena, &mut log);
        let entries = |log: &[u64]| log.chunks_exact(2).map(|w| (w[0], w[1])).collect::<Vec<_>>();
        let (clog, rlog) = (entries(&clog), entries(&rlog));
        let first = clog.iter().zip(&rlog).position(|(a, b)| a != b);
        if let Some(i) = first.or((clog.len() != rlog.len()).then_some(clog.len().min(rlog.len()))) {
            // only the first of each kind
            let part = clog[..i].iter().rev().map(|w| name(w.0)).find(|n| n.starts_with(|c: char| c.is_uppercase())).unwrap_or_default();
            let at = |log: &[(u64, u64)]| log.get(i).copied().unwrap_or_default();
            let (a, b) = (at(&clog), at(&rlog));
            if wrong.insert((part.clone(), a.0, b.0)) {
                eprintln!("== seed {seed}, {part}, entry {i}: C {} {:x}, port {} {:x}", name(a.0), a.1, name(b.0), b.1);
                let before: Vec<String> = clog[i.saturating_sub(16)..i].iter().map(|w| format!("{} {:x}", name(w.0), w.1)).collect();
                eprintln!("== after {}", before.join(", "));
            }
            failures += 1;
            if wrong.len() >= 12 {
                break;
            }
        } else if c.used != r.used {
            panic!("seed {seed}: C uses {} bytes, port {}", c.used, r.used);
        }
        for (t, c) in total.iter_mut().zip([c, r]) {
            for (t, n) in t.iter_mut().zip(c.counts) {
                *t += n;
            }
        }
    }
    assert!(failures == 0, "{failures} scenes differ");
    for (i, name) in COUNTS.iter().enumerate() {
        println!("{name}: C {}, port {}", total[0][i], total[1][i]);
        // the port sets a uniform only if it changes, and doesn't call the C's sort
        assert!(if i == 3 { total[1][i] <= total[0][i] } else { i == 23 || total[1][i] == total[0][i] }, "{name}");
        assert!(total[1][i] > 0 || i == 23 || scenes < 1000, "never: {name}");
    }
}

#[test]
#[ignore]
fn bench() {
    let _one = SCENE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut arena, mut log) = (vec![0u64; ARENA / 8], vec![0u64; LOG]);
    let labels = [
        "generic and depth programs x1000", "one of 32 programs x1000", "R_DrawModels x10, 100 entities", "R_DrawModelSurfaces x5, world, 20000 surfaces", "R_SetupView and view vectors x1000", "bloom, motion blur and blend x100", "64 decals", "aging and drawing decals x5",
        "fog height, 128 layers", "normalization cube", "fog table", "R_SortEntities, 100",
    ];
    for (what, label) in labels.iter().enumerate() {
        let (mut best, mut sum) = ([f64::MAX; 2], [0.0; 2]);
        const ROUNDS: u64 = 60;
        for round in 0..ROUNDS * 2 {
            // in turn, and each first as often as the other
            let side = ((round ^ round >> 1) & 1) as usize;
            arena[..32 << 17].fill(0);
            let time = unsafe { [C_rmain2_bench, R_rmain2_bench][side](what as i32, round / 2, arena.as_mut_ptr() as *mut u8, ARENA, log.as_mut_ptr(), LOG) };
            best[side] = best[side].min(time);
            sum[side] += time;
        }
        let us = |t: f64| t * 1e6;
        println!("{label}: least C {:.2} us, port {:.2} us; average C {:.2} us, port {:.2} us; {:.2} times as fast", us(best[0]), us(best[1]), us(sum[0]) / ROUNDS as f64, us(sum[1]) / ROUNDS as f64, sum[0] / sum[1]);
    }
}
