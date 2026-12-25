// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Particles: src/particles against cl_particles.c. The whole of R_DrawParticles and R_DrawParticle_TransparentCallback
//! runs twice, as the original C and with the Rust linked in (difftest/particles.rs), on random particles of every
//! type, orientation and blend mode, random cvars and views, with free slots, particles not yet spawned, zero and
//! negative time steps. Compared: every byte of every particle, the slot counts, the vertices, and a log of every call
//! back into the engine with its arguments (traces, contents, stains, decals, queue, fog, light, GL state), and the
//! next rand(), so the number of rand() calls. PointInLeaf is not logged: it has no side effects and the Rust calls
//! it for fewer particles.
#![cfg(feature = "difftest")]

use std::ffi::c_int;
use xrs::sys::particle_t;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Log {
    kind: c_int,
    i: [c_int; 8],
    f: [f32; 8],
}

impl Log {
    fn bits(&self) -> (c_int, [c_int; 8], [u32; 8]) {
        (self.kind, self.i, self.f.map(bits))
    }
}

/// the bits of a float; which NaN it is is up to the compiler
fn bits(f: f32) -> u32 {
    if f.is_nan() {
        0x7fc00000
    } else {
        f.to_bits()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Setup {
    f: [f32; 24],
    i: [c_int; 16],
    time: f64,
    updatetime: f64,
}

extern "C" {
    fn xrs_pt_setup(s: *const Setup, tex: *const f32, palette: *const c_int, lighting: c_int, pvs: *const u8);
    fn xrs_pt_sim(rust: c_int, p: *const particle_t, num: c_int, freep: c_int, maxp: c_int, seed: u32, out: *mut particle_t, counts: *mut c_int, updatetime: *mut f64, log: *mut *const Log);
    fn xrs_pt_verts(rust: c_int, p: *const particle_t, list: *mut c_int, n: c_int, v: *mut f32, t: *mut f32, c: *mut f32, counts: *mut c_int, log: *mut *const Log);
    fn xrs_pt_bench_sim(rust: c_int, p: *const particle_t, num: c_int, rounds: c_int) -> f64;
    fn xrs_pt_bench_verts(rust: c_int, p: *const particle_t, list: *mut c_int, num: c_int, rounds: c_int) -> f64;
}

// so the linker finds the port the C glue calls
#[used]
static KEEP: (unsafe extern "C" fn(&xrs::particles::ParticleSim), unsafe extern "C" fn(&xrs::particles::ParticleVerts)) = (xrs::particles::xrs_particle_sim, xrs::particles::xrs_particle_verts);

/// the tests share the C side's globals and rand(): one at a time
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }
    fn n(&mut self, n: u32) -> u32 {
        (self.u() >> 8) % n
    }
    fn f(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * (self.u() as f32 / 4294967296.0)
    }
    fn chance(&mut self, n: u32) -> bool {
        self.n(n) == 0
    }
    fn v(&mut self, s: f32) -> [f32; 3] {
        [self.f(-s, s), self.f(-s, s), self.f(-s, s)]
    }
    fn pick(&mut self, a: &[f32]) -> f32 {
        a[self.n(a.len() as u32) as usize]
    }
}

const TIME: f64 = 123.456;

