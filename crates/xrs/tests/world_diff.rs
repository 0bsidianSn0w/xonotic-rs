// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The area grid: world.c as the original C, and with XRS_RUST on top of world.rs. The same random operations on both;
//! after each one the results, every link of every entity, the boxes, markers and statistics must be the same, and
//! now and then the heads of all cells. `bench` (ignored) compares the speed.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::Mutex;

type World = *mut c_void;
type Box3 = [[f32; 3]; 2];

/// one of the two builds of world.c with world_driver.c
struct Side {
    new: unsafe extern "C" fn(c_int, c_int) -> World,
    delete: unsafe extern "C" fn(World),
    grow: unsafe extern "C" fn(World, c_int),
    setsize: unsafe extern "C" fn(World, *const c_char, *const f32, *const f32, f32, c_int),
    setent: unsafe extern "C" fn(World, c_int, c_int, f32),
    setmarker: unsafe extern "C" fn(World, c_int),
    setnum: unsafe extern "C" fn(World, c_int),
    noprog: unsafe extern "C" fn(World),
    unlink: unsafe extern "C" fn(World, c_int),
    unlinkall: unsafe extern "C" fn(World),
    printstats: unsafe extern "C" fn(World),
    link: unsafe extern "C" fn(World, c_int, *const f32, *const f32, c_int),
    relink: unsafe extern "C" fn(World, c_int),
    linkinvalid: unsafe extern "C" fn(World, *const f32, *const f32),
    query: unsafe extern "C" fn(World, *const f32, *const f32, c_int, *mut c_int, c_int) -> c_int,
    dump: unsafe extern "C" fn(World, c_int, *mut c_int) -> c_int,
    printed: unsafe extern "C" fn() -> *const c_char,
    benchquery: unsafe extern "C" fn(*const World, c_int, *const f32, c_int) -> c_int,
    benchlink: unsafe extern "C" fn(*const World, c_int, *const f32, c_int, c_int),
}

