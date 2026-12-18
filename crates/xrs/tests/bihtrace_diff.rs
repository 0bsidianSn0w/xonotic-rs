// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The BIH line walk: the Rust port against the engine's original C, on random scenes of box brushes, collision
//! triangles and render triangles, with lines of every length and direction, axis-aligned ones included.
#![cfg(feature = "difftest")]

use xrs::bih::{Bih, BihLeaf, BihNode, BIH_Build};
use xrs::bihtrace::{xrs_bih_tracebrush, xrs_bih_tracepoint, xrs_bih_traceline, XrsBihModel};
use xrs::sys::{colbrushf_t, colplanef_t, cvar_s, model_t, q3mbrush_s, texture_t, trace_t};

extern "C" {
    fn C_Mod_CollisionBIH_TraceLineShared(m: *mut model_t, fb: *const u8, sk: *const u8, t: *mut trace_t, s: *const f32, e: *const f32, hit: i32, skip: i32, skipmat: i32, bih: *const Bih);
    fn C_Mod_CollisionBIH_TracePoint(m: *mut model_t, fb: *const u8, sk: *const u8, t: *mut trace_t, p: *const f32, hit: i32, skip: i32, skipmat: i32);
    fn C_Mod_CollisionBIH_TraceBrush(m: *mut model_t, fb: *const u8, sk: *const u8, t: *mut trace_t, s: *const colbrushf_t, e: *const colbrushf_t, hit: i32, skip: i32, skipmat: i32);
    static mut collision_triangle_bevelsides: cvar_s;
    static mut collision_triangle_axialsides: cvar_s;
    static mut collision_bih_fullrecursion: cvar_s;
    static mut mod_q3bsp_curves_collisions: cvar_s;
}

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
    fn c(&mut self, scale: f32) -> f32 {
        if self.u() % 3 == 0 { (self.f(scale) / 16.0).round() * 16.0 } else { self.f(scale) }
    }
}

fn bytes<T>(v: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v as *const T as *const u8, std::mem::size_of::<T>()) }
}

struct Scene {
    model: Box<model_t>,
    bih: Box<Bih>,
    _leafs: Vec<BihLeaf>,
    _nodes: Vec<BihNode>,
    _planes: Vec<Vec<colplanef_t>>,
    _brushes: Vec<colbrushf_t>,
    _q3: Vec<q3mbrush_s>,
    _tex: Vec<texture_t>,
    _verts: Vec<f32>,
    _elems: Vec<i32>,
}

