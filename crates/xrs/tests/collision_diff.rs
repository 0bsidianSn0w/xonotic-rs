// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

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

/// the C reference reads cvars (globals) that the tests set: one test at a time
static CVARS: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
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
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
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

extern "C" {
    fn C_Collision_TraceBrushBrushFloat(t: *mut trace_t, ts: *const colbrushf_t, te: *const colbrushf_t, os: *const colbrushf_t, oe: *const colbrushf_t);
}

/// a box brush (planes, points, edge directions), rotated about z by `angle` (0 keeps it axis aligned)
struct BoxBrush {
    planes: Vec<colplanef_t>,
    points: Vec<xrs::sys::colpointf_t>,
    edges: Vec<xrs::sys::colpointf_t>,
    brush: colbrushf_t,
}

fn box_brush(c: [f32; 3], x: [f32; 3], angle: f32, tex: &[texture_t], sc: i32, isaabb: bool, hasaabbplanes: bool) -> Box<BoxBrush> {
    let (s, co) = angle.sin_cos();
    let axes = [[co, s, 0.0], [-s, co, 0.0], [0.0, 0.0, 1.0f32]];
    let mut planes = Vec::new();
    for a in 0..3 {
        for sgn in [1f32, -1.0] {
            let n = [axes[a][0] * sgn, axes[a][1] * sgn, axes[a][2] * sgn];
            let mut pl: colplanef_t = unsafe { std::mem::zeroed() };
            pl.__bindgen_anon_1.normal_and_dist = [n[0], n[1], n[2], n[0] * c[0] + n[1] * c[1] + n[2] * c[2] + x[a]];
            pl.texture = &tex[(a * 2 + (sgn < 0.0) as usize) % tex.len()];
            pl.q3surfaceflags = (a * 2) as i32;
            planes.push(pl);
        }
    }
    let mut points = Vec::new();
    for i in 0..8 {
        let sg = [if i & 1 != 0 { 1f32 } else { -1.0 }, if i & 2 != 0 { 1f32 } else { -1.0 }, if i & 4 != 0 { 1f32 } else { -1.0 }];
        let mut v = c;
        for a in 0..3 {
            for k in 0..3 {
                v[k] += axes[a][k] * sg[a] * x[a];
            }
        }
        points.push(xrs::sys::colpointf_t { v });
    }
    let edges = (0..3).map(|a| xrs::sys::colpointf_t { v: [axes[a][0] * 2.0 * x[a], axes[a][1] * 2.0 * x[a], axes[a][2] * 2.0 * x[a]] }).collect();
    let mut b = Box::new(BoxBrush { planes, points, edges, brush: unsafe { std::mem::zeroed() } });
    b.brush.numplanes = 6;
    b.brush.planes = b.planes.as_mut_ptr();
    b.brush.numpoints = 8;
    b.brush.points = b.points.as_mut_ptr();
    b.brush.numedgedirs = 3;
    b.brush.edgedirs = b.edges.as_mut_ptr();
    b.brush.supercontents = sc;
    b.brush.texture = &tex[0];
    b.brush.q3surfaceflags = 77;
    b.brush.isaabb = isaabb as i32;
    b.brush.hasaabbplanes = hasaabbplanes as i32;
    for k in 0..3 {
        b.brush.mins[k] = b.points.iter().map(|p| p.v[k]).fold(f32::MAX, f32::min);
        b.brush.maxs[k] = b.points.iter().map(|p| p.v[k]).fold(f32::MIN, f32::max);
    }
    b
}

