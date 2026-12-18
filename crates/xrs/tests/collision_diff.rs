//! Line traces against brushes and triangles: the Rust port against the engine's original C, on random convex
//! brushes (static and moving), triangles of both windings, near-parallel and grazing lines, and edge cases.
#![cfg(feature = "difftest")]

use xrs::collision::{xrs_collision_traceline_brush, xrs_collision_traceline_triangle};
use xrs::sys::{colbrushf_t, colplanef_t, texture_t, trace_t};

extern "C" {
    fn C_Collision_TraceLineBrushFloat(t: *mut trace_t, s: *const f32, e: *const f32, a: *const colbrushf_t, b: *const colbrushf_t);
    fn C_Collision_TraceLineTriangleFloat(t: *mut trace_t, s: *const f32, e: *const f32, p0: *const f32, p1: *const f32, p2: *const f32, sc: i32, q3: i32, tex: *const texture_t);
}

const NUDGE: f32 = 0.03125;

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn f(&mut self, scale: f32) -> f32 {
        (self.u() as f32 / u32::MAX as f32 - 0.5) * scale
    }
    /// coordinates that often land on the grid (as map geometry does), so ties and exact zeros happen
    fn coord(&mut self, scale: f32) -> f32 {
        match self.u() % 4 {
            0 => (self.f(scale) / 8.0).round() * 8.0,
            1 => (self.f(scale)).round(),
            _ => self.f(scale),
        }
    }
    fn v(&mut self, scale: f32) -> [f32; 3] {
        [self.coord(scale), self.coord(scale), self.coord(scale)]
    }
}

fn bytes<T>(v: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v as *const T as *const u8, std::mem::size_of::<T>()) }
}

fn textures(n: usize) -> Vec<texture_t> {
    (0..n)
        .map(|i| {
            let mut t: texture_t = unsafe { std::mem::zeroed() };
            t.currentmaterialflags = if i % 3 == 0 { 0 } else { 1 << (i % 5) };
            t
        })
        .collect()
}

fn new_trace(rng: &mut Rng) -> trace_t {
    let mut t: trace_t = unsafe { std::mem::zeroed() };
    t.fraction = if rng.u() % 3 == 0 { rng.f(2.0).abs() as f64 } else { 1.0 };
    t.hitsupercontentsmask = if rng.u() % 8 == 0 { 2 } else { 1 | 4 };
    t.skipsupercontentsmask = if rng.u() % 8 == 0 { 4 } else { 0 };
    t.skipmaterialflagsmask = if rng.u() % 6 == 0 { 2 } else { 0 };
    t.startdepth = if rng.u() % 2 == 0 { 1e30 } else { rng.f(10.0) as f64 };
    t
}

fn planes(rng: &mut Rng, tex: &[texture_t], center: [f32; 3]) -> Vec<colplanef_t> {
    let mut p = Vec::new();
    // the 6 box planes, then some bevels
    let ext = [rng.f(256.0).abs() + 0.5, rng.f(256.0).abs() + 0.5, rng.f(256.0).abs() + 0.5];
    let mut push = |n: [f32; 3], d: f32, i: usize| {
        let mut pl: colplanef_t = unsafe { std::mem::zeroed() };
        pl.__bindgen_anon_1.normal_and_dist = [n[0], n[1], n[2], d];
        pl.texture = &tex[i % tex.len()];
        pl.q3surfaceflags = i as i32;
        p.push(pl);
    };
    for a in 0..3 {
        let mut n = [0f32; 3];
        n[a] = 1.0;
        push(n, center[a] + ext[a], a * 2);
        n[a] = -1.0;
        push(n, -(center[a] - ext[a]), a * 2 + 1);
    }
    for k in 0..(rng.u() % 5) as usize {
        let n = [rng.f(2.0), rng.f(2.0), rng.f(2.0)];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-3);
        let n = [n[0] / l, n[1] / l, n[2] / l];
        let d = n[0] * center[0] + n[1] * center[1] + n[2] * center[2] + rng.f(200.0).abs();
        push(n, d, 6 + k);
    }
    p
}

fn brush(planes: &mut [colplanef_t], supercontents: i32) -> colbrushf_t {
    let mut b: colbrushf_t = unsafe { std::mem::zeroed() };
    b.numplanes = planes.len() as i32;
    b.planes = planes.as_mut_ptr();
    b.supercontents = supercontents;
    b
}