macro_rules! side {
    ($name:ident: $($field:ident $symbol:ident($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        static $name: Side = {
            extern "C" { $(fn $symbol($(_: $arg),*) $(-> $ret)?;)* }
            Side { $($field: $symbol),* }
        };
    };
}
macro_rules! sides {
    ($($name:ident $new:ident $delete:ident $grow:ident $setsize:ident $setent:ident $setmarker:ident $setnum:ident $noprog:ident $unlink:ident $unlinkall:ident
       $printstats:ident $link:ident $relink:ident $linkinvalid:ident $query:ident $dump:ident $printed:ident $benchquery:ident $benchlink:ident;)*) => { $(
        side! { $name:
            new $new(c_int, c_int) -> World;
            delete $delete(World);
            grow $grow(World, c_int);
            setsize $setsize(World, *const c_char, *const f32, *const f32, f32, c_int);
            setent $setent(World, c_int, c_int, f32);
            setmarker $setmarker(World, c_int);
            setnum $setnum(World, c_int);
            noprog $noprog(World);
            unlink $unlink(World, c_int);
            unlinkall $unlinkall(World);
            printstats $printstats(World);
            link $link(World, c_int, *const f32, *const f32, c_int);
            relink $relink(World, c_int);
            linkinvalid $linkinvalid(World, *const f32, *const f32);
            query $query(World, *const f32, *const f32, c_int, *mut c_int, c_int) -> c_int;
            dump $dump(World, c_int, *mut c_int) -> c_int;
            printed $printed() -> *const c_char;
            benchquery $benchquery(*const World, c_int, *const f32, c_int) -> c_int;
            benchlink $benchlink(*const World, c_int, *const f32, c_int, c_int);
        }
    )* };
}
sides! {
    C world_C_test_new world_C_test_delete world_C_test_grow world_C_test_setsize world_C_test_setent world_C_test_setmarker world_C_test_setnum
      world_C_test_noprog world_C_test_unlink world_C_test_unlinkall world_C_test_printstats world_C_test_link world_C_test_relink
      world_C_test_linkinvalid world_C_test_query world_C_test_dump world_C_test_printed world_C_test_benchquery world_C_test_benchlink;
    R world_R_test_new world_R_test_delete world_R_test_grow world_R_test_setsize world_R_test_setent world_R_test_setmarker world_R_test_setnum
      world_R_test_noprog world_R_test_unlink world_R_test_unlinkall world_R_test_printstats world_R_test_link world_R_test_relink
      world_R_test_linkinvalid world_R_test_query world_R_test_dump world_R_test_printed world_R_test_benchquery world_R_test_benchlink;
}

// the driver has globals
static LOCK: Mutex<()> = Mutex::new(());

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545F4914F6CDD1D) >> 16
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn unit(&mut self) -> f32 {
        self.below(1 << 24) as f32 / (1 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }
    fn odd_float(&mut self) -> f32 {
        const ODD: [f32; 16] = [
            f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30, 3e9, -3e9, 2.7487789e11, -2.7487789e11, 2.7e11, -2.7e11, 0.0, -0.0, 1e-40, f32::MAX, f32::MIN,
        ];
        ODD[self.below(ODD.len())]
    }
}

/// what a run looks like
struct Kind {
    /// from the center of the world to its sides
    extent: f32,
    mingrid: f32,
    /// one in this many coordinates is an odd one (0: none)
    odd: usize,
    /// set the size also while something is linked
    stale: bool,
}

/// a box: mostly like an item or a player, sometimes a big trigger, on cell borders, inverted or very far away
fn random_box(r: &mut Rng, k: &Kind) -> Box3 {
    let e = k.extent * 1.02;
    let cell = (k.extent * 2.0 / 128.0).max(k.mingrid);
    let mut b = [[0f32; 3]; 2];
    let shape = r.below(16);
    for axis in 0..3 {
        // half of them near each other
        let mid = if shape & 1 != 0 { r.range(-e, e) } else { r.range(-3.0, 3.0) * cell };
        let half = match shape {
            0..=8 => r.range(0.0, 40.0),
            9 | 10 => r.range(0.0, 4.0) * cell,
            11 => r.range(0.0, e),
            12 => 0.0,
            13 => cell * r.below(4) as f32 * 0.5,
            14 => -r.range(0.0, 5.0) * cell,
            _ => r.range(0.0, 2.0) * cell,
        };
        let mid = if shape == 12 || shape == 13 { (mid / cell).round() * cell } else { mid };
        (b[0][axis], b[1][axis]) = (mid - half, mid + half);
    }
    if k.odd != 0 {
        for v in b.iter_mut().flatten() {
            if r.below(k.odd) == 0 {
                *v = r.odd_float();
            }
        }
    }
    b
}

/// both sides of one world
struct Pair {
    worlds: [World; 2],
    entities: usize,
    dumps: [Vec<c_int>; 2],
}

impl Pair {
    fn new(max: usize, limit: usize) -> Pair {
        // SAFETY: only allocates
        let worlds = [&C, &R].map(|s| unsafe { (s.new)(max as c_int, limit as c_int) });
        Pair { worlds, entities: max, dumps: [(); 2].map(|_| vec![0; 100 + limit * 60 + 2 * 128 * 128]) }
    }
    fn each<T>(&self, f: impl Fn(&Side, World) -> T) -> [T; 2] {
        [f(&C, self.worlds[0]), f(&R, self.worlds[1])]
    }
    fn compare(&mut self, heads: bool, what: &str) {
        for ((side, world), dump) in [&C, &R].into_iter().zip(self.worlds).zip(&mut self.dumps) {
            // SAFETY: there is room for all entities and heads
            let n = unsafe { (side.dump)(world, heads as c_int, dump.as_mut_ptr()) } as usize;
            assert!(n <= dump.len());
        }
        if let Some(i) = (0..self.dumps[0].len()).find(|&i| self.dumps[0][i] != self.dumps[1][i]) {
            panic!("{what}: int {i} of the dump is {} in C, {} in Rust", self.dumps[0][i], self.dumps[1][i]);
        }
        // SAFETY: a static string each
        let [c, rust] = self.each(|s, _| unsafe { CStr::from_ptr((s.printed)()).to_owned() });
        assert_eq!(c, rust, "{what}: printed");
    }
}

impl Drop for Pair {
    fn drop(&mut self) {
        // SAFETY: not used afterwards
        self.each(|s, w| unsafe { (s.delete)(w) });
    }
}

/// how often what a run should cover happened
#[derive(Default, Debug)]
struct Seen {
    found: usize,
    too_short: usize,
    freed: usize,
    several_cells: usize,
    outside: usize,
    not_linked: usize,
}

fn run(seed: u64, steps: usize, k: &Kind, seen: &mut Seen) {
    let r = &mut Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    for _ in 0..4 {
        r.next();
    }
    let limit = 90;
    let mut p = Pair::new(2 + r.below(60), limit);
    let center = [r.range(-1000.0, 1000.0), r.range(-1000.0, 1000.0), 0.0];
    let setsize = |p: &Pair, r: &mut Rng| {
        let mut b = [center.map(|c| c - k.extent), center.map(|c| c + k.extent)];
        if k.odd != 0 && r.below(3) == 0 {
            b[r.below(2)][r.below(3)] = r.odd_float();
        }
        let name = CString::new("maps/".repeat(1 + r.below(40))).unwrap();
        let extra = r.below(2) as c_int;
        // SAFETY: as in the engine
        p.each(|s, w| unsafe { (s.setsize)(w, name.as_ptr(), b[0].as_ptr(), b[1].as_ptr(), k.mingrid, extra) });
    };
    setsize(&p, r);
    p.compare(true, "first size");
    let mut boxes = vec![[[0f32; 3]; 2]; limit];
    for step in 0..steps {
        let what = r.below(100);
        let n = r.below(p.entities);
        let ent = n as c_int;
        // SAFETY (all): entity numbers are below the number of entities, lists have the size that is passed
        match what {
            0..=39 => {
                let b = random_box(r, k);
                boxes[n] = b;
                let solidnot = (r.below(4) != 0) as c_int;
                p.each(|s, w| unsafe { (s.link)(w, ent, b[0].as_ptr(), b[1].as_ptr(), solidnot) });
            }
            40..=44 => {
                p.each(|s, w| unsafe { (s.relink)(w, ent) });
            }
            45..=54 => {
                p.each(|s, w| unsafe { (s.unlink)(w, ent) });
            }
            55..=60 => {
                // free without unlinking too
                let (free, solid) = ((r.below(4) == 0) as c_int, r.below(3) as f32);
                p.each(|s, w| unsafe { (s.setent)(w, ent, free, solid) });
            }
            61 if r.below(4) == 0 => {
                p.each(|s, w| unsafe { (s.unlinkall)(w) });
            }
            62 if p.entities < limit - 1 => {
                if k.stale {
                    // UnlinkAll doesn't find everyone then, and in the C too they would keep pointers into the old memory
                    for ent in 0..p.entities as c_int {
                        p.each(|s, w| unsafe { (s.unlink)(w, ent) });
                    }
                    setsize(&p, r);
                }
                p.entities += 1 + r.below(limit - 1 - p.entities);
                p.each(|s, w| unsafe { (s.grow)(w, p.entities as c_int) });
            }
            63 if r.below(4) == 0 => {
                if !k.stale {
                    p.each(|s, w| unsafe { (s.unlinkall)(w) });
                }
                setsize(&p, r);
            }
            64 => {
                p.each(|s, w| unsafe { (s.printstats)(w) });
            }
            65 => {
                let marker = [0, -1, -5, c_int::MAX, c_int::MAX - 2, r.below(1000) as c_int][r.below(6)];
                p.each(|s, w| unsafe { (s.setmarker)(w, marker) });
            }
            66 => {
                let b = random_box(r, k);
                p.each(|s, w| unsafe { (s.linkinvalid)(w, b[0].as_ptr(), b[1].as_ptr()) });
            }
            67 => {
                let num = r.below(2) as c_int;
                p.each(|s, w| unsafe { (s.setnum)(w, num) });
            }
            _ => {
                // some around an entity, so that they find something
                let b = if r.below(2) == 0 { boxes[n] } else { random_box(r, k) };
                let maxlist = if r.below(3) == 0 { r.below(6) as c_int - 1 } else { limit as c_int };
                let results = p.each(|s, w| unsafe {
                    let mut out = vec![0; limit];
                    let num = (s.query)(w, b[0].as_ptr(), b[1].as_ptr(), maxlist, out.as_mut_ptr(), limit as c_int);
                    (num, out)
                });
                assert_eq!(results[0], results[1], "seed {seed} step {step}: C and Rust for {b:?}, room for {maxlist}");
                seen.found += results[0].0 as usize;
                seen.too_short += (results[0].0 > maxlist) as usize;
            }
        }
        let heads = step % 32 == 0 || step == steps - 1 || what == 61 || what == 63;
        p.compare(heads, &format!("seed {seed} step {step} operation {what} entity {n}"));
        if what <= 39 {
            // world 63 ints before the entities, 7 + 16 * 3 each
            let links = &p.dumps[0][WORLD_INTS + n * 55 + 7..][..48];
            seen.several_cells += (links[4] != -1) as usize;
            seen.not_linked += (links[1] == -1) as usize;
            let outside = p.dumps[0][WORLD_INTS - 2];
            seen.outside += (outside == 128 * 128 + ent * 16) as usize;
        } else if (55..=60).contains(&what) {
            seen.freed += 1;
        }
    }
}

/// name, mins, maxs, 3 statistics, 5 vectors, marker, the outside list's number, prev and next
const WORLD_INTS: usize = 32 + 6 + 3 + 15 + 1 + 3;

fn runs(seeds: u64, steps: usize, k: Kind) -> Seen {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut seen = Seen::default();
    for seed in 1..=seeds {
        run(seed, steps, &k, &mut seen);
    }
    println!("{seen:?}");
    let Seen { found, too_short, several_cells, outside, not_linked, freed } = seen;
    assert!([found, too_short, several_cells, outside, not_linked, freed].iter().all(|&n| n > 100), "{seen:?}");
    seen
}

#[test]
fn normal_map() {
    runs(60, 1500, Kind { extent: 4096.0, mingrid: 128.0, odd: 0, stale: false });
}

#[test]
fn large_map_small_cells() {
    runs(40, 1500, Kind { extent: 20000.0, mingrid: 16.0, odd: 0, stale: false });
}

#[test]
fn small_grid() {
    // cells of 8 units: most entities are in several cells or too big
    runs(40, 1500, Kind { extent: 300.0, mingrid: 8.0, odd: 0, stale: false });
}

#[test]
fn odd_numbers() {
    runs(80, 1500, Kind { extent: 4096.0, mingrid: 128.0, odd: 12, stale: false });
}

#[test]
fn sizes_without_a_grid() {
    // a cell size of 0 or less, NaN
    for mingrid in [0.0, -128.0, f32::NAN, f32::INFINITY] {
        let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for seed in 1..=10 {
            run(seed, 500, &Kind { extent: 1000.0, mingrid, odd: 12, stale: false }, &mut Seen::default());
            run(seed, 500, &Kind { extent: 0.0, mingrid, odd: 12, stale: false }, &mut Seen::default());
        }
    }
}

#[test]
fn size_set_while_linked() {
    runs(80, 1500, Kind { extent: 4096.0, mingrid: 128.0, odd: 0, stale: true });
}

#[test]
fn world_without_size_or_prog() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut p = Pair::new(4, 8);
    let b = [[-1e9f32; 3], [1e9f32; 3]];
    let query = |p: &Pair| {
        // SAFETY: room for 8
        let n = p.each(|s, w| unsafe { (s.query)(w, b[0].as_ptr(), b[1].as_ptr(), 8, [0; 8].as_mut_ptr(), 8) });
        assert_eq!(n, [0, 0]);
    };
    query(&p);
    p.compare(true, "no size");
    // SAFETY: as in the engine
    p.each(|s, w| unsafe {
        (s.setsize)(w, c"".as_ptr(), b[0].as_ptr(), b[1].as_ptr(), 128.0, 0);
        (s.noprog)(w);
    });
    query(&p);
    p.compare(true, "no program");
}