fn particle(r: &mut Rng) -> particle_t {
    let mut p: particle_t = unsafe { std::mem::zeroed() };
    let t = TIME as f32;
    p.sortorigin = r.v(1000.0);
    p.org = r.v(1000.0);
    p.vel = match r.n(8) {
        0 => [0.0; 3],
        1 => [0.0, 0.0, r.pick(&[5.0, -5.0, 0.1])],
        2 => r.v(0.2),
        3 => [r.pick(&[0.0, -0.0, 1e-30]), -0.0, r.pick(&[0.0, 1e-25, 3.0])],
        _ => r.v(500.0),
    };
    p.size = r.f(0.0, 20.0);
    p.alpha = if r.chance(20) { r.f(-5.0, 1.0) } else { r.f(0.0, 400.0) };
    p.stretch = r.pick(&[1.0, 1.0, 0.5, 3.0]);
    p.stainsize = r.f(0.0, 40.0);
    p.stainalpha = if r.chance(100) { 1e12 } else { r.f(0.0, 300.0) };
    p.sizeincrease = if r.chance(2) { 0.0 } else { r.f(-10.0, 30.0) };
    p.alphafade = r.f(0.0, 600.0);
    p.time2 = r.pick(&[0.0, 1.0, 3.0, 7.9, 7.99, 0.5, t, t + 1.0]);
    p.bounce = r.pick(&[0.0, 0.0, -1.0, 1.5, 1.0, 0.3]);
    p.gravity = r.pick(&[0.0, 0.0, 1.0, -0.3]);
    p.airfriction = r.pick(&[0.0, 0.0, 1.0, 5.0, -2.0, 200.0]);
    p.liquidfriction = r.pick(&[0.0, 0.0, 1.0, 4.0, -1.0, 200.0]);
    p.delayedspawn = if r.chance(10) { t + r.f(-0.01, 0.5) } else { t - r.f(0.0, 5.0) };
    p.die = if r.chance(20) { t - r.f(0.0, 1.0) } else { t + r.f(0.0, 9.0) };
    p.angle = if r.chance(3) { 0 } else { r.n(720) as i16 - 360 };
    p.spin = match r.n(4) {
        0 | 1 => 0,
        2 => -p.angle,
        _ => r.n(1000) as i16 - 500,
    };
    p.color = [r.u() as u8, r.u() as u8, r.u() as u8];
    p.qualityreduction = r.u() as u8;
    p.typeindex = if r.chance(8) { 0 } else { r.n(16) as u8 };
    p.blendmode = [0, 0, 1, 1, 2, 255][r.n(6) as usize];
    p.orientation = [0, 0, 1, 1, 2, 3, 4, 255][r.n(8) as usize];
    p.texnum = r.u() as u8;
    p.staincolor = [r.u() as u8, r.u() as u8, r.u() as u8];
    p.staintexnum = if r.chance(2) { -1 } else { r.n(66) as i8 - 2 };
    p
}

fn setup(r: &mut Rng) -> Setup {
    let mut s = Setup { f: [0.0; 24], i: [0; 16], time: TIME, updatetime: 0.0 };
    let dt = [0.01, 0.0, 0.004, 0.1, -0.5, 5.0, 1.0, 0.016][r.n(8) as usize];
    s.updatetime = TIME - dt;
    let on = |r: &mut Rng, n| (!r.chance(n)) as i32 as f32;
    s.f[0] = r.pick(&[1.0, 0.5, 2.0]); // alpha
    s.f[1] = r.pick(&[1.0, 0.7, 1.9]); // size
    s.f[2] = r.pick(&[4.0, 0.0, 400.0]); // nearclip min, max
    s.f[3] = r.pick(&[4.0, 32.0, 900.0]);
    s.f[4] = r.chance(4) as i32 as f32; // edges
    s.f[5] = on(r, 6); // draw
    s.f[6] = r.pick(&[1000.0, 200.0, 50.0]); // distance
    s.f[7] = on(r, 5); // collisions
    s.f[8] = 16.0;
    s.f[9] = on(r, 4); // decals
    s.f[10] = on(r, 2); // bloodsmears
    s.f[11] = 1.5;
    s.f[12] = r.pick(&[2.0, 1.7]);
    s.f[13] = r.pick(&[1.0, 0.3]);
    s.f[14] = r.chance(2) as i32 as f32; // visculling
    s.f[15] = on(r, 2);
    let o = r.v(800.0);
    s.f[16..19].copy_from_slice(&o);
    let a = r.v(1.5);
    s.f[19..22].copy_from_slice(&a);
    s.f[22] = r.pick(&[1.0, 0.8]);
    s.f[23] = r.pick(&[1.0, 0.6]);
    s.i[0] = (!r.chance(5)) as i32; // perspective
    s.i[1] = r.chance(3) as i32; // fog
    s.i[2] = r.chance(5) as i32; // novis
    s.i[3] = (!r.chance(8)) as i32; // world model
    s.i[4] = (!r.chance(8)) as i32; // its PointInLeaf
    s
}

unsafe fn apply(r: &mut Rng, s: &Setup, lighting: c_int) {
    let tex: Vec<f32> = (0..1024).map(|_| r.f(0.0, 1.0)).collect();
    let palette: Vec<c_int> = (0..256).map(|_| r.u() as c_int).collect();
    let pvs = r.u() as u64 | (r.u() as u64) << 32;
    xrs_pt_setup(s, tex.as_ptr(), palette.as_ptr(), lighting, pvs.to_ne_bytes().as_ptr());
}

fn bytes(p: &particle_t) -> [u32; 27] {
    unsafe { std::mem::transmute_copy::<particle_t, [u32; 27]>(p) }
}