#[test]
fn brush_brush_traces_match() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(31337);
    let tex = textures(9);
    let (mut n, mut hits) = (0, 0);
    for i in 0..60_000 {
        // the world brush: axis aligned with AABB planes (compiled), or rotated
        let oc = rng.v(2048.0);
        let ox = [rng.f(256.0).abs() + 1.0, rng.f(256.0).abs() + 1.0, rng.f(128.0).abs() + 1.0];
        let rotated = i % 3 == 0;
        let angle = if rotated { rng.f(6.28) } else { 0.0 };
        let sc = [1, 1, 4, 2][i % 4];
        let os = box_brush(oc, ox, angle, &tex, sc, !rotated, !rotated);
        // sometimes a moving world brush (a mover)
        let oe = if i % 11 == 0 { box_brush([oc[0] + rng.f(32.0), oc[1], oc[2] + rng.f(32.0)], ox, angle, &tex, sc, !rotated, !rotated) } else { box_brush(oc, ox, angle, &tex, sc, !rotated, !rotated) };
        // the traced box: a player-sized AABB, or a rotated box
        let tx = if i % 2 == 0 { [16.0, 16.0, 24.0 + (i % 3) as f32 * 12.0] } else { [rng.f(40.0).abs() + 0.5, rng.f(40.0).abs() + 0.5, rng.f(40.0).abs() + 0.5] };
        let tangle = if i % 5 == 0 { rng.f(6.28) } else { 0.0 };
        let s = [oc[0] + rng.coord(ox[0] * 4.0 + 100.0), oc[1] + rng.coord(ox[1] * 4.0 + 100.0), oc[2] + rng.coord(ox[2] * 4.0 + 100.0)];
        let e = match i % 4 {
            0 => [s[0] + rng.coord(64.0), s[1] + rng.coord(64.0), s[2]],
            1 => [oc[0] + rng.coord(700.0), oc[1] + rng.coord(700.0), oc[2] + rng.coord(500.0)],
            // through or into the brush
            _ => [oc[0] + rng.f(ox[0] * 2.0), oc[1] + rng.f(ox[1] * 2.0), oc[2] + rng.f(ox[2] * 2.0)],
        };
        let ts = box_brush(s, tx, tangle, &tex, 0, tangle == 0.0, false);
        let te = box_brush(e, tx, tangle, &tex, 0, tangle == 0.0, false);
        let t0 = new_trace(&mut rng);
        let (mut tc, mut tr) = (t0, t0);
        unsafe {
            C_Collision_TraceBrushBrushFloat(&mut tc, &ts.brush, &te.brush, &os.brush, &oe.brush);
            xrs::collision::xrs_collision_tracebrush_brush(&mut tr, &ts.brush, &te.brush, &os.brush, &oe.brush, NUDGE);
        }
        assert_eq!(bytes(&tc), bytes(&tr), "brush/brush differs, case {i}");
        n += 1;
        if tc.fraction < t0.fraction || tc.startsolid {
            hits += 1;
        }
    }
    assert!(hits > n / 10, "{hits} hits of {n}");
}

extern "C" {
    fn C_Collision_TraceBrushTriangleFloat(t: *mut trace_t, ts: *const colbrushf_t, te: *const colbrushf_t, v0: *const f32, v1: *const f32, v2: *const f32, sc: i32, q3: i32, tex: *const texture_t);
    static mut collision_triangle_bevelsides: xrs::sys::cvar_s;
    static mut collision_triangle_axialsides: xrs::sys::cvar_s;
}

#[test]
fn brush_triangle_traces_match() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(2718);
    let tex = textures(6);
    let (mut n, mut hits) = (0, 0);
    for mode in 0..3 {
        let (bevel, axial) = [(0, 1), (1, 0), (0, 0)][mode];
        unsafe {
            collision_triangle_bevelsides.integer = bevel;
            collision_triangle_axialsides.integer = axial;
        }
        for i in 0..40_000 {
            let c = rng.v(2048.0);
            let size = if i % 40 == 0 { 0.02 } else { 200.0 };
            let v0 = [c[0] + rng.coord(size), c[1] + rng.coord(size), c[2] + rng.coord(size * 0.3)];
            let v1 = [c[0] + rng.coord(size), c[1] + rng.coord(size), c[2] + rng.coord(size * 0.3)];
            let mut v2 = if i % 53 == 0 { v0 } else { [c[0] + rng.coord(size), c[1] + rng.coord(size), c[2] + rng.coord(size * 0.3)] };
            let (mut v0, mut v1) = (v0, v1);
            if i % 5 == 1 {
                // 45 degree slopes (x = z + k, or y = -z + k): normal components tie, as on real maps
                let (a, b, d) = ((rng.f(16.0) * 16.0).round(), (rng.f(16.0) * 16.0).round(), (rng.f(16.0) * 16.0).round());
                let flip = if i % 2 == 0 { 1.0 } else { -1.0 };
                v0 = [c[0].round(), c[1].round(), c[0].round() * flip];
                v1 = [v0[0] + a, v0[1] + b, v0[2] + a * flip];
                v2 = [v0[0] + d, v0[1] - a, v0[2] + d * flip];
            }
            let tx = if i % 2 == 0 { [16.0, 16.0, 24.0] } else { [rng.f(30.0).abs() + 0.5, rng.f(30.0).abs() + 0.5, rng.f(30.0).abs() + 0.5] };
            let tangle = if i % 7 == 0 { rng.f(6.28) } else { 0.0 };
            let s = [c[0] + rng.coord(400.0), c[1] + rng.coord(400.0), c[2] + rng.coord(300.0)];
            let e = if i % 3 == 0 { [s[0] + rng.coord(32.0), s[1] + rng.coord(32.0), s[2] - rng.f(200.0).abs()] } else { [c[0] + rng.f(60.0), c[1] + rng.f(60.0), c[2] + rng.f(60.0)] };
            let ts = box_brush(s, tx, tangle, &tex, 0, tangle == 0.0, false);
            let te = box_brush(e, tx, tangle, &tex, 0, tangle == 0.0, false);
            let t0 = new_trace(&mut rng);
            let (mut tc, mut tr) = (t0, t0);
            let t = &tex[i % tex.len()];
            let sc = [1, 4, 2][i % 3];
            unsafe {
                C_Collision_TraceBrushTriangleFloat(&mut tc, &ts.brush, &te.brush, v0.as_ptr(), v1.as_ptr(), v2.as_ptr(), sc, 3, t);
                xrs::collision::xrs_collision_tracebrush_triangle(&mut tr, &ts.brush, &te.brush, v0.as_ptr(), v1.as_ptr(), v2.as_ptr(), sc, 3, t, NUDGE, bevel, axial);
            }
            assert_eq!(bytes(&tc), bytes(&tr), "brush/triangle differs, mode {mode} case {i}");
            n += 1;
            if tc.fraction < t0.fraction || tc.startsolid {
                hits += 1;
            }
        }
    }
    assert!(hits > n / 20, "{hits} hits of {n}");
}