/// both ways to find the cells give the same
#[test]
#[cfg(target_arch = "x86_64")]
fn floors_with_and_without_sse2() {
    use xrs::world::cells;
    let r = &mut Rng(77);
    for i in 0..3_000_000 {
        let mut v = || match i % 4 {
            0 => f32::from_bits(r.next() as u32),
            1 => r.below(300) as f32 - 150.0,
            2 => r.range(-200.0, 200.0),
            _ => [2147483648.0f32, -2147483648.0, 2147483520.0, -2147483904.0, f32::NAN, -0.0, 8388607.5, -8388607.5][r.below(8)],
        };
        let (mins, maxs, bias) = ([v(), v(), 0.0, 0.0], [v(), v(), 0.0, 0.0], [v(), v(), 0.0]);
        for (bias, scale) in [([0.0; 3], [1.0; 3]), (bias, [0.25, 1.5, 1.0])] {
            let scalar = cells::floors(mins, maxs, &bias, &scale);
            assert_eq!(cells::sse2::floors(mins, maxs, &bias, &scale), scalar, "{mins:?} {maxs:?} {bias:?}");
            // what the C does, in double
            let c = ((mins[0] + bias[0]) * scale[0]) as f64;
            let c = if c.floor() >= -2147483648.0 && c < 2147483648.0 { c.floor() as i32 } else { i32::MIN };
            assert_eq!(scalar[0], c);
        }
    }
}