fn scene(rng: &mut Rng, nbrush: usize, ntri: usize) -> Scene {
    let mut tex: Vec<texture_t> = (0..5)
        .map(|i| {
            let mut t: texture_t = unsafe { std::mem::zeroed() };
            t.supercontents = [1, 1, 4, 2, 1][i];
            t.surfaceflags = i as i32;
            t.currentmaterialflags = if i == 3 { 2 } else { 0 };
            t
        })
        .collect();
    let mut planes = Vec::new();
    let mut leafs = Vec::new();
    for b in 0..nbrush {
        let c = [rng.c(4096.0), rng.c(4096.0), rng.c(1024.0)];
        let x = [rng.c(256.0).abs() + 1.0, rng.c(256.0).abs() + 1.0, rng.c(128.0).abs() + 1.0];
        let mut ps = Vec::new();
        for a in 0..3 {
            for sgn in [1f32, -1.0] {
                let mut pl: colplanef_t = unsafe { std::mem::zeroed() };
                let mut n = [0f32; 3];
                n[a] = sgn;
                pl.__bindgen_anon_1.normal_and_dist = [n[0], n[1], n[2], sgn * c[a] + x[a]];
                pl.texture = &tex[(b + a) % 5];
                pl.q3surfaceflags = a as i32;
                ps.push(pl);
            }
        }
        planes.push(ps);
        leafs.push(BihLeaf {
            kind: 4,
            mins: [c[0] - x[0], c[1] - x[1], c[2] - x[2]],
            maxs: [c[0] + x[0], c[1] + x[1], c[2] + x[2]],
            textureindex: 0,
            surfaceindex: 0,
            itemindex: b as i32,
        });
    }
    let mut brushes: Vec<colbrushf_t> = (0..nbrush)
        .map(|b| {
            let mut br: colbrushf_t = unsafe { std::mem::zeroed() };
            br.numplanes = 6;
            br.planes = planes[b].as_ptr() as *mut _;
            br.supercontents = tex[b % 5].supercontents;
            br
        })
        .collect();
    let q3: Vec<q3mbrush_s> = brushes
        .iter_mut()
        .map(|b| {
            let mut q: q3mbrush_s = unsafe { std::mem::zeroed() };
            q.colbrushf = b;
            q
        })
        .collect();
    // triangles: shared vertex and element arrays serve as both the collision and the render mesh
    let mut verts = Vec::new();
    let mut elems = Vec::new();
    for t in 0..ntri {
        let c = [rng.c(4096.0), rng.c(4096.0), rng.c(1024.0)];
        let mut mins = [f32::MAX; 3];
        let mut maxs = [f32::MIN; 3];
        for _ in 0..3 {
            let v = [c[0] + rng.c(300.0), c[1] + rng.c(300.0), c[2] + rng.c(300.0)];
            for k in 0..3 {
                mins[k] = mins[k].min(v[k]);
                maxs[k] = maxs[k].max(v[k]);
            }
            elems.push((verts.len() / 3) as i32);
            verts.extend_from_slice(&v);
        }
        leafs.push(BihLeaf { kind: 5 + (t % 2) as i32, mins, maxs, textureindex: (t % 5) as i32, surfaceindex: 0, itemindex: t as i32 });
    }
    let n = leafs.len();
    let mut nodes = vec![BihNode { kind: 0, mins: [0.0; 3], maxs: [0.0; 3], u: [0; 8] }; n * 2 + 1];
    let (mut s1, mut s2) = (vec![0; n], vec![0; n]);
    let mut bih: Box<Bih> = Box::new(unsafe { std::mem::zeroed() });
    let err = unsafe { BIH_Build(&mut *bih, n as i32, leafs.as_mut_ptr(), nodes.len() as i32, nodes.as_mut_ptr(), s1.as_mut_ptr(), s2.as_mut_ptr()) };
    assert_eq!(err, 0);
    let mut model: Box<model_t> = unsafe { Box::new(std::mem::zeroed()) };
    model.brush.data_brushes = q3.as_ptr() as *mut _;
    model.brush.data_collisionvertex3f = verts.as_mut_ptr();
    model.brush.data_collisionelement3i = elems.as_mut_ptr();
    model.surfmesh.data_vertex3f = verts.as_mut_ptr();
    model.surfmesh.data_element3i = elems.as_mut_ptr();
    model.data_textures = tex.as_mut_ptr();
    Scene { model, bih, _leafs: leafs, _nodes: nodes, _planes: planes, _brushes: brushes, _q3: q3, _tex: tex, _verts: verts, _elems: elems }
}

#[test]
fn bih_line_walk_matches() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(99);
    let (mut traces, mut hits) = (0, 0);
    for round in 0..60 {
        let (nb, nt) = (1 + (rng.u() % 400) as usize, (rng.u() % 600) as usize);
        let mut sc = scene(&mut rng, nb, nt);
        let full = round % 10 == 9;
        let curves = round % 7 != 3;
        unsafe {
            collision_bih_fullrecursion.integer = full as i32;
            mod_q3bsp_curves_collisions.integer = curves as i32;
        }
        let ctx = XrsBihModel {
            bih: &*sc.bih,
            brushes: sc.model.brush.data_brushes,
            collisionvertex3f: sc.model.brush.data_collisionvertex3f,
            collisionelement3i: sc.model.brush.data_collisionelement3i,
            rendervertex3f: sc.model.surfmesh.data_vertex3f,
            renderelement3i: sc.model.surfmesh.data_element3i,
            textures: sc.model.data_textures,
            impactnudge: 0.03125,
            fullrecursion: full as i32,
            curvecollisions: curves as i32,
            trianglebevelsides: 0,
            triangleaxialsides: 1,
        };
        for q in 0..2000 {
            let s = [rng.c(5000.0), rng.c(5000.0), rng.c(1400.0)];
            let mut e = match q % 4 {
                0 => [s[0] + rng.c(200.0), s[1] + rng.c(200.0), s[2] + rng.c(200.0)],
                _ => [rng.c(5000.0), rng.c(5000.0), rng.c(1400.0)],
            };
            if q % 9 == 0 {
                e = [s[0], s[1], e[2]];
            }
            if s == e {
                continue;
            }
            let hit = if q % 13 == 0 { 2 } else { 1 | 4 };
            let skipmat = if q % 17 == 0 { 2 } else { 0 };
            let mut tc: trace_t = unsafe { std::mem::zeroed() };
            let mut tr: trace_t = unsafe { std::mem::zeroed() };
            tc.fraction = 0.5; // garbage the walk must overwrite
            tr.fraction = 0.25;
            unsafe {
                C_Mod_CollisionBIH_TraceLineShared(&mut *sc.model, std::ptr::null(), std::ptr::null(), &mut tc, s.as_ptr(), e.as_ptr(), hit, 0, skipmat, &*sc.bih);
                xrs_bih_traceline(&ctx, &mut tr, s.as_ptr(), e.as_ptr(), hit, 0, skipmat);
            }
            assert_eq!(bytes(&tc), bytes(&tr), "walk differs, round {round} query {q}: {s:?} -> {e:?}");
            traces += 1;
            if tc.fraction < 1.0 || tc.startsolid {
                hits += 1;
            }
        }
    }
    assert!(hits > traces / 10, "{hits} hits of {traces}");
}