extern "C" {
    fn C_Collision_BrushForBox(b: *mut xrs::sys::colboxbrushf_s, mins: *const f32, maxs: *const f32, sc: i32, q3: i32, t: *const texture_t);
}

#[test]
fn brush_for_box_matches() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(8);
    let tex = textures(2);
    for i in 0..20_000 {
        let mins = rng.v(4096.0);
        let maxs = if i % 9 == 0 { mins } else { [mins[0] + rng.coord(64.0).abs(), mins[1] + rng.coord(64.0).abs(), mins[2] + rng.coord(64.0).abs()] };
        let t: *const texture_t = if i % 2 == 0 { &tex[0] } else { std::ptr::null() };
        let mut c: Box<xrs::sys::colboxbrushf_s> = Box::new(unsafe { std::mem::zeroed() });
        let mut r: Box<xrs::sys::colboxbrushf_s> = Box::new(unsafe { std::mem::zeroed() });
        // garbage the functions must overwrite
        unsafe {
            std::ptr::write_bytes(&mut *c, 0xa5, 1);
            std::ptr::write_bytes(&mut *r, 0xa5, 1);
            C_Collision_BrushForBox(&mut *c, mins.as_ptr(), maxs.as_ptr(), i as i32 % 7, 3, t);
            xrs::collision::xrs_collision_brushforbox(&mut *r, mins.as_ptr(), maxs.as_ptr(), i as i32 % 7, 3, t);
        }
        // the brush points into its own box: compare those pointers as offsets
        for b in [&mut *c, &mut *r] {
            let base = b as *mut _ as usize;
            b.brush.points = (b.brush.points as usize - base) as *mut _;
            b.brush.edgedirs = (b.brush.edgedirs as usize - base) as *mut _;
            b.brush.planes = (b.brush.planes as usize - base) as *mut _;
        }
        assert_eq!(r.brush.isaabb, if mins == maxs { 1 } else { 2 });
        r.brush.isaabb = 1; // only the port tells a real box from a point
        assert_eq!(bytes(&*c), bytes(&*r), "box brush differs, case {i}");
    }
}

extern "C" {
    fn C_Collision_TraceBrushTriangleMeshFloat(
        t: *mut trace_t, ts: *const colbrushf_t, te: *const colbrushf_t, ntri: i32, elements: *const i32, verts: *const f32, stride: i32, bbox: *mut f32,
        sc: i32, q3: i32, tex: *const texture_t, smins: *const f32, smaxs: *const f32,
    );
}

/// a box as the engine makes them
fn engine_box(at: [f32; 3], mins: [f32; 3], maxs: [f32; 3]) -> Box<xrs::sys::colboxbrushf_s> {
    let mut b: Box<xrs::sys::colboxbrushf_s> = Box::new(unsafe { std::mem::zeroed() });
    let lo = [at[0] + mins[0], at[1] + mins[1], at[2] + mins[2]];
    let hi = [at[0] + maxs[0], at[1] + maxs[1], at[2] + maxs[2]];
    unsafe { xrs::collision::xrs_collision_brushforbox(&mut *b, lo.as_ptr(), hi.as_ptr(), 0, 0, std::ptr::null()) };
    b
}

const PLAYER: ([f32; 3], [f32; 3]) = ([-16.0, -16.0, -24.0], [16.0, 16.0, 45.0]);

fn plane(n: [f32; 3], d: f32, i: usize, tex: &[texture_t]) -> colplanef_t {
    let mut p: colplanef_t = unsafe { std::mem::zeroed() };
    p.__bindgen_anon_1.normal_and_dist = [n[0], n[1], n[2], d];
    p.q3surfaceflags = i as i32;
    p.texture = &tex[i % tex.len()];
    p
}

