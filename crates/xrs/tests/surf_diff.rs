// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

//! src/surf/ against the original gl_rsurf.c: random worlds, views, lights, lightmaps and stains, with everything that
//! reaches the rest of the engine in a log. difftest/surf.rs and surf_scene.c have the C.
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
    fn C_surf_run(seed: u64, arena: *mut u8, size: usize, log: *mut u64, logsize: usize, result: *mut Outcome);
    fn R_surf_run(seed: u64, arena: *mut u8, size: usize, log: *mut u64, logsize: usize, result: *mut Outcome);
    fn C_surf_bench(what: i32, loops: i32, arena: *mut u8, size: usize);
    fn R_surf_bench(what: i32, loops: i32, arena: *mut u8, size: usize);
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

const COUNTS: [&str; 16] = [
    "leafs seen", "portals looked at", "boxes traced", "triangles lit", "triangles casting shadows", "surfaces lit", "larger occluder trees", "lights with BIH", "portal visibility", "water planes",
    "shadow map batches", "light batches", "transparent surfaces", "lightmaps", "surfaces stained", "lights at NaN or infinity",
];

#[test]
fn random_scenes() {
    let _one = SCENE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut arena, mut log) = (vec![0u64; ARENA / 8], vec![0u64; LOG]);
    let scenes: u64 = std::env::var("XRS_SCENES").ok().and_then(|n| n.parse().ok()).unwrap_or(4000);
    let mut total = [[0u64; 16]; 2];
    for seed in 1..=scenes {
        let (clog, cmemory, c) = run(C_surf_run, seed, &mut arena, &mut log);
        let (rlog, rmemory, r) = run(R_surf_run, seed, &mut arena, &mut log);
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
        assert_eq!(total[1][i], total[0][i], "{name}");
        assert!(total[1][i] > 0 || scenes < 1000, "never: {name}");
    }
}

#[test]
#[ignore]
fn bench() {
    let _one = SCENE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut a, mut b) = (vec![0u64; 64 << 20], vec![0u64; 64 << 20]);
    let labels = [
        "world visibility, pvs", "the same, no pvs", "the same, portals", "light info", "light info, svbsp", "light info, BIH", "shadow map, 8000 surfaces", "light, 8000 surfaces", "1000 lightmaps", "20 stains",
        "water planes, 8000 surfaces",
    ];
    for (what, label) in labels.iter().enumerate() {
        let loops = if [4, 8, 9].contains(&what) { 1 } else { 10 };
        let mut best = [f64::MAX; 2];
        for _ in 0..60 {
            for (i, (f, arena)) in [(C_surf_bench as Bench, &mut a), (R_surf_bench as Bench, &mut b)].into_iter().enumerate() {
                let t = std::time::Instant::now();
                unsafe { f(what as i32, loops, arena.as_mut_ptr() as *mut u8, 512 << 20) };
                best[i] = best[i].min(t.elapsed().as_secs_f64() / loops as f64);
            }
        }
        println!("{label}: C {:.3} us, port {:.3} us, {:.2} times as fast", best[0] * 1e6, best[1] * 1e6, best[0] / best[1]);
    }
}