unsafe fn logs(l: *const Log, n: c_int) -> Vec<(c_int, [c_int; 8], [u32; 8])> {
    if n == 0 {
        return vec![];
    }
    std::slice::from_raw_parts(l, n as usize).iter().map(|l| l.bits()).collect()
}

#[test]
fn simulation_matches() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(5);
    let mut kinds = [0u64; 32];
    let (mut kills, mut grown) = (0u64, 0u64);
    for round in 0..4000 {
        let mut parts: Vec<particle_t> = (0..r.n(300)).map(|_| particle(&mut r)).collect();
        if r.chance(4) {
            let n = parts.len();
            for p in &mut parts[n - n / 4..] {
                p.typeindex = 0;
            }
        }
        let num = parts.len() as c_int;
        let maxp = if r.chance(3) { num.max(1) } else { num + 100 };
        let freep = r.n(num as u32 + 2) as c_int;
        let s = setup(&mut r);
        let seed = r.u();
        unsafe {
            apply(&mut r, &s, 0);
            let mut res = vec![];
            for rust in 0..2 {
                let mut out = parts.clone();
                let (mut counts, mut upd, mut log) = ([0; 5], 0.0f64, std::ptr::null());
                xrs_pt_setup_time(&s);
                xrs_pt_sim(rust, parts.as_ptr(), num, freep, maxp, seed, out.as_mut_ptr(), counts.as_mut_ptr(), &mut upd, &mut log);
                res.push((counts, upd.to_bits(), logs(log, counts[4]), out.iter().map(bytes).collect::<Vec<_>>()));
            }
            let (a, b) = (&res[0], &res[1]);
            assert_eq!((a.0, a.1), (b.0, b.1), "round {round} counts {s:?}");
            // the Rust queues particles in blocks: the queue calls and all others are each in the C's order
            for queue in [false, true] {
                let of = |l: &'_ [(c_int, [c_int; 8], [u32; 8])]| l.iter().copied().filter(|l| (l.0 == 5) == queue).collect::<Vec<_>>();
                let (x, y) = (of(&a.2), of(&b.2));
                assert_eq!(x.len(), y.len(), "round {round}");
                for (k, (x, y)) in x.iter().zip(&y).enumerate() {
                    assert_eq!(x, y, "round {round} call {k} {s:?}");
                }
            }
            for k in 0..parts.len() {
                assert_eq!(a.3[k], b.3[k], "round {round} particle {k} {:?} {s:?}", parts[k]);
                kills += (parts[k].typeindex != 0 && a.3[k][25] as u8 == 0) as u64;
            }
            for l in &a.2 {
                kinds[l.0 as usize] += 1;
            }
            grown += (a.0[2] > maxp) as u64;
        }
    }
    assert!(kills > 10_000 && grown > 100, "kills {kills} grown {grown}");
    assert!(kinds[1] > 10_000 && kinds[2] > 10_000 && kinds[3] > 1000 && kinds[4] > 1000 && kinds[5] > 10_000, "{kinds:?}");
}

/// xrs_pt_setup also sets the clock, which R_DrawParticles moves: this resets only that
unsafe fn xrs_pt_setup_time(s: &Setup) {
    extern "C" {
        fn xrs_pt_clock(time: f64, updatetime: f64);
    }
    xrs_pt_clock(s.time, s.updatetime);
}

#[test]
fn vertices_match() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(9);
    let mut kinds = [0u64; 32];
    for round in 0..3000 {
        let parts: Vec<particle_t> = (0..300).map(|_| particle(&mut r)).collect();
        let n = [256, 1, 0, 7][r.n(4) as usize];
        let mut list: Vec<c_int> = (0..n).map(|_| r.n(300) as c_int).collect();
        let s = setup(&mut r);
        unsafe {
            let lighting = if r.chance(2) { r.u() as c_int } else { 0 };
            apply(&mut r, &s, lighting);
            let mut res = vec![];
            for rust in 0..2 {
                let (mut v, mut t, mut c) = (vec![0f32; 256 * 12], vec![0f32; 256 * 8], vec![0f32; 256 * 16]);
                let (mut counts, mut log) = ([0; 2], std::ptr::null());
                xrs_pt_verts(rust, parts.as_ptr(), list.as_mut_ptr(), n, v.as_mut_ptr(), t.as_mut_ptr(), c.as_mut_ptr(), counts.as_mut_ptr(), &mut log);
                let b = |a: Vec<f32>| a.into_iter().map(bits).collect::<Vec<_>>();
                res.push((counts, logs(log, counts[0]), b(v), b(t), b(c)));
            }
            let (a, b) = (&res[0], &res[1]);
            assert_eq!(a.0, b.0, "round {round}");
            for k in 0..256 {
                let what = |i: usize| format!("round {round} quad {k} {i} {:?} {s:?}", list.get(k).map(|&i| parts[i as usize]));
                assert_eq!(a.2[k * 12..][..12], b.2[k * 12..][..12], "vertex {}", what(0));
                assert_eq!(a.3[k * 8..][..8], b.3[k * 8..][..8], "texcoord {}", what(1));
                assert_eq!(a.4[k * 16..][..16], b.4[k * 16..][..16], "color {}", what(2));
            }
            assert!(a.1 == b.1, "round {round}: log {s:?}");
            for l in &a.1 {
                kinds[l.0 as usize] += 1;
            }
        }
    }
    assert!(kinds[6] > 1000 && kinds[7] > 1000 && kinds[8] > 1000 && kinds[18] > 1000, "{kinds:?}");
}