/// a map brush as q3map2 writes it and the engine's loader builds it: the 6 axial planes, then `cuts` slanted ones
fn map_brush(rng: &mut Rng, tex: &[texture_t], c: [f32; 3], x: [f32; 3], cuts: usize, hasaabbplanes: i32) -> *mut colbrushf_t {
    let mut ps = Vec::new();
    for a in 0..3 {
        for sgn in [-1f32, 1.0] {
            let mut n = [0f32; 3];
            n[a] = sgn;
            ps.push(plane(n, sgn * c[a] + x[a], ps.len(), tex));
        }
    }
    for _ in 0..cuts {
        let mut n = [rng.f(2.0), rng.f(2.0), rng.f(2.0)];
        if rng.u() % 2 == 0 {
            n[(rng.u() % 3) as usize] = 0.0; // bevels and ramps
        }
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-3);
        let n = [n[0] / l, n[1] / l, n[2] / l];
        // through the box, near its corner
        let reach = n[0].abs() * x[0] + n[1].abs() * x[1] + n[2].abs() * x[2];
        let d = n[0] * c[0] + n[1] * c[1] + n[2] * c[2] + reach * (0.75 + rng.f(0.4));
        ps.push(plane(n, d, ps.len(), tex));
    }
    unsafe { xrs::brushbuild::xrs_collision_newbrushfromplanes(std::ptr::null_mut(), ps.len() as i32, ps.as_ptr(), 1, 5, &tex[0], hasaabbplanes) }
}

type Boxes = (Box<xrs::sys::colboxbrushf_s>, Box<xrs::sys::colboxbrushf_s>);

extern "C" {
    static mut collision_impactnudge: xrs::sys::cvar_s;
}

/// Equal bit for bit; `nan`: a NaN may have any sign and payload (the C leaves those to the compiler).
fn same_trace(a: &trace_t, b: &trace_t, nan: bool) -> bool {
    let (mut a, mut b) = (*a, *b);
    if nan {
        for t in [&mut a, &mut b] {
            unsafe { t.plane.normal_and_dist.iter_mut().for_each(|x| if x.is_nan() { *x = f32::NAN }) };
            t.startdepthnormal.iter_mut().for_each(|x| if x.is_nan() { *x = f64::NAN });
            [&mut t.fraction, &mut t.startdepth].into_iter().for_each(|x| if x.is_nan() { *x = f64::NAN });
        }
    }
    bytes(&a) == bytes(&b)
}

fn show(t: &trace_t) -> String {
    let plane = unsafe { t.plane.normal_and_dist };
    format!(
        "solid {} {} fraction {:?} plane {plane:?} contents {} {} flags {} texture {:?} depth {:?} {:?} {:?}",
        t.startsolid, t.allsolid, t.fraction, t.startsupercontents, t.hitsupercontents, t.hitq3surfaceflags, t.hittexture, t.startdepth, t.startdepthnormal, t.starttexture
    )
}

/// what the random sweeps did, to be sure that all outcomes are covered
#[derive(Default, Debug)]
struct Seen {
    miss: usize,
    hit: usize,
    solid: usize,
    allsolid: usize,
    fraction0: usize,
}
impl Seen {
    fn note(&mut self, before: &trace_t, t: &trace_t) {
        self.hit += (t.fraction != before.fraction) as usize;
        self.fraction0 += (t.fraction != before.fraction && t.fraction == 0.0) as usize;
        self.solid += t.startsolid as usize;
        self.allsolid += t.allsolid as usize;
        self.miss += (t.fraction == before.fraction && t.startsupercontents == before.startsupercontents) as usize;
    }
    fn check(&self, n: usize) {
        assert!([self.miss, self.hit, self.solid, self.allsolid, self.fraction0].iter().all(|&x| x > n), "{self:?}");
    }
}

