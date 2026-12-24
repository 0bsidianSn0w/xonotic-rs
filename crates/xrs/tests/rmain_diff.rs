// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

//! src/rmain/ against the original gl_rmain.c: random series of calls over several frames, with everything that
//! reaches the rest of the engine and OpenGL in a log. difftest/rmain.rs and rmain_scene.c have the C.
#![cfg(feature = "difftest")]

extern crate xrs;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Outcome {
    words: usize,
    used: usize,
    counts: [u64; 16],
}

type Run = unsafe extern "C" fn(u64, *mut u8, usize, *mut u64, usize, *mut Outcome);
type Bench = unsafe extern "C" fn(i32, i32, *mut u8, usize);
extern "C" {
    fn C_rmain_run(seed: u64, arena: *mut u8, size: usize, log: *mut u64, logsize: usize, result: *mut Outcome);
    fn R_rmain_run(seed: u64, arena: *mut u8, size: usize, log: *mut u64, logsize: usize, result: *mut Outcome);
    fn C_rmain_bench(what: i32, loops: i32, arena: *mut u8, size: usize);
    fn R_rmain_bench(what: i32, loops: i32, arena: *mut u8, size: usize);
    fn C_rmain_size(f: f32) -> usize;
}

/// The scene lives in C globals, so one test at a time.
static SCENE: std::sync::Mutex<()> = std::sync::Mutex::new(());

const ARENA: usize = 1 << 30;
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

const COUNTS: [&str; 16] = ["cvars raised", "stream buffers", "recycled buffers", "no stream buffer", "waits", "failed fences", "arrays set", "draws", "uniforms", "skin frames found", "skin frames made", "decals drawn", "skies", "warnings", "arrays off", "textures purged"];

#[test]
fn random_scenes() {
    let _one = SCENE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut arena, mut log) = (vec![0u64; ARENA / 8], vec![0u64; LOG]);
    let scenes: u64 = std::env::var("XRS_SCENES").ok().and_then(|n| n.parse().ok()).unwrap_or(4000);
    let mut total = [[0u64; 16]; 2];
    for seed in 1..=scenes {
        let (clog, cmemory, c) = run(C_rmain_run, seed, &mut arena, &mut log);
        let (rlog, rmemory, r) = run(R_rmain_run, seed, &mut arena, &mut log);
        for (i, (a, b)) in clog.chunks_exact(2).zip(rlog.chunks_exact(2)).enumerate() {
            if a != b {
                for w in clog.chunks_exact(2).take(i).rev().filter(|w| name(w[0]).starts_with(|c: char| c.is_uppercase())).take(1) {
                    eprintln!("in {}", name(w[0]));
                }
                for w in clog.chunks_exact(2).take(i).rev().take(8) {
                    eprintln!("after {} {:x}", name(w[0]), w[1]);
                }
                panic!("seed {seed}, entry {i}: C {} {:x}, port {} {:x}", name(a[0]), a[1], name(b[0]), b[1]);
            }
        }
        assert_eq!((clog.len(), c.used), (rlog.len(), r.used), "seed {seed}");
        if let Some(i) = (0..cmemory.len()).find(|&i| cmemory[i] != rmemory[i]) {
            panic!("seed {seed}: memory at {}: C {:x}, port {:x}", i * 8, cmemory[i], rmemory[i]);
        }
        for (t, c) in total.iter_mut().zip([c, r]) {
            for (t, n) in t.iter_mut().zip(c.counts) {
                *t += n;
            }
        }
    }
    for (i, name) in COUNTS.iter().enumerate() {
        println!("{name}: C {}, port {}", total[0][i], total[1][i]);
        // the port sets a uniform only if it changes
        assert!(if i == 8 { total[1][i] <= total[0][i] } else { total[1][i] == total[0][i] }, "{name}");
        assert!(total[1][i] > 0 || scenes < 1000, "never: {name}");
    }
}

/// the conversion that decides the size of a buffer, over all kinds of floats
#[test]
fn sizes() {
    let mut bits = 0u32;
    loop {
        let f = f32::from_bits(bits);
        assert_eq!(unsafe { C_rmain_size(f) }, xrs::rmain::env::c_size(f), "{f:e}");
        let (next, end) = bits.overflowing_add(251);
        if end {
            break;
        }
        bits = next;
    }
}

#[test]
#[ignore]
fn bench() {
    let _one = SCENE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut a, mut b) = (vec![0u64; 1 << 20], vec![0u64; 1 << 20]);
    let labels = ["R_FrameData_Alloc x100", "R_BufferData_Store x100, 48 bytes", "Upload x100, same arrays", "Upload x100, two models", "Upload x100, generated", "RSurf_DrawBatch x100, 60 surfaces", "R_EntityMatrix x100", "ClearCache, 500 entities", "CacheVisibleEntities, 500", "R_DrawModelDecals, 500 without", "sky x10, 256 vertices", "R_SkinFrame_Find x256", "average color, 512x512", "the same with a palette"];
    for (what, label) in labels.iter().enumerate() {
        let loops = if what >= 12 { 2 } else { 100 };
        let mut best = [f64::MAX; 2];
        for _ in 0..100 {
            for (i, (f, arena)) in [(C_rmain_bench as Bench, &mut a), (R_rmain_bench as Bench, &mut b)].into_iter().enumerate() {
                let t = std::time::Instant::now();
                unsafe { f(what as i32, loops, arena.as_mut_ptr() as *mut u8, 8 << 20) };
                best[i] = best[i].min(t.elapsed().as_secs_f64() / loops as f64);
            }
        }
        println!("{label}: C {:.3} us, port {:.3} us, {:.2} times as fast", best[0] * 1e6, best[1] * 1e6, best[0] / best[1]);
    }
}