/// run with --release -- --ignored --nocapture. Particles as an Xonotic fight has them, `n` at a time
#[test]
#[ignore]
fn bench() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(3);
    let mut s = setup(&mut r);
    s.f[..16].copy_from_slice(&[1.0, 1.0, 4.0, 4.0, 0.0, 1.0, 2000.0, 1.0, 16.0, 1.0, 1.0, 1.5, 2.0, 1.0, 0.0, 1.0]);
    s.f[22] = 1.0;
    s.f[23] = 1.0;
    s.i = [0; 16];
    s.i[0] = 1;
    s.updatetime = TIME - 0.01;
    // (name, smoke, sparks, dead slots) in percent, collisions on the sparks
    for (name, smoke, spark, dead, bounce) in [("smoke", 100, 0, 0, false), ("sparks", 0, 100, 0, false), ("mixed", 60, 35, 5, true), ("mostly dead", 10, 10, 80, false)] {
        for n in [64usize, 512, 4096] {
            const TOTAL: usize = 32_768;
            let rounds = (TOTAL / n) as c_int; // short runs, so the minimum is of undisturbed ones
            let parts: Vec<particle_t> = (0..TOTAL)
                .map(|_| {
                    let mut p = particle(&mut r);
                    let k = r.n(100);
                    p.alpha = 200.0;
                    p.die = 1e9;
                    p.delayedspawn = 1.0;
                    p.vel = r.v(300.0);
                    p.liquidfriction = 0.0;
                    p.bounce = 0.0;
                    p.gravity = 1.0;
                    p.airfriction = 1.0;
                    if k < smoke {
                        (p.typeindex, p.orientation, p.blendmode) = (10, 0, 1);
                        p.gravity = 0.0;
                        p.spin = 20;
                        p.angle = 100;
                    } else if k < smoke + spark {
                        (p.typeindex, p.orientation, p.blendmode) = (3, 1, 1);
                        p.bounce = if bounce && r.chance(10) { 1.5 } else { 0.0 };
                    } else if k < smoke + spark + dead {
                        p.typeindex = 0;
                        (p.orientation, p.blendmode) = (0, 0);
                    } else {
                        (p.typeindex, p.orientation, p.blendmode) = (1, 0, 0);
                    }
                    p
                })
                .collect();
            let mut list: Vec<c_int> = (0..n as c_int).collect();
            for k in 0..n {
                list.swap(k, r.n(n as u32) as usize);
            }
            let mut best = [[f64::MAX; 2]; 2];
            unsafe {
                apply(&mut r, &s, 0);
                for _ in 0..300 {
                    for rust in 0..2 {
                        xrs_pt_setup_time(&s);
                        let t = xrs_pt_bench_sim(rust, parts.as_ptr(), n as c_int, rounds) * 1e9 / (rounds as f64 * n as f64);
                        best[0][rust as usize] = best[0][rust as usize].min(t);
                        let t = xrs_pt_bench_verts(rust, parts.as_ptr(), list.as_mut_ptr(), n as c_int, rounds) * 1e9 / (rounds as f64 * n as f64);
                        best[1][rust as usize] = best[1][rust as usize].min(t);
                    }
                }
            }
            // (the vertices are made 256 at a time)
            for (what, b) in [("sim", best[0]), ("verts", best[1])].into_iter().take(1 + (n >= 256) as usize) {
                println!("{name:12} {n:5} {what:5}: C {:6.2} ns, Rust {:6.2} ns per particle, C/Rust {:.2}", b[0], b[1], b[0] / b[1]);
            }
        }
    }
}
