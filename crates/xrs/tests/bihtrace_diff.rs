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

use std::mem::MaybeUninit;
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

/// Realistic map data: brushes built by the loader's code (6 axial planes and slanted cuts), a terrain of triangles,
/// everything allocated in random order. Several MB, so that a walk at a random place misses the cache.
fn map_scene(rng: &mut Rng, nbrush: usize, grid: usize) -> Scene {
    let mut tex: Vec<texture_t> = (0..5).map(|_| unsafe { std::mem::zeroed() }).collect();
    tex.iter_mut().for_each(|t| t.supercontents = 1);
    let mut leafs = Vec::new();
    let mut built = Vec::new();
    for b in 0..nbrush {
        // rooms' worth of walls, floors and details
        let c = [rng.c(8192.0), rng.c(8192.0), rng.c(2048.0)];
        let big = rng.u() % 4 == 0;
        let r = if big { 512.0 } else { 96.0 };
        let mut x = [rng.c(r).abs() + 8.0, rng.c(r).abs() + 8.0, rng.c(r).abs() + 8.0];
        if big {
            x[(rng.u() % 3) as usize] = 8.0;
        }
        let mut ps: Vec<colplanef_t> = Vec::new();
        let mut push = |n: [f32; 3], d: f32| {
            let mut pl: colplanef_t = unsafe { std::mem::zeroed() };
            pl.__bindgen_anon_1.normal_and_dist = [n[0], n[1], n[2], d];
            pl.texture = &tex[ps.len() % 5];
            ps.push(pl);
        };
        for a in 0..3 {
            for sgn in [-1f32, 1.0] {
                let mut n = [0f32; 3];
                n[a] = sgn;
                push(n, sgn * c[a] + x[a]);
            }
        }
        for _ in 0..[0, 0, 0, 2, 4, 8][(rng.u() % 6) as usize] {
            let n = [rng.f(2.0), rng.f(2.0), rng.f(2.0)];
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-3);
            let n = [n[0] / l, n[1] / l, n[2] / l];
            let reach = n[0].abs() * x[0] + n[1].abs() * x[1] + n[2].abs() * x[2];
            push(n, n[0] * c[0] + n[1] * c[1] + n[2] * c[2] + reach * (0.75 + rng.f(0.4)));
        }
        let br = unsafe { xrs::brushbuild::xrs_collision_newbrushfromplanes(std::ptr::null_mut(), ps.len() as i32, ps.as_ptr(), 1, 0, &tex[0], 1) };
        assert!(!br.is_null());
        built.push(br);
        let (mins, maxs) = unsafe { ((*br).mins, (*br).maxs) };
        leafs.push(BihLeaf { kind: 4, mins, maxs, textureindex: 0, surfaceindex: 0, itemindex: b as i32 });
    }
    let q3: Vec<q3mbrush_s> = built
        .iter()
        .map(|&b| {
            let mut q: q3mbrush_s = unsafe { std::mem::zeroed() };
            q.colbrushf = b;
            q
        })
        .collect();
    let step = 8192.0 / grid.max(1) as f32;
    let g = grid + 1;
    let mut verts: Vec<f32> = (0..g * g).flat_map(|i| [(i % g) as f32 * step - 4096.0, (i / g) as f32 * step - 4096.0, rng.f(160.0)]).collect();
    let mut elems = Vec::new();
    for t in 0..grid * grid * 2 {
        let v = t / 2 / grid * g + t / 2 % grid;
        let tri = if t % 2 == 0 { [v, v + g, v + 1] } else { [v + 1, v + g, v + g + 1] };
        let p = |i: usize, k: usize| verts[tri[i] * 3 + k];
        let mins = std::array::from_fn(|k| p(0, k).min(p(1, k)).min(p(2, k)) - 1.0);
        let maxs = std::array::from_fn(|k| p(0, k).max(p(1, k)).max(p(2, k)) + 1.0);
        elems.extend(tri.map(|i| i as i32));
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
    model.collision_bih = unsafe { std::mem::transmute_copy(&*bih) };
    Scene { model, bih, _leafs: leafs, _nodes: nodes, _planes: Vec::new(), _brushes: Vec::new(), _q3: q3, _tex: tex, _verts: verts, _elems: elems }
}

type Boxes = (xrs::sys::colboxbrushf_s, xrs::sys::colboxbrushf_s);

extern "C" {
    fn C_Collision_BrushForBox(b: *mut xrs::sys::colboxbrushf_s, mins: *const f32, maxs: *const f32, sc: i32, q3: i32, t: *const texture_t);
}

type MakeBox = unsafe extern "C" fn(*mut xrs::sys::colboxbrushf_s, *const f32, *const f32, i32, i32, *const texture_t);