/// A box and a move for the thing at c with half size x: far, near, in contact with its faces, inside; on the grid
/// or not; moving along few axes, along all, or not at all.
fn random_move(rng: &mut Rng, c: [f32; 3], x: [f32; 3]) -> Boxes {
    let (mins, maxs) = match rng.u() % 4 {
        0 | 1 => PLAYER,
        2 => ([-8.0, -8.0, 0.0], [8.0, 8.0, 16.0]),
        _ => ([-rng.f(60.0).abs(), -rng.f(60.0).abs(), -0.0], [rng.f(60.0).abs() + 0.1, rng.f(60.0).abs() + 0.1, rng.f(60.0).abs() + 0.1]),
    };
    let place = |rng: &mut Rng, scale: f32| -> [f32; 3] {
        std::array::from_fn(|k| match rng.u() % 6 {
            0 => c[k] + x[k] - mins[k],         // touching from above
            1 => c[k] - x[k] - maxs[k],         // and from below
            2 => c[k],
            3 => (c[k] + rng.f(2.0) * (x[k] + 40.0) * scale).round(),
            _ => c[k] + rng.f(2.0) * (x[k] + 40.0) * scale,
        })
    };
    let s = place(rng, 1.5);
    let e = match rng.u() % 6 {
        0 => s,
        1 => [s[0] + rng.f(30.0), s[1] + rng.f(30.0), s[2]],
        2 => [s[0], s[1], s[2] - rng.coord(100.0).abs()],
        3 => std::array::from_fn(|k| s[k] + rng.coord(20.0)),
        _ => place(rng, 0.8),
    };
    let mut m = (engine_box(s, mins, maxs), engine_box(e, mins, maxs));
    if rng.u() % 8 == 0 {
        let angle = rng.coord(6.28);
        turn(&mut m, s, e, angle);
    }
    m
}

/// Turns the boxes about their places, as against a brush model that has been rotated.
fn turn(m: &mut Boxes, s: [f32; 3], e: [f32; 3], angle: f32) {
    let (sin, cos) = angle.sin_cos();
    for (b, o) in [(&mut m.0.brush, s), (&mut m.1.brush, e)] {
        let rows = [[cos, -sin, 0.0, o[0] - cos * o[0] + sin * o[1]], [sin, cos, 0.0, o[1] - sin * o[0] - cos * o[1]], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0f32]];
        unsafe { xrs::collision::xrs_collision_transformbrush(&std::mem::transmute(rows), b) };
    }
}

/// what the vector code must leave to the scalar code: huge, infinite and NaN coordinates
fn spoil(rng: &mut Rng, v: &mut f32) {
    *v = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -3e38, 2e9, -1e20, 1e-40][(rng.u() % 8) as usize];
}

/// The box of a moving player against map brushes from the loader's code: the brush's own planes only, with the
/// furthest points known.
#[test]
fn box_map_brush_traces_match() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(60606);
    let tex = textures(9);
    let mut seen = Seen::default();
    for i in 0..12_000 {
        let c = if i % 6 == 0 { [0.0; 3] } else { rng.v(4096.0) };
        let x: [f32; 3] = std::array::from_fn(|_| rng.coord(300.0).abs() + 1.0);
        let cuts = match i % 8 { 0..=2 => 0, 7 if i % 5 == 0 => 90, 7 => 30, _ => 1 + (rng.u() % 8) as usize };
        let b = map_brush(&mut rng, &tex, c, x, cuts, (i % 10 != 9) as i32);
        if b.is_null() {
            continue;
        }
        unsafe { (*b).supercontents = [1, 1, 4, 2][i % 4] };
        let nudge = if i % 7 == 0 { 0.0 } else { NUDGE };
        unsafe { collision_impactnudge.value = nudge };
        for q in 0..30 {
            let mut m = random_move(&mut rng, c, x);
            let bad = q == 29;
            if bad {
                // a whole box far out
                let mut at = c;
                spoil(&mut rng, &mut at[i % 3]);
                m = (engine_box(at, PLAYER.0, PLAYER.1), if i % 2 == 0 { engine_box(at, PLAYER.0, PLAYER.1) } else { m.1 });
            }
            let mut t0 = new_trace(&mut rng);
            t0.startsupercontents = (rng.u() % 8) as i32;
            let (mut tc, mut tr) = (t0, t0);
            unsafe {
                C_Collision_TraceBrushBrushFloat(&mut tc, &m.0.brush, &m.1.brush, b, b);
                xrs::collision::xrs_collision_tracebrush_brush(&mut tr, &m.0.brush, &m.1.brush, b, b, nudge);
            }
            assert!(same_trace(&tc, &tr, bad), "box/map brush differs, brush {i} ({cuts} cuts) move {q}\n{}\n{}", show(&tc), show(&tr));
            seen.note(&t0, &tc);
        }
    }
    unsafe { collision_impactnudge.value = NUDGE };
    seen.check(1000);
}

