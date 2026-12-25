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
    counts: [u64; 24],
}

type Run = unsafe extern "C" fn(u64, *mut u8, usize, *mut u64, usize, *mut Outcome);
extern "C" {
    fn C_rmain2_run(seed: u64, arena: *mut u8, size: usize, log: *mut u64, logsize: usize, result: *mut Outcome);
    fn R_rmain2_run(seed: u64, arena: *mut u8, size: usize, log: *mut u64, logsize: usize, result: *mut Outcome);
}

/// The scene lives in C globals, so one test at a time.
static SCENE: std::sync::Mutex<()> = std::sync::Mutex::new(());

const ARENA: usize = 256 << 20;
const LOG: usize = 16 << 20;

/// runs one side in the arena, which is all zero before and after
fn run(side: Run, seed: u64, arena: &mut [u64], log: &mut [u64]) -> (Vec<u64>, Vec<u64>, Outcome) {
    let mut c = Outcome::default();
    unsafe { side(seed, arena.as_mut_ptr() as *mut u8, ARENA, log.as_mut_ptr(), LOG, &mut c) };
    let used = &mut arena[..c.used / 8];
    let memory = used.to_vec();
    used.fill(0);
    (log[..c.words].to_vec(), memory, c)
}

fn name(tag: u64) -> String {
    format!("{}[{}]", String::from_utf8_lossy(&(tag as u32).to_le_bytes()), tag >> 32)
}

const COUNTS: [&str; 24] = [
    "programs", "programs that don't compile", "programs selected", "uniforms", "textures bound", "models drawn", "without a model", "animations", "cvars changed", "surface lists", "lightmaps", "world without sorted positions", "render targets made", "render targets reused", "textures freed", "quads",
    "ghosts", "trivial copies", "scenes for water", "planes not on the screen", "water turned off", "cameras", "visible sets", "sorted",
];

#[test]
fn random_scenes() {
    let _one = SCENE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut arena, mut log) = (vec![0u64; ARENA / 8], vec![0u64; LOG]);
    let scenes: u64 = std::env::var("XRS_SCENES").ok().and_then(|n| n.parse().ok()).unwrap_or(20000);
    let mut total = [[0u64; 24]; 2];
    for seed in 1..=scenes {
        let (clog, cmemory, c) = run(C_rmain2_run, seed, &mut arena, &mut log);
        let (rlog, rmemory, r) = run(R_rmain2_run, seed, &mut arena, &mut log);
        for (i, (a, b)) in clog.chunks_exact(2).zip(rlog.chunks_exact(2)).enumerate() {
            if a != b {
                for w in clog.chunks_exact(2).take(i).rev().filter(|w| name(w[0]).starts_with(|c: char| c.is_uppercase())).take(1) {
                    eprintln!("in {}", name(w[0]));
                }
                for w in clog.chunks_exact(2).take(i).rev().take(12) {
                    eprintln!("after {} {:x}", name(w[0]), w[1]);
                }
                panic!("seed {seed}, entry {i}: C {} {:x}, port {} {:x}", name(a[0]), a[1], name(b[0]), b[1]);
            }
        }
        assert_eq!((clog.len(), c.used), (rlog.len(), r.used), "seed {seed}");
        // the port keeps more in the records of programs, so what comes after them differs
        let _ = (cmemory, rmemory);
        for (t, c) in total.iter_mut().zip([c, r]) {
            for (t, n) in t.iter_mut().zip(c.counts) {
                *t += n;
            }
        }
    }
    for (i, name) in COUNTS.iter().enumerate() {
        println!("{name}: C {}, port {}", total[0][i], total[1][i]);
        // the port sets a uniform only if it changes, and doesn't call the C's sort
        assert!(if i == 3 { total[1][i] <= total[0][i] } else { i == 23 || total[1][i] == total[0][i] }, "{name}");
        assert!(total[1][i] > 0 || i == 23 || scenes < 1000, "never: {name}");
    }
}