/// a player's box at two places, as Mod_CollisionBIH_TraceBox makes it
fn player(mem: &mut MaybeUninit<Boxes>, s: [f32; 3], e: [f32; 3], make: MakeBox) -> (&colbrushf_t, &colbrushf_t) {
    let p = mem.as_mut_ptr();
    unsafe {
        for (b, at) in [(&raw mut (*p).0, s), (&raw mut (*p).1, e)] {
            let (lo, hi) = ([at[0] - 16.0, at[1] - 16.0, at[2] - 24.0], [at[0] + 16.0, at[1] + 16.0, at[2] + 45.0]);
            make(b, lo.as_ptr(), hi.as_ptr(), 0, 0, std::ptr::null());
        }
        (&(*p).0.brush, &(*p).1.brush)
    }
}

/// the player's box through a realistic map, as the game does it
#[test]
fn bih_player_walk_matches() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(4321);
    let (mut hits, mut solid) = (0, 0);
    for (round, (bevel, axial)) in [(0, 1), (1, 0), (0, 0)].into_iter().enumerate() {
        unsafe {
            mod_q3bsp_curves_collisions.integer = 1;
            collision_triangle_bevelsides.integer = bevel;
            collision_triangle_axialsides.integer = axial;
        }
        let mut sc = map_scene(&mut rng, 6000, 48);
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
            curvecollisions: 1,
            trianglebevelsides: bevel,
            triangleaxialsides: axial,
        };
        for q in 0..30_000 {
            let s = [rng.c(8000.0), rng.c(8000.0), rng.c(1000.0)];
            let l = [0.0, 1.0, 20.0, 700.0][q % 4];
            let e = if q % 7 == 0 { [s[0], s[1], s[2] - l] } else { [s[0] + rng.c(l), s[1] + rng.c(l), s[2] + rng.c(l)] };
            let mut mem = MaybeUninit::uninit();
            let b = player(&mut mem, s, e, xrs::collision::xrs_collision_brushforbox);
            let (mut tc, mut tr): (trace_t, trace_t) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
            unsafe {
                C_Mod_CollisionBIH_TraceBrush(&mut *sc.model, std::ptr::null(), std::ptr::null(), &mut tc, b.0, b.1, 1, 0, 0);
                xrs_bih_tracebrush(&ctx, &mut tr, b.0, b.1, 1, 0, 0);
            }
            assert_eq!(bytes(&tc), bytes(&tr), "player walk differs, round {round} query {q}: {s:?} -> {e:?}");
            hits += (tc.fraction < 1.0) as usize;
            solid += tc.startsolid as usize;
        }
    }
    assert!(hits > 5000 && solid > 5000, "{hits} hits, {solid} in solid");
}

/// Trees that need a deep stack, deeper than the first one the port tries and than the C's.
#[test]
fn deep_box_walk_matches() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(99);
    let mut sc = map_scene(&mut rng, 2000, 0);
    let far = 1e5f32;
    let mut hits = 0;
    for depth in [1usize, 40, 60, 61, 62, 63, 64, 65, 300, 1021, 1022, 1023, 1024, 1025, 1500] {
        // a chain: each node has the next one in front and one brush behind
        let mut nodes = Vec::new();
        for i in 0..depth {
            let mut u = [0; 8];
            u[0] = (i + 1) as i32;
            u[1] = (depth + 1 + i) as i32;
            u[2] = (-far).to_bits() as i32;
            u[3] = far.to_bits() as i32;
            nodes.push(BihNode { kind: (i % 3) as i32, mins: [-far; 3], maxs: [far; 3], u });
        }
        for i in 0..=depth {
            nodes.push(BihNode { kind: 3, mins: [-far; 3], maxs: [far; 3], u: [i as i32, -1, -1, -1, -1, -1, -1, -1] });
        }
        let mut bih: Bih = unsafe { std::mem::transmute_copy(&*sc.bih) };
        bih.nodes = nodes.as_mut_ptr() as *mut _;
        bih.numnodes = nodes.len() as i32;
        bih.rootnode = 0;
        sc.model.collision_bih = unsafe { std::mem::transmute_copy(&bih) };
        let ctx = XrsBihModel {
            bih: &bih,
            brushes: sc.model.brush.data_brushes,
            collisionvertex3f: std::ptr::null(),
            collisionelement3i: std::ptr::null(),
            rendervertex3f: std::ptr::null(),
            renderelement3i: std::ptr::null(),
            textures: sc.model.data_textures,
            impactnudge: 0.03125,
            fullrecursion: 0,
            curvecollisions: 1,
            trianglebevelsides: 0,
            triangleaxialsides: 1,
        };
        for q in 0..300 {
            let s = [rng.f(8000.0), rng.f(8000.0), rng.f(2000.0)];
            let e = [rng.f(8000.0), rng.f(8000.0), rng.f(2000.0)];
            let mut mem = MaybeUninit::uninit();
            let b = player(&mut mem, s, e, xrs::collision::xrs_collision_brushforbox);
            let (mut tc, mut tr): (trace_t, trace_t) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
            unsafe {
                C_Mod_CollisionBIH_TraceBrush(&mut *sc.model, std::ptr::null(), std::ptr::null(), &mut tc, b.0, b.1, 1, 0, 0);
                xrs_bih_tracebrush(&ctx, &mut tr, b.0, b.1, 1, 0, 0);
            }
            assert_eq!(bytes(&tc), bytes(&tr), "deep walk differs, depth {depth} query {q}");
            hits += (tc.fraction < 1.0) as usize;
        }
    }
    assert!(hits > 1000, "{hits} hits");
}