#[test]
fn bih_point_walk_matches() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(5);
    let (mut points, mut inside) = (0, 0);
    for round in 0..40 {
        let (nb, nt) = (1 + (rng.u() % 600) as usize, (rng.u() % 100) as usize);
        let mut sc = scene(&mut rng, nb, nt);
        sc.model.collision_bih = unsafe { std::mem::transmute_copy(&*sc.bih) };
        let ctx = XrsBihModel {
            bih: &*sc.bih,
            brushes: sc.model.brush.data_brushes,
            collisionvertex3f: std::ptr::null(),
            collisionelement3i: std::ptr::null(),
            rendervertex3f: std::ptr::null(),
            renderelement3i: std::ptr::null(),
            textures: std::ptr::null(),
            impactnudge: 0.0,
            fullrecursion: 0,
            curvecollisions: 0,
            trianglebevelsides: 0,
            triangleaxialsides: 1,
        };
        for q in 0..3000 {
            // points inside brushes, on their faces and edges, and anywhere
            let p = if q % 3 == 0 {
                let l = &sc._leafs[(rng.u() as usize) % nb];
                [l.mins[0] + rng.f(1.0).abs() * (l.maxs[0] - l.mins[0]), l.mins[1], l.maxs[2] - (q % 2) as f32 * rng.f(8.0).abs()]
            } else if q % 3 == 1 {
                let l = &sc._leafs[(rng.u() as usize) % nb];
                [(l.mins[0] + l.maxs[0]) * 0.5, (l.mins[1] + l.maxs[1]) * 0.5, (l.mins[2] + l.maxs[2]) * 0.5]
            } else {
                [rng.c(5000.0), rng.c(5000.0), rng.c(1400.0)]
            };
            let hit = if q % 13 == 0 { 2 } else { 1 | 4 };
            let skipmat = if q % 17 == 0 { 2 } else { 0 };
            let mut tc: trace_t = unsafe { std::mem::zeroed() };
            let mut tr: trace_t = unsafe { std::mem::zeroed() };
            unsafe {
                C_Mod_CollisionBIH_TracePoint(&mut *sc.model, std::ptr::null(), std::ptr::null(), &mut tc, p.as_ptr(), hit, 0, skipmat);
                xrs_bih_tracepoint(&ctx, &mut tr, p.as_ptr(), hit, 0, skipmat);
            }
            assert_eq!(bytes(&tc), bytes(&tr), "point differs, round {round} query {q}: {p:?}");
            points += 1;
            if tc.startsolid {
                inside += 1;
            }
        }
    }
    assert!(inside > points / 4, "{inside} inside of {points}");
}

/// an axis-aligned box brush as Collision_BrushForBox makes it (6 planes, 8 points, 3 edge directions, isaabb)
struct BoxBrush {
    _planes: Vec<colplanef_t>,
    _points: Vec<xrs::sys::colpointf_t>,
    _edges: Vec<xrs::sys::colpointf_t>,
    brush: colbrushf_t,
}

