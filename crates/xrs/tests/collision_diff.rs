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
        assert_eq!(bytes(&*c), bytes(&*r), "box brush differs, case {i}");
    }
}