/// `cargo test --release -p xrs --features difftest --test bihtrace_diff -- --ignored --nocapture bench`
#[test]
#[ignore]
fn bench_box_walk() {
    let _cvars = CVARS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(777);
    unsafe {
        mod_q3bsp_curves_collisions.integer = 1;
        collision_triangle_bevelsides.integer = 0;
        collision_triangle_axialsides.integer = 1;
    }
    for (what, nb, grid) in [("brushes", 8000, 0), ("triangles", 1, 128), ("both", 8000, 128)] {
        let mut sc = map_scene(&mut rng, nb, grid);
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
            curvecollisions: 1,
            trianglebevelsides: 0,
            triangleaxialsides: 1,
        };
        for moves in ["stationary", "one frame", "300 units"] {
            for order in ["random places", "one place"] {
                const N: usize = 4000;
                let home = [100.0, 200.0, 60.0];
                let q: Vec<([f32; 3], [f32; 3])> = (0..N)
                    .map(|_| {
                        let s = if order == "one place" { [home[0] + rng.f(200.0), home[1] + rng.f(200.0), home[2] + rng.f(60.0)] } else { [rng.f(8000.0), rng.f(8000.0), rng.f(if grid > 0 { 300.0 } else { 2000.0 })] };
                        let l = match moves { "stationary" => 0.0, "one frame" => 16.0, _ => 600.0 };
                        (s, [s[0] + rng.f(l), s[1] + rng.f(l), s[2] + rng.f(l * 0.5)])
                    })
                    .collect();
                let m: *mut model_t = &mut *sc.model;
                let c = |i: usize| unsafe {
                    let mut mem = MaybeUninit::uninit();
                    let b = player(&mut mem, q[i].0, q[i].1, C_Collision_BrushForBox);
                    let mut t: trace_t = std::mem::zeroed();
                    C_Mod_CollisionBIH_TraceBrush(m, std::ptr::null(), std::ptr::null(), &mut t, b.0, b.1, 1, 0, 0);
                    t
                };
                let r = |i: usize| unsafe {
                    let mut mem = MaybeUninit::uninit();
                    let b = player(&mut mem, q[i].0, q[i].1, xrs::collision::xrs_collision_brushforbox);
                    let mut t: trace_t = std::mem::zeroed();
                    xrs_bih_tracebrush(&ctx, &mut t, b.0, b.1, 1, 0, 0);
                    t
                };
                let mut hits = 0;
                for i in 0..N {
                    let (a, b) = (c(i), r(i));
                    assert_eq!(bytes(&a), bytes(&b), "{what} {moves} {i}");
                    hits += (a.fraction < 1.0 || a.startsolid) as usize;
                }
                let pass = |f: &dyn Fn(usize) -> trace_t| {
                    let t = std::time::Instant::now();
                    for i in 0..N {
                        std::hint::black_box(f(i));
                    }
                    t.elapsed().as_secs_f64() / N as f64 * 1e9
                };
                let (mut tc, mut tr) = (f64::MAX, f64::MAX);
                let mut ratios = Vec::new();
                for _ in 0..25 {
                    let pair = (pass(&c), pass(&r));
                    (tc, tr) = (tc.min(pair.0), tr.min(pair.1));
                    ratios.push(pair.0 / pair.1);
                }
                ratios.sort_by(f64::total_cmp);
                let (low, high) = (ratios[ratios.len() / 10], ratios[ratios.len() * 9 / 10]);
                println!("walk, {what:9} {moves:10} {order:13} C {tc:8.1} ns   Rust {tr:8.1} ns {:.2}x ({low:.2}-{high:.2})  ({}% touch)", tc / tr, hits * 100 / N);
            }
        }
    }
}