/// The box of a moving player against triangles, one at a time and as meshes with each kind of bounds test.
#[test]
fn box_triangle_and_mesh_traces_match() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(1618);
    let tex = textures(6);
    for (bevel, axial) in [(0, 1), (1, 0), (0, 0)] {
        unsafe {
            collision_triangle_bevelsides.integer = bevel;
            collision_triangle_axialsides.integer = axial;
        }
        let (mut seen, mut seenmesh) = (Seen::default(), Seen::default());
        for i in 0..12_000 {
            let c = if i % 6 == 0 { [0.0; 3] } else { rng.v(4096.0) };
            let x: [f32; 3] = match i % 5 {
                0 => std::array::from_fn(|_| rng.coord(300.0).abs()),
                1 => [rng.coord(300.0).abs() + 4.0, rng.coord(300.0).abs() + 4.0, 0.0], // a floor
                2 => [0.0, rng.coord(200.0).abs() + 4.0, rng.coord(200.0).abs() + 4.0], // a wall
                3 => [40.0, 40.0, 40.0],
                _ => [rng.f(600.0).abs(), rng.f(600.0).abs(), rng.f(60.0).abs()],
            };
            let nudge = if i % 7 == 0 { 0.0 } else { NUDGE };
            unsafe { collision_impactnudge.value = nudge };
            // 8 triangles that share corners, some of them degenerate; the corners are on a coarse grid at times
            let mut verts: Vec<f32> = (0..6)
                .flat_map(|_| -> [f32; 3] {
                    let on = rng.u() % 2 == 0;
                    std::array::from_fn(|k| if on { c[k] + x[k] * ((rng.u() % 3) as f32 - 1.0) } else { c[k] + rng.f(2.0) * x[k] })
                })
                .collect();
            let elems: Vec<i32> = (0..24).map(|_| (rng.u() % 6) as i32).collect();
            let bad = i % 40 == 39;
            if bad {
                let k = (rng.u() % 18) as usize;
                spoil(&mut rng, &mut verts[k]);
            }
            let sc = [1, 1, 4, 2][i % 4];
            for q in 0..6 {
                let m = random_move(&mut rng, c, x);
                let mut t0 = new_trace(&mut rng);
                t0.startsupercontents = (rng.u() % 8) as i32;
                let t = &tex[(i + q) % tex.len()];
                for e in elems.chunks(3) {
                    let v = |k: usize| verts[e[k] as usize * 3..].as_ptr();
                    let (mut tc, mut tr) = (t0, t0);
                    unsafe {
                        C_Collision_TraceBrushTriangleFloat(&mut tc, &m.0.brush, &m.1.brush, v(0), v(1), v(2), sc, 3, t);
                        xrs::collision::xrs_collision_tracebrush_triangle(&mut tr, &m.0.brush, &m.1.brush, v(0), v(1), v(2), sc, 3, t, nudge, bevel, axial);
                    }
                    assert!(same_trace(&tc, &tr, bad), "box/triangle differs, case {i} move {q}, bevel {bevel} axial {axial}\n{}\n{}", show(&tc), show(&tr));
                    seen.note(&t0, &tc);
                }
                for stride in [-1, 0, 3, 8] {
                    let mut bbox: Vec<f32> = Vec::new();
                    for g in elems.chunks(3 * stride.max(1) as usize) {
                        let at = |k: usize| g.iter().map(move |&e| e as usize * 3 + k);
                        bbox.extend((0..3).map(|k| at(k).map(|j| verts[j]).fold(f32::MAX, f32::min)));
                        bbox.extend((0..3).map(|k| at(k).map(|j| verts[j]).fold(f32::MIN, f32::max)));
                    }
                    let lo: [f32; 3] = std::array::from_fn(|k| m.0.brush.mins[k].min(m.1.brush.mins[k]));
                    let hi: [f32; 3] = std::array::from_fn(|k| m.0.brush.maxs[k].max(m.1.brush.maxs[k]));
                    let (mut tc, mut tr) = (t0, t0);
                    unsafe {
                        C_Collision_TraceBrushTriangleMeshFloat(&mut tc, &m.0.brush, &m.1.brush, 8, elems.as_ptr(), verts.as_ptr(), stride, bbox.as_mut_ptr(), sc, 3, t, lo.as_ptr(), hi.as_ptr());
                        xrs::collision::xrs_collision_tracebrush_trianglemesh(&mut tr, &m.0.brush, &m.1.brush, 8, elems.as_ptr(), verts.as_ptr(), stride, bbox.as_ptr(), sc, 3, t, lo.as_ptr(), hi.as_ptr(), nudge, bevel, axial);
                    }
                    assert!(same_trace(&tc, &tr, bad), "box/mesh differs, case {i} move {q} stride {stride}\n{}\n{}", show(&tc), show(&tr));
                    seenmesh.note(&t0, &tc);
                }
            }
        }
        seen.check(1000);
        seenmesh.check(1000);
    }
    unsafe { collision_impactnudge.value = NUDGE };
}