fn aabb_brush(mins: [f32; 3], maxs: [f32; 3]) -> Box<BoxBrush> {
    let mut planes = Vec::new();
    for a in 0..3 {
        for sgn in [1f32, -1.0] {
            let mut n = [0f32; 3];
            n[a] = sgn;
            let mut pl: colplanef_t = unsafe { std::mem::zeroed() };
            pl.__bindgen_anon_1.normal_and_dist = [n[0], n[1], n[2], if sgn > 0.0 { maxs[a] } else { -mins[a] }];
            planes.push(pl);
        }
    }
    let points: Vec<_> = (0..8)
        .map(|i| xrs::sys::colpointf_t { v: [if i & 1 != 0 { maxs[0] } else { mins[0] }, if i & 2 != 0 { maxs[1] } else { mins[1] }, if i & 4 != 0 { maxs[2] } else { mins[2] }] })
        .collect();
    let edges = (0..3).map(|a| { let mut v = [0f32; 3]; v[a] = 1.0; xrs::sys::colpointf_t { v } }).collect();
    let mut b = Box::new(BoxBrush { _planes: planes, _points: points, _edges: edges, brush: unsafe { std::mem::zeroed() } });
    b.brush.numplanes = 6;
    b.brush.planes = b._planes.as_mut_ptr();
    b.brush.numpoints = 8;
    b.brush.points = b._points.as_mut_ptr();
    b.brush.numedgedirs = 3;
    b.brush.edgedirs = b._edges.as_mut_ptr();
    b.brush.isaabb = 1;
    b.brush.mins = mins;
    b.brush.maxs = maxs;
    b
}

#[test]
fn bih_box_walk_matches() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(1234);
    let (mut traces, mut hits) = (0, 0);
    for round in 0..40 {
        let (nb, nt) = (1 + (rng.u() % 300) as usize, (rng.u() % 400) as usize);
        let mut sc = scene(&mut rng, nb, nt);
        sc.model.collision_bih = unsafe { std::mem::transmute_copy(&*sc.bih) };
        let curves = round % 5 != 2;
        let (bevel, axial) = [(0, 1), (1, 0), (0, 0)][round % 3];
        unsafe {
            mod_q3bsp_curves_collisions.integer = curves as i32;
            collision_triangle_bevelsides.integer = bevel;
            collision_triangle_axialsides.integer = axial;
        }
        let ctx = XrsBihModel {
            bih: &*sc.bih,
            brushes: sc.model.brush.data_brushes,
            collisionvertex3f: sc.model.brush.data_collisionvertex3f,
            collisionelement3i: sc.model.brush.data_collisionelement3i,
            rendervertex3f: sc.model.surfmesh.data_vertex3f,
            renderelement3i: sc.model.surfmesh.data_element3i,
            textures: sc.model.data_textures,
            impactnudge: 0.03125,
            fullrecursion: 0,
            curvecollisions: curves as i32,
            trianglebevelsides: bevel,
            triangleaxialsides: axial,
        };
        for q in 0..1500 {
            // player-like boxes, and odd sizes
            let (bmins, bmaxs) = if q % 2 == 0 { ([-16.0, -16.0, -24.0], [16.0, 16.0, 45.0]) } else {
                let h = [rng.f(60.0).abs() + 0.25, rng.f(60.0).abs() + 0.25, rng.f(60.0).abs() + 0.25];
                ([-h[0], -h[1], -h[2] * 0.5], [h[0], h[1], h[2]])
            };
            let s = [rng.c(5000.0), rng.c(5000.0), rng.c(1400.0)];
            let e = match q % 3 {
                0 => [s[0] + rng.c(100.0), s[1] + rng.c(100.0), s[2] - rng.f(300.0).abs()],
                1 => [rng.c(5000.0), rng.c(5000.0), rng.c(1400.0)],
                _ => [s[0], s[1], s[2] + rng.c(400.0)],
            };
            let bs = aabb_brush([s[0] + bmins[0], s[1] + bmins[1], s[2] + bmins[2]], [s[0] + bmaxs[0], s[1] + bmaxs[1], s[2] + bmaxs[2]]);
            let be = aabb_brush([e[0] + bmins[0], e[1] + bmins[1], e[2] + bmins[2]], [e[0] + bmaxs[0], e[1] + bmaxs[1], e[2] + bmaxs[2]]);
            let hit = if q % 13 == 0 { 2 } else { 1 | 4 };
            let skipmat = if q % 17 == 0 { 2 } else { 0 };
            let mut tc: trace_t = unsafe { std::mem::zeroed() };
            let mut tr: trace_t = unsafe { std::mem::zeroed() };
            unsafe {
                C_Mod_CollisionBIH_TraceBrush(&mut *sc.model, std::ptr::null(), std::ptr::null(), &mut tc, &bs.brush, &be.brush, hit, 0, skipmat);
                xrs_bih_tracebrush(&ctx, &mut tr, &bs.brush, &be.brush, hit, 0, skipmat);
            }
            assert_eq!(bytes(&tc), bytes(&tr), "box walk differs, round {round} query {q}: {s:?} -> {e:?}");
            traces += 1;
            if tc.fraction < 1.0 || tc.startsolid {
                hits += 1;
            }
        }
    }
    assert!(hits > traces / 10, "{hits} hits of {traces}");
}