/// worlds like a map with items, players, shots and some large triggers; nanoseconds per call, minimum of alternating runs
#[test]
#[ignore]
fn bench() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    const N: usize = 20000;
    for (entities, worlds) in [(40, 1), (300, 1), (300, 32)] {
        let r = &mut Rng(5);
        let mut around = |half: f32| -> Box3 {
            let c = [r.range(-3500.0, 3500.0), r.range(-3500.0, 3500.0), r.range(-500.0, 500.0)];
            let h = [r.range(0.3, 1.0) * half, r.range(0.3, 1.0) * half, r.range(0.3, 1.0) * half];
            [[0, 1, 2].map(|i| c[i] - h[i]), [0, 1, 2].map(|i| c[i] + h[i])]
        };
        let pairs: Vec<Pair> = (0..worlds).map(|_| Pair::new(entities + 1, entities + 1)).collect();
        let small: Vec<Box3> = (0..N).map(|i| around(if i % 12 == 0 { 500.0 } else { 32.0 })).collect();
        for p in &pairs {
            // SAFETY: as in the engine
            p.each(|s, w| unsafe { (s.setsize)(w, c"".as_ptr(), [-4096f32; 3].as_ptr(), [4096f32; 3].as_ptr(), 128.0, 0) });
        }
        let handles = [0, 1].map(|side| pairs.iter().map(|p| p.worlds[side]).collect::<Vec<_>>());
        let first = (entities * worlds).min(N) as c_int;
        let queries: Vec<(&str, Vec<Box3>)> = [("player move", 40.0), ("short trace", 300.0), ("long trace", 2500.0), ("whole map", 9000.0)]
            .map(|(name, half)| (name, (0..N).map(|_| around(half)).collect()))
            .into();
        let time = |f: &dyn Fn(&Side, &Vec<World>)| {
            let mut best = [f64::MAX; 2];
            for _ in 0..12 {
                for (i, side) in [&C, &R].into_iter().enumerate() {
                    let t = std::time::Instant::now();
                    f(side, &handles[i]);
                    best[i] = best[i].min(t.elapsed().as_secs_f64());
                }
            }
            best
        };
        let show = |name: &str, best: [f64; 2], n: usize| {
            let [c, rust] = best.map(|t| t * 1e9 / n as f64);
            println!("{entities:4} entities {worlds:3} worlds  {name:12} C {c:8.1} ns  Rust {rust:8.1} ns  {:.2}x", c / rust);
        };
        let count = worlds as c_int;
        // SAFETY (all): N boxes, entity numbers up to `entities`
        let best = time(&|s, w| unsafe { (s.benchlink)(w.as_ptr(), count, small.as_ptr().cast(), N as c_int, entities as c_int) });
        show("link", best, N);
        // the same final state on both sides
        for (s, w) in [&C, &R].into_iter().zip(&handles) {
            unsafe { (s.benchlink)(w.as_ptr(), count, small.as_ptr().cast(), first, entities as c_int) };
        }
        for (name, boxes) in &queries {
            let n = if *name == "whole map" { N / 10 } else { N };
            let best = time(&|s, w| {
                std::hint::black_box(unsafe { (s.benchquery)(w.as_ptr(), count, boxes.as_ptr().cast(), n as c_int) });
            });
            show(name, best, n);
        }
    }
}