/// Nanoseconds per call of `c` and `r` over `n` cases, as the minimum of alternating passes, and C time / Rust time:
/// of the minima, and the 10th to 90th percentile of the pairs of passes.
fn race(name: &str, n: usize, mut c: impl FnMut(usize) -> trace_t, mut r: impl FnMut(usize) -> trace_t) {
    let (mut tc, mut tr) = (f64::MAX, f64::MAX);
    let mut hits = 0;
    for i in 0..n {
        let (a, b) = (c(i), r(i));
        assert_eq!(bytes(&a), bytes(&b), "{name}, case {i}");
        hits += (a.fraction < 1.0 || a.startsolid) as usize;
    }
    let pass = |f: &mut dyn FnMut(usize) -> trace_t| {
        let t = std::time::Instant::now();
        for i in 0..n {
            std::hint::black_box(f(i));
        }
        t.elapsed().as_secs_f64() / n as f64 * 1e9
    };
    let mut ratios = Vec::new();
    for _ in 0..400 {
        let pair = (pass(&mut c), pass(&mut r));
        (tc, tr) = (tc.min(pair.0), tr.min(pair.1));
        ratios.push(pair.0 / pair.1);
    }
    ratios.sort_by(f64::total_cmp);
    let (low, high) = (ratios[ratios.len() / 10], ratios[ratios.len() * 9 / 10]);
    println!("{name:44} C {tc:8.1} ns   Rust {tr:8.1} ns {:.2}x ({low:.2}-{high:.2})  ({}% touch)", tc / tr, hits * 100 / n);
}