#[test]
fn brush_traces_match() {
    let mut rng = Rng(777);
    let tex = textures(11);
    let mut hits = 0;
    for _ in 0..3000 {
        let center = rng.v(4096.0);
        let mut ps = planes(&mut rng, &tex, center);
        // moving brushes: the end planes are shifted (same count)
        let mut pe = ps.clone();
        if rng.u() % 4 == 0 {
            let shift = rng.f(64.0);
            for p in pe.iter_mut() {
                unsafe { p.__bindgen_anon_1.normal_and_dist[3] += shift };
            }
        }
        let sc = [1, 2, 4, 5][(rng.u() % 4) as usize];
        let bs = brush(&mut ps, sc);
        let be = brush(&mut pe, sc);
        for _ in 0..40 {
            // lines near, into, through and starting inside the brush, some axis aligned
            let s = match rng.u() % 3 {
                0 => [center[0] + rng.coord(300.0), center[1] + rng.coord(300.0), center[2] + rng.coord(300.0)],
                1 => [center[0] + rng.coord(1200.0), center[1] + rng.coord(1200.0), center[2] + rng.coord(1200.0)],
                _ => [center[0], center[1], center[2] + rng.coord(600.0)],
            };
            let mut e = [center[0] + rng.coord(1200.0), center[1] + rng.coord(1200.0), center[2] + rng.coord(1200.0)];
            if rng.u() % 5 == 0 {
                e = [s[0], s[1], e[2]];
            }
            let t0 = new_trace(&mut rng);
            let (mut tc, mut tr) = (t0, t0);
            // several brushes into one trace, as the BIH walk does
            for _ in 0..1 + rng.u() % 2 {
                unsafe {
                    C_Collision_TraceLineBrushFloat(&mut tc, s.as_ptr(), e.as_ptr(), &bs, &be);
                    xrs_collision_traceline_brush(&mut tr, s.as_ptr(), e.as_ptr(), &bs, &be, NUDGE);
                }
            }
            assert_eq!(bytes(&tc), bytes(&tr), "brush trace differs: {s:?} -> {e:?}");
            if tc.fraction < t0.fraction || tc.startsolid {
                hits += 1;
            }
        }
    }
    assert!(hits > 3000, "only {hits} hits");
}

#[test]
fn triangle_traces_match() {
    let mut rng = Rng(4242);
    let tex = textures(7);
    let mut hits = 0;
    for i in 0..200_000 {
        let c = rng.v(4096.0);
        let size = if i % 50 == 0 { 0.01 } else { 256.0 };
        let p0 = [c[0] + rng.coord(size), c[1] + rng.coord(size), c[2] + rng.coord(size)];
        let p1 = [c[0] + rng.coord(size), c[1] + rng.coord(size), c[2] + rng.coord(size)];
        let p2 = if i % 97 == 0 { p1 } else { [c[0] + rng.coord(size), c[1] + rng.coord(size), c[2] + rng.coord(size)] };
        let s = [c[0] + rng.coord(600.0), c[1] + rng.coord(600.0), c[2] + rng.coord(600.0)];
        let e = [c[0] + rng.coord(600.0), c[1] + rng.coord(600.0), c[2] + rng.coord(600.0)];
        let t0 = new_trace(&mut rng);
        let (mut tc, mut tr) = (t0, t0);
        let t = &tex[i % tex.len()];
        let sc = [1, 2, 4][i % 3] as i32;
        unsafe {
            C_Collision_TraceLineTriangleFloat(&mut tc, s.as_ptr(), e.as_ptr(), p0.as_ptr(), p1.as_ptr(), p2.as_ptr(), sc, 7, t);
            xrs_collision_traceline_triangle(&mut tr, s.as_ptr(), e.as_ptr(), p0.as_ptr(), p1.as_ptr(), p2.as_ptr(), sc, 7, t, NUDGE);
            // the other winding, into the same trace
            C_Collision_TraceLineTriangleFloat(&mut tc, s.as_ptr(), e.as_ptr(), p2.as_ptr(), p1.as_ptr(), p0.as_ptr(), sc, 9, t);
            xrs_collision_traceline_triangle(&mut tr, s.as_ptr(), e.as_ptr(), p2.as_ptr(), p1.as_ptr(), p0.as_ptr(), sc, 9, t, NUDGE);
        }
        assert_eq!(bytes(&tc), bytes(&tr), "triangle trace differs, case {i}");
        if tc.fraction < t0.fraction {
            hits += 1;
        }
    }
    assert!(hits > 500, "only {hits} hits");
}