/// `cargo test --release -p xrs --features difftest --test collision_diff -- --ignored --nocapture bench`
#[test]
#[ignore]
fn bench() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(5150);
    let tex: Vec<texture_t> = (0..4).map(|_| unsafe { std::mem::zeroed() }).collect();
    let fresh = || {
        let mut t: trace_t = unsafe { std::mem::zeroed() };
        t.fraction = 1.0;
        t.hitsupercontentsmask = 1;
        t.startdepth = 0.0;
        t
    };
    let near = |rng: &mut Rng, c: [f32; 3], x: [f32; 3], scale: f32| [c[0] + rng.f(2.0) * (x[0] + 16.0) * scale, c[1] + rng.f(2.0) * (x[1] + 16.0) * scale, c[2] + rng.f(2.0) * (x[2] + 40.0) * scale];
    let boxes = |s: [f32; 3], e: [f32; 3]| -> Boxes { (engine_box(s, PLAYER.0, PLAYER.1), engine_box(e, PLAYER.0, PLAYER.1)) };
    const N: usize = 300; // fits the L2 cache
    for (bevel, axial) in [(0, 1), (1, 0)] {
        unsafe {
            collision_triangle_bevelsides.integer = bevel;
            collision_triangle_axialsides.integer = axial;
        }
        for moving in ["miss", "hit", "stationary", "in solid"] {
            for kind in ["box", "slanted brush (4 cuts)", "large convex (24 cuts)", "entity box, no AABB planes", "triangle", "turned box, slanted brush", "turned box, triangle"] {
                if bevel == 1 && !kind.contains("triangle") {
                    continue;
                }
                let mut q: Vec<(Boxes, *mut colbrushf_t, [[f32; 3]; 3])> = Vec::new();
                while q.len() < N {
                    let c = [rng.f(4096.0).round(), rng.f(4096.0).round(), rng.f(1024.0).round()];
                    let x = [rng.f(256.0).abs().round() + 8.0, rng.f(256.0).abs().round() + 8.0, rng.f(128.0).abs().round() + 8.0];
                    let (cuts, has) = match kind {
                        "box" | "triangle" | "turned box, triangle" => (0, 1),
                        "slanted brush (4 cuts)" | "turned box, slanted brush" => (4, 1),
                        "large convex (24 cuts)" => (24, 1),
                        _ => (0, 0),
                    };
                    let b = map_brush(&mut rng, &tex, c, x, cuts, has);
                    let tri: [[f32; 3]; 3] = std::array::from_fn(|_| [c[0] + rng.f(2.0) * x[0], c[1] + rng.f(2.0) * x[1], c[2] + rng.f(2.0) * x[2] * 0.3]);
                    let s = near(&mut rng, c, x, if moving == "in solid" { 0.7 } else { 1.4 });
                    let e = match moving {
                        "stationary" => s,
                        "hit" => near(&mut rng, c, x, 0.5),
                        "in solid" => [s[0] + rng.f(20.0), s[1] + rng.f(20.0), s[2] - 1.0],
                        _ => [s[0] + rng.f(40.0), s[1] + rng.f(40.0), s[2] + rng.f(20.0)],
                    };
                    let mut bx = boxes(s, e);
                    if kind.starts_with("turned") {
                        turn(&mut bx, s, e, 0.3);
                    }
                    let mut t = fresh();
                    unsafe {
                        if kind.ends_with("triangle") {
                            C_Collision_TraceBrushTriangleFloat(&mut t, &bx.0.brush, &bx.1.brush, tri[0].as_ptr(), tri[1].as_ptr(), tri[2].as_ptr(), 1, 0, &tex[0]);
                        } else {
                            C_Collision_TraceBrushBrushFloat(&mut t, &bx.0.brush, &bx.1.brush, b, b);
                        }
                    }
                    let ok = match moving {
                        "miss" => t.fraction == 1.0 && !t.startsolid,
                        "hit" => t.fraction < 1.0 && !t.startsolid,
                        "in solid" => t.startsolid,
                        _ => true,
                    };
                    if ok {
                        q.push((bx, b, tri));
                    }
                }
                let name = format!("{kind}, {moving}{}", if bevel == 1 { ", bevels" } else { "" });
                if kind.ends_with("triangle") {
                    race(
                        &name, N,
                        |i| unsafe { let (b, _, v) = &q[i]; let mut t = fresh(); C_Collision_TraceBrushTriangleFloat(&mut t, &b.0.brush, &b.1.brush, v[0].as_ptr(), v[1].as_ptr(), v[2].as_ptr(), 1, 0, &tex[0]); t },
                        |i| unsafe { let (b, _, v) = &q[i]; let mut t = fresh(); xrs::collision::xrs_collision_tracebrush_triangle(&mut t, &b.0.brush, &b.1.brush, v[0].as_ptr(), v[1].as_ptr(), v[2].as_ptr(), 1, 0, &tex[0], NUDGE, bevel, axial); t },
                    );
                } else {
                    race(
                        &name, N,
                        |i| unsafe { let (b, o, _) = &q[i]; let mut t = fresh(); C_Collision_TraceBrushBrushFloat(&mut t, &b.0.brush, &b.1.brush, *o, *o); t },
                        |i| unsafe { let (b, o, _) = &q[i]; let mut t = fresh(); xrs::collision::xrs_collision_tracebrush_brush(&mut t, &b.0.brush, &b.1.brush, *o, *o, NUDGE); t },
                    );
                }
            }
        }
        // a model of 32 x 32 x 2 triangles, player-sized moves over it, as Mod_MDLMD2MD3_TraceBrush does it
        let g = 33;
        let verts: Vec<f32> = (0..g * g).flat_map(|i| [(i % g) as f32 * 32.0, (i / g) as f32 * 32.0, rng.f(48.0)]).collect();
        let elems: Vec<i32> = (0..(g - 1) * (g - 1)).flat_map(|i| { let v = (i / (g - 1) * g + i % (g - 1)) as i32; let g = g as i32; [v, v + g, v + 1, v + 1, v + g, v + g + 1] }).collect();
        for (stride, what) in [(0, "bounds tested"), (-1, "not tested")] {
            let q: Vec<_> = (0..40)
                .map(|_| {
                    let s = [512.0 + rng.f(900.0), 512.0 + rng.f(900.0), 60.0 + rng.f(60.0)];
                    let e = [s[0] + rng.f(200.0), s[1] + rng.f(200.0), s[2] - rng.f(100.0).abs()];
                    let mn: [f32; 3] = std::array::from_fn(|k| s[k].min(e[k]) + PLAYER.0[k] - 1.0);
                    let mx: [f32; 3] = std::array::from_fn(|k| s[k].max(e[k]) + PLAYER.1[k] + 1.0);
                    (boxes(s, e), mn, mx)
                })
                .collect();
            unsafe extern "C" fn new_mesh(
                t: *mut trace_t, ts: *const colbrushf_t, te: *const colbrushf_t, ntri: i32, elements: *const i32, verts: *const f32, stride: i32, bbox: *mut f32,
                sc: i32, q3: i32, tex: *const texture_t, smins: *const f32, smaxs: *const f32,
            ) {
                xrs::collision::xrs_collision_tracebrush_trianglemesh(t, ts, te, ntri, elements, verts, stride, bbox, sc, q3, tex, smins, smaxs, NUDGE, collision_triangle_bevelsides.integer, collision_triangle_axialsides.integer)
            }
            let run = |f: unsafe extern "C" fn(*mut trace_t, *const colbrushf_t, *const colbrushf_t, i32, *const i32, *const f32, i32, *mut f32, i32, i32, *const texture_t, *const f32, *const f32), i: usize| unsafe {
                let (b, mn, mx) = &q[i];
                let mut t = fresh();
                f(&mut t, &b.0.brush, &b.1.brush, elems.len() as i32 / 3, elems.as_ptr(), verts.as_ptr(), stride, std::ptr::null_mut(), 1, 0, &tex[0], mn.as_ptr(), mx.as_ptr());
                t
            };
            race(&format!("mesh of 2048, {what}{}", if bevel == 1 { ", bevels" } else { "" }), q.len(), |i| run(C_Collision_TraceBrushTriangleMeshFloat, i), |i| run(new_mesh, i));
        }
    }
}
