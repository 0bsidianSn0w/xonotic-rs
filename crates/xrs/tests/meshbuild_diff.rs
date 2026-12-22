// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Mesh building: meshbuild/ against the engine's curves.c and the mesh functions of model_shared.c. Random and
//! special inputs (NaN, infinities, denormals, both zeros, flat and repeated vertices, empty and tiny lists, bad
//! indices). Whole output buffers are compared, with guard values around the part that may be written; floats bit
//! for bit, except that any NaN equals any other. `bench` (ignored) compares the speed.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int};
use xrs::meshbuild::{curves::*, elements::*, finalize::*, normals::*};
use xrs::sys::{model_t, msurface_t, texture_t};

#[allow(improper_ctypes)] // PatchInfo etc. are repr(C)
extern "C" {
    fn C_mb_log_take(out: *mut c_char) -> usize;
    fn C_Q3PatchDimForTess(size: c_int, tess: c_int) -> c_int;
    fn C_Q3PatchTesselateFloat(n: c_int, os: c_int, o: *mut f32, w: c_int, h: c_int, is: c_int, i: *const f32, tw: c_int, th: c_int);
    fn C_Q3PatchTesselationOnX(w: c_int, h: c_int, n: c_int, i: *const f32, tolerance: f32) -> c_int;
    fn C_Q3PatchTesselationOnY(w: c_int, h: c_int, n: c_int, i: *const f32, tolerance: f32) -> c_int;
    fn C_Q3PatchAdjustTesselation(n: c_int, p1: *mut PatchInfo, v1: *const f32, p2: *mut PatchInfo, v2: *const f32) -> c_int;
    fn C_Q3PatchTriangleElements(e: *mut c_int, w: c_int, h: c_int, first: c_int);
    fn C_Mod_BuildVertexRemapTableFromElements(ne: c_int, e: *const c_int, nv: c_int, r: *mut c_int) -> c_int;
    fn C_Mod_ValidateElements(ei: *mut c_int, es: *mut u16, nt: c_int, first: c_int, nv: c_int, file: *const c_char, line: c_int) -> bool;
    fn R_Mod_ValidateElements(ei: *mut c_int, es: *mut u16, nt: c_int, first: c_int, nv: c_int, file: *const c_char, line: c_int) -> bool;
    fn C_Mod_BuildNormals(first: c_int, nv: c_int, nt: c_int, v: *const f32, e: *const c_int, n: *mut f32, area: bool);
    fn C_Mod_BuildTextureVectorsFromNormals(first: c_int, nv: c_int, nt: c_int, v: *const f32, tc: *const f32, n: *const f32, e: *const c_int, s: *mut f32, t: *mut f32, area: bool);
    fn C_Mod_RemoveDegenerateTriangles(nt: c_int, i: *const c_int, o: *mut c_int, v: *const f32) -> c_int;
    fn C_Mod_Mesh_MakeSortedSurfaces(m: *mut model_t);
    fn C_Mod_Mesh_ComputeBounds(m: *mut model_t);
    fn C_Mod_Mesh_Validate(m: *mut model_t);
    fn R_Mod_Mesh_Validate(m: *mut model_t);
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn n(&mut self, n: u32) -> u32 {
        self.u() % n
    }
    fn pick<const N: usize>(&mut self, v: [u32; N]) -> u32 {
        v[self.n(N as u32) as usize]
    }
    /// a random number below a randomly picked limit
    fn below<const N: usize>(&mut self, limits: [u32; N]) -> u32 {
        let n = self.pick(limits);
        self.n(n)
    }
    fn i(&mut self, n: usize) -> c_int {
        self.n(n as u32) as c_int
    }
    fn unit(&mut self) -> f32 {
        self.u() as f32 / 2147483648.0 * 2.0 - 1.0
    }
    /// kind 0: world coordinates, 1: a coarse grid (repeats, flat shapes), 2: also special values, 3: any bits
    fn f(&mut self, kind: u32) -> f32 {
        const SPECIAL: [f32; 12] = [0.0, -0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e-40, -1e-42, 1e30, -3e38, 1e-20, 0.0316, 1.0];
        match kind {
            0 => self.unit() * 4096.0,
            1 => self.n(5) as f32 * 8.0 - 16.0,
            2 if self.n(6) == 0 => SPECIAL[self.n(12) as usize],
            2 => self.unit() * 10.0,
            _ => f32::from_bits(self.u() ^ self.u() << 9),
        }
    }
    fn floats(&mut self, n: usize, kind: u32) -> Vec<f32> {
        (0..n).map(|_| self.f(kind)).collect()
    }
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| if x.is_nan() { 0x7fc00000 } else { x.to_bits() }).collect()
}

fn log() -> String {
    let mut b = vec![0u8; 65536];
    let n = unsafe { C_mb_log_take(b.as_mut_ptr() as *mut c_char) };
    b.truncate(n);
    String::from_utf8(b).unwrap()
}

#[test]
fn dim_for_tess() {
    for size in -5..70 {
        for tess in -3..70 {
            assert_eq!(unsafe { C_Q3PatchDimForTess(size, tess) }, xrs_q3patch_dimfortess(size, tess), "{size} {tess}");
        }
    }
}

#[test]
fn tesselate() {
    let mut r = Rng(1);
    for case in 0..40_000 {
        let n = [3, 3, 2, 4, 1, 7][r.n(6) as usize];
        // mostly odd sizes, as maps have
        let (w, h) = if r.n(4) > 0 { (3 + 2 * r.n(4), 3 + 2 * r.n(4)) } else { (1 + r.n(8), 1 + r.n(8)) };
        let (tw, th) = if case % 500 == 0 { (r.i(80), r.i(20)) } else { (r.i(6), r.i(6)) };
        let (is, os) = (n + r.n(3), if r.n(8) == 0 { 1 + r.n(n + 1) } else { n + r.n(3) });
        let kind = r.n(4);
        let points = (w * h) as usize;
        let mut input = r.floats(points * is as usize, kind);
        let exact = input.clone();
        // the C reads past the end with even sizes: give it what the port uses, the last control point
        for _ in 0..2 * w + 4 {
            input.extend_from_within((points - 1) * is as usize..points * is as usize);
        }
        let (ow, oh) = (xrs_q3patch_dimfortess(w as c_int, tw), xrs_q3patch_dimfortess(h as c_int, th));
        let size = if w < 2 || h < 2 { 0 } else { (ow * oh - 1) as usize * os as usize + n as usize };
        let room = 200_000;
        let mut a = vec![7.25f32; size + room];
        let mut b = vec![7.25f32; size + 16];
        unsafe {
            C_Q3PatchTesselateFloat(n as c_int, os as c_int * 4, a.as_mut_ptr(), w as c_int, h as c_int, is as c_int * 4, input.as_ptr(), tw, th);
            xrs_q3patch_tesselatefloat(n as c_int, os as c_int * 4, b.as_mut_ptr(), w as c_int, h as c_int, is as c_int * 4, exact.as_ptr(), tw, th);
        }
        // the C writes past the end with even widths, which can show in the last vertices only if they overlap
        if w % 2 == 1 && h % 2 == 1 {
            assert_eq!(bits(&a[..size + 16]), bits(&b), "{w}x{h} n {n} tess {tw} {th} strides {is} {os} kind {kind}");
        } else {
            let stop = if os < n { size.saturating_sub(n as usize) } else { size };
            assert_eq!(bits(&a[..stop]), bits(&b[..stop]), "{w}x{h} n {n} tess {tw} {th} strides {is} {os} kind {kind}");
            assert!(b[size..].iter().all(|&x| x == 7.25));
        }
    }
}

#[test]
fn tesselation_factors() {
    let mut r = Rng(2);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..200_000 {
        let n = [3, 3, 3, 1, 2, 5][r.n(6) as usize];
        let (w, h) = (1 + r.n(9), 1 + r.n(9));
        // even sizes make the C read further: stay at odd ones
        let (w, h) = (w | 1, h | 1);
        let kind = r.n(4);
        let scale = [1.0, 0.001, 1e-6, 30.0, 0.0][r.n(5) as usize];
        let mut v = r.floats((w * h * n) as usize, kind);
        if kind < 2 {
            v.iter_mut().for_each(|x| *x *= scale);
        }
        let tolerance = [4.0, 15.0, 0.0, -1.0, 1e-30, f32::NAN, f32::INFINITY, 0.25][r.n(8) as usize];
        let (w, h, n) = (w as c_int, h as c_int, n as c_int);
        let (c, p) = unsafe {
            (
                (C_Q3PatchTesselationOnX(w, h, n, v.as_ptr(), tolerance), C_Q3PatchTesselationOnY(w, h, n, v.as_ptr(), tolerance)),
                (xrs_q3patch_tesselationonx(w, h, n, v.as_ptr(), tolerance), xrs_q3patch_tesselationony(w, h, n, v.as_ptr(), tolerance)),
            )
        };
        assert_eq!(c, p, "{w}x{h} n {n} kind {kind} tolerance {tolerance}");
        seen.insert(c.0);
    }
    assert!(seen.len() > 10, "{seen:?}");
}

#[test]
fn adjust_tesselation() {
    let mut r = Rng(3);
    let mut modified = 0;
    for case in 0..300_000 {
        let n = if r.n(5) > 0 { 3 } else { 1 + r.n(4) as usize };
        let size = |r: &mut Rng| if r.n(5) > 0 { 3 + 2 * r.n(3) } else { 1 + r.n(8) } as c_int;
        let info = |r: &mut Rng| PatchInfo { xsize: size(r), ysize: size(r), lods: [0; 2].map(|_| PatchLod { xtess: r.i(5), ytess: r.i(5) }) };
        let (mut a1, mut a2) = (info(&mut r), info(&mut r));
        // points of a grid, one patch moved along or turned to touch the other
        let special = r.n(20) == 0;
        let grid = |r: &mut Rng, p: &PatchInfo, dx: f32, dy: f32, turn: bool| {
            let mut v = vec![];
            for y in 0..p.ysize {
                for x in 0..p.xsize {
                    let (x, y) = if turn { (y, x) } else { (x, y) };
                    for c in 0..n {
                        let jitter = [0.0, 0.02, 0.05, -0.05, 0.0499][r.n(5) as usize];
                        v.push(if special && r.n(4) == 0 { r.f(3) } else { [x as f32 + dx, y as f32 + dy, 1.0, 2.0][c] + jitter });
                    }
                }
            }
            v
        };
        let v1 = grid(&mut r, &a1, 0.0, 0.0, false);
        let (dx, dy, turn) = (r.i(9) as f32 - 4.0, [0.0, r.i(9) as f32 - 4.0][r.n(2) as usize], r.n(2) == 0);
        let v2 = grid(&mut r, &a2, dx, dy, turn);
        let (mut b1, mut b2) = (a1, a2);
        let (c, p) = unsafe {
            (
                C_Q3PatchAdjustTesselation(n as c_int, &mut a1, v1.as_ptr(), &mut a2, v2.as_ptr()),
                xrs_q3patch_adjusttesselation(n as c_int, &mut b1, v1.as_ptr(), &mut b2, v2.as_ptr()),
            )
        };
        assert_eq!((c, a1, a2), (p, b1, b2), "case {case}");
        modified += c;
    }
    assert!(modified > 10_000, "{modified}");
}

#[test]
fn triangle_elements() {
    for w in -1..12 {
        for h in -1..12 {
            for first in [0, 1000, c_int::MAX - 5] {
                let mut a = vec![-7; 12 * 12 * 6];
                let mut b = a.clone();
                unsafe {
                    C_Q3PatchTriangleElements(a.as_mut_ptr(), w, h, first);
                    xrs_q3patch_triangleelements(b.as_mut_ptr(), w, h, first);
                }
                assert_eq!(a, b, "{w}x{h}");
            }
        }
    }
}

/// triangles with indices in first..first + nv
fn triangles(r: &mut Rng, nt: usize, first: usize, nv: usize) -> Vec<c_int> {
    let mut e = vec![];
    for t in 0..nt {
        let base = r.i(nv);
        match r.n(4) {
            // strips and quads: neighbouring triangles share vertices
            0 | 1 => (0..3).for_each(|k| e.push((t as c_int + k) % nv as c_int)),
            2 => e.extend([base, base, r.i(nv)]),
            _ => e.extend([r.i(nv), r.i(nv), r.i(nv)]),
        }
    }
    e.iter_mut().for_each(|e| *e += first as c_int);
    e
}

#[test]
fn normals_and_tangents() {
    let mut r = Rng(4);
    for case in 0..60_000 {
        let nv = 1 + r.below([3, 12, 80]) as usize;
        let nt = r.below([4, 12, 100]) as usize;
        let first = r.n(3) as usize * 5;
        let kind = r.n(4);
        let all = first + nv;
        // exactly as long as needed, so a tool like valgrind would see reads past the last vertex
        let v = r.floats(all * 3, kind);
        let tckind = r.n(4);
        let tc = r.floats(all * 2, tckind);
        let e = triangles(&mut r, nt, first, nv);
        let area = r.n(2) == 0;
        let junk = r.floats(all * 3 + 4, 0);
        let (mut na, mut nb) = (junk.clone(), junk.clone());
        // some vertices past the cleared range, as if the mesh went on
        let count = if r.n(10) == 0 { r.i(nv + 1) - 1 } else { nv as c_int };
        if count < 0 {
            continue;
        }
        unsafe {
            C_Mod_BuildNormals(first as c_int, count, nt as c_int, v.as_ptr(), e.as_ptr(), na.as_mut_ptr(), area);
            xrs_mod_buildnormals(first as c_int, count, nt as c_int, v.as_ptr(), e.as_ptr(), nb.as_mut_ptr(), area);
        }
        assert_eq!(bits(&na), bits(&nb), "normals {case} kind {kind} area {area}");
        let n = if r.n(3) == 0 { r.floats(all * 3, kind) } else { na };
        let (mut sa, mut sb, mut ta, mut tb) = (junk.clone(), junk.clone(), junk.clone(), junk);
        unsafe {
            C_Mod_BuildTextureVectorsFromNormals(first as c_int, count, nt as c_int, v.as_ptr(), tc.as_ptr(), n.as_ptr(), e.as_ptr(), sa.as_mut_ptr(), ta.as_mut_ptr(), area);
            xrs_mod_buildtexturevectorsfromnormals(first as c_int, count, nt as c_int, v.as_ptr(), tc.as_ptr(), n.as_ptr(), e.as_ptr(), sb.as_mut_ptr(), tb.as_mut_ptr(), area);
        }
        assert_eq!(bits(&sa), bits(&sb), "svectors {case} kinds {kind} {tckind} area {area}");
        assert_eq!(bits(&ta), bits(&tb), "tvectors {case} kinds {kind} {tckind} area {area}");
    }
}

#[test]
fn negative_indices_are_skipped() {
    let mut r = Rng(5);
    for _ in 0..5000 {
        let (nv, nt) = (20, r.n(20) as usize);
        let v = r.floats(nv * 3, 0);
        let mut e = triangles(&mut r, nt, 0, nv);
        for _ in 0..r.n(4) {
            if nt > 0 {
                let i = r.n(nt as u32 * 3) as usize;
                e[i] = -1 - r.u() as c_int;
            }
        }
        let good: Vec<c_int> = e.chunks(3).filter(|t| t.iter().all(|&i| i >= 0)).flatten().copied().collect();
        let (mut na, mut nb) = (vec![0.0; nv * 3], vec![0.0; nv * 3]);
        let mut out = vec![0; e.len()];
        let mut expect = vec![0; e.len()];
        unsafe {
            C_Mod_BuildNormals(0, nv as c_int, good.len() as c_int / 3, v.as_ptr(), good.as_ptr(), na.as_mut_ptr(), true);
            xrs_mod_buildnormals(0, nv as c_int, nt as c_int, v.as_ptr(), e.as_ptr(), nb.as_mut_ptr(), true);
            assert_eq!(bits(&na), bits(&nb));
            let n = C_Mod_RemoveDegenerateTriangles(good.len() as c_int / 3, good.as_ptr(), expect.as_mut_ptr(), v.as_ptr());
            assert_eq!(n, xrs_mod_removedegeneratetriangles(nt as c_int, e.as_ptr(), out.as_mut_ptr(), v.as_ptr()));
        }
        assert_eq!(expect, out);
    }
}

#[test]
fn degenerate_triangles() {
    let mut r = Rng(6);
    let (mut kept, mut dropped) = (0, 0);
    for case in 0..60_000 {
        let (nv, nt) = (1 + r.n(40) as usize, r.n(40) as usize);
        let kind = r.n(4);
        let mut v = r.floats(nv * 3, kind);
        if kind == 0 && r.n(2) == 0 {
            // areas around the limit
            v.iter_mut().for_each(|x| *x *= 0.00005);
        }
        let e = triangles(&mut r, nt, 0, nv);
        let (mut a, mut b) = (vec![-9; e.len() + 3], vec![-9; e.len() + 3]);
        let in_place = r.n(2) == 0;
        let (ca, cb);
        unsafe {
            if in_place {
                a[..e.len()].copy_from_slice(&e);
                b[..e.len()].copy_from_slice(&e);
                ca = C_Mod_RemoveDegenerateTriangles(nt as c_int, a.as_ptr(), a.as_mut_ptr(), v.as_ptr());
                cb = xrs_mod_removedegeneratetriangles(nt as c_int, b.as_ptr(), b.as_mut_ptr(), v.as_ptr());
            } else {
                ca = C_Mod_RemoveDegenerateTriangles(nt as c_int, e.as_ptr(), a.as_mut_ptr(), v.as_ptr());
                cb = xrs_mod_removedegeneratetriangles(nt as c_int, e.as_ptr(), b.as_mut_ptr(), v.as_ptr());
            }
        }
        assert_eq!((ca, &a), (cb, &b), "case {case} kind {kind}");
        kept += ca;
        dropped += nt as c_int - ca;
    }
    assert!(kept > 100_000 && dropped > 100_000, "{kept} {dropped}");
    // squared areas a few floats below, at and above the limit of 0.001
    let edge = 0.001f32.sqrt();
    let v: Vec<f32> = (-40..40).flat_map(|k| [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, f32::from_bits((edge.to_bits() as i32 + k) as u32), 0.0]).collect();
    let e: Vec<c_int> = (0..240).collect();
    let (mut a, mut b) = (vec![0; 240], vec![0; 240]);
    let c = unsafe { C_Mod_RemoveDegenerateTriangles(80, e.as_ptr(), a.as_mut_ptr(), v.as_ptr()) };
    assert_eq!(c, unsafe { xrs_mod_removedegeneratetriangles(80, e.as_ptr(), b.as_mut_ptr(), v.as_ptr()) });
    assert!(a == b && c > 30 && c < 50, "{c}");
}

#[test]
fn vertex_remap() {
    let mut r = Rng(7);
    for _ in 0..20_000 {
        let (nv, ne) = (1 + r.n(60) as usize, r.n(60) as usize);
        let e: Vec<c_int> = (0..ne).map(|_| r.i(nv)).collect();
        let (mut a, mut b) = (vec![5; nv + 2], vec![6; nv + 2]);
        a[nv..].fill(7);
        b[nv..].fill(7);
        unsafe {
            let c = C_Mod_BuildVertexRemapTableFromElements(ne as c_int, e.as_ptr(), nv as c_int, a.as_mut_ptr());
            assert_eq!(c, xrs_mod_buildvertexremaptable(ne as c_int, e.as_ptr(), nv as c_int, b.as_mut_ptr()));
        }
        assert_eq!(a, b);
        // indices outside the table: as if they weren't there
        let bad: Vec<c_int> = e.iter().flat_map(|&x| [x, -1, nv as c_int, c_int::MIN, c_int::MAX]).collect();
        unsafe { xrs_mod_buildvertexremaptable(bad.len() as c_int, bad.as_ptr(), nv as c_int, b.as_mut_ptr()) };
        assert_eq!(a, b);
    }
}

#[test]
fn validate_elements_and_messages() {
    let _one_log = LOG.lock().unwrap();
    let mut r = Rng(8);
    let mut invalid = 0;
    for case in 0..60_000 {
        let limit = if r.n(30) == 0 { 900 } else { r.pick([8, 40]) };
        let nt = r.n(limit) as usize;
        let first = [0, 100, 65500, 70000, -5][r.n(5) as usize];
        let nv = [1, 60, 3000, 0][(r.n(4)) as usize];
        let mut ei: Vec<c_int> = (0..nt * 3).map(|_| first + r.i(nv.max(1) as usize)).collect();
        let mut es: Vec<u16> = ei.iter().map(|&e| e as u16).collect();
        if nt > 0 {
            for _ in 0..r.n(4) {
                let i = r.n(nt as u32 * 3) as usize;
                match r.n(5) {
                    0 => ei[i] = first + nv,
                    1 => ei[i] = first - 1,
                    2 => es[i] = r.u() as u16,
                    3 => {
                        ei[i] = r.u() as c_int;
                        es[i] = ei[i] as u16;
                    }
                    _ => es[i] = es[i].wrapping_add(1),
                }
            }
        }
        let (use_i, use_s) = (r.n(4) > 0, r.n(4) > 0);
        // the messages contain the addresses, so both sides get the same buffers
        let (keep_i, keep_s) = (ei.clone(), es.clone());
        let nt = if r.n(50) == 0 { -(nt as c_int) } else { nt as c_int };
        let pi = if use_i { ei.as_mut_ptr() } else { std::ptr::null_mut() };
        let ps = if use_s { es.as_mut_ptr() } else { std::ptr::null_mut() };
        let file = c"file.c".as_ptr();
        let a = (unsafe { C_Mod_ValidateElements(pi, ps, nt, first, nv, file, case) }, log(), ei.clone(), es.clone());
        ei.copy_from_slice(&keep_i);
        es.copy_from_slice(&keep_s);
        let b = (unsafe { R_Mod_ValidateElements(pi, ps, nt, first, nv, file, case) }, log(), ei, es);
        assert_eq!(a, b, "case {case}");
        assert_eq!(a.0, a.1.is_empty());
        invalid += !a.0 as u32;
    }
    assert!(invalid > 20_000 && invalid < 55_000, "{invalid}");
}

/// the C side's message log is shared by all tests
static LOG: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn zeroed<T>() -> T {
    unsafe { std::mem::zeroed() }
}

#[test]
fn sorted_surfaces() {
    let mut r = Rng(9);
    for case in 0..20_000 {
        let ns = r.below([4, 30, 400]) as usize;
        let nt = 1 + r.below([2, 20, 300]) as usize;
        // addresses only: never read. Spaced like textures in an array, plus NULL.
        let spacing = [size_of::<texture_t>(), 1 << 40, 8][r.n(3) as usize];
        let textures: Vec<*mut texture_t> = (0..nt).map(|i| std::ptr::without_provenance_mut(i * spacing)).collect();
        let mut previous = 0;
        let mut a: Vec<msurface_t> = (0..ns)
            .map(|_| {
                let mut s: msurface_t = zeroed();
                if r.n(3) > 0 {
                    previous = r.n(nt as u32) as usize;
                }
                s.texture = textures[previous];
                s.included = r.n(2) == 0;
                s
            })
            .collect();
        let mut b = a.clone();
        let (mut la, mut lb) = (vec![-3; ns + 2], vec![-3; ns + 2]);
        let run = |f: unsafe extern "C" fn(*mut model_t), s: &mut Vec<msurface_t>, l: &mut Vec<c_int>| {
            let mut m: Box<model_t> = Box::new(zeroed());
            m.num_surfaces = ns as c_int;
            m.data_surfaces = s.as_mut_ptr();
            m.modelsurfaces_sorted = l.as_mut_ptr();
            m.submodelsurfaces_start = 5;
            m.submodelsurfaces_end = 6;
            unsafe { f(&mut *m) };
            (m.submodelsurfaces_start, m.submodelsurfaces_end, s.iter().all(|s| s.included))
        };
        let ra = run(c_sort, &mut a, &mut la);
        let rb = run(xrs_mod_mesh_makesortedsurfaces, &mut b, &mut lb);
        assert_eq!((ra, la), (rb, lb), "case {case}: {ns} surfaces, {nt} textures");
    }
}

unsafe extern "C" fn c_sort(m: *mut model_t) {
    C_Mod_Mesh_MakeSortedSurfaces(m)
}

#[test]
fn compute_bounds() {
    let mut r = Rng(10);
    for case in 0..150_000 {
        let nv = r.below([4, 9, 60]) as usize;
        let mut v = match r.n(5) {
            // zeros of both signs
            4 => (0..nv * 3).map(|_| [0.0, -0.0, 0.0, -0.0, 1.0, -1.0, f32::NAN][r.below([4, 5, 7]) as usize]).collect(),
            k => r.floats(nv * 3, k),
        };
        let mut run = |f: unsafe extern "C" fn(*mut model_t)| {
            let mut m: Box<model_t> = Box::new(zeroed());
            m.surfmesh.num_vertices = nv as c_int;
            m.surfmesh.data_vertex3f = v.as_mut_ptr();
            for x in [&mut m.normalmins, &mut m.yawmaxs, &mut m.rotatedmins] {
                *x = [3.0; 3];
            }
            m.radius = 9.0;
            unsafe { f(&mut *m) };
            let mut out = [m.normalmins, m.normalmaxs, m.yawmins, m.yawmaxs, m.rotatedmins, m.rotatedmaxs].concat();
            out.extend([m.radius, m.radius2]);
            bits(&out)
        };
        let (a, b) = (run(c_bounds), run(xrs_mod_mesh_computebounds));
        assert_eq!(a, b, "case {case}: {v:?}");
    }
}

unsafe extern "C" fn c_bounds(m: *mut model_t) {
    C_Mod_Mesh_ComputeBounds(m)
}

#[test]
fn mesh_validate() {
    let _one_log = LOG.lock().unwrap();
    let mut r = Rng(11);
    let mut corrupt = 0;
    for _ in 0..30_000 {
        let ns = r.n(6) as usize;
        let mut surfaces: Vec<msurface_t> = vec![];
        let (mut e, mut nv) = (vec![], 0);
        for _ in 0..ns {
            let mut s: msurface_t = zeroed();
            s.num_firstvertex = nv;
            s.num_vertices = r.i(9);
            s.num_firsttriangle = e.len() as c_int / 3;
            s.num_triangles = r.i(7);
            for _ in 0..s.num_triangles * 3 {
                e.push(if r.n(60) == 0 || s.num_vertices == 0 { r.u() as c_int - (1 << 30) } else { nv + r.i(s.num_vertices as usize) });
            }
            nv += s.num_vertices;
            surfaces.push(s);
        }
        let mut run = |f: unsafe extern "C" fn(*mut model_t)| {
            let mut m: Box<model_t> = Box::new(zeroed());
            let mut e = e.clone();
            m.num_surfaces = ns as c_int;
            m.data_surfaces = surfaces.as_mut_ptr();
            m.surfmesh.data_element3i = e.as_mut_ptr();
            unsafe { f(&mut *m) };
            (e, log())
        };
        let (a, b) = (run(c_validate), run(r_validate));
        assert_eq!(a, b);
        corrupt += !a.1.is_empty() as u32;
    }
    assert!(corrupt > 5000, "{corrupt}");
}

unsafe extern "C" fn c_validate(m: *mut model_t) {
    C_Mod_Mesh_Validate(m)
}
unsafe extern "C" fn r_validate(m: *mut model_t) {
    R_Mod_Mesh_Validate(m)
}

/// alternates C and Rust, prints the fastest time of each
fn compare(name: &str, mut c: impl FnMut(), mut rust: impl FnMut()) {
    let time = |f: &mut dyn FnMut(), loops: u32| {
        let t = std::time::Instant::now();
        (0..loops).for_each(|_| f());
        t.elapsed().as_nanos() as f64 / loops as f64
    };
    let loops = (200_000.0 / time(&mut c, 20)).max(1.0) as u32;
    let (mut a, mut b) = (f64::MAX, f64::MAX);
    for _ in 0..300 {
        a = a.min(time(&mut c, loops));
        b = b.min(time(&mut rust, loops));
    }
    println!("{name:34} C {a:10.0} ns  Rust {b:10.0} ns  {:.2}x", a / b);
}

#[test]
#[ignore]
fn bench() {
    let mut r = Rng(12);
    unsafe {
        for (name, nv, nt, quads) in [("beam 8v", 8usize, 4usize, true), ("quads 400v", 400, 200, true), ("model 3000v", 3000, 5000, false)] {
            let v = r.floats(nv * 3, 0);
            let tc = r.floats(nv * 2, 2).iter().map(|x| if x.abs() < 100.0 { *x } else { 0.5 }).collect::<Vec<_>>();
            let e: Vec<c_int> = if quads {
                (0..nv as c_int / 4).flat_map(|q| [0, 1, 2, 0, 2, 3].map(|k| q * 4 + k)).collect()
            } else {
                // a model's triangles use vertices near each other
                (0..nt).flat_map(|t| [0, 1, 2].map(|_| ((t * nv / nt + r.n(30) as usize) % nv) as c_int)).collect()
            };
            assert_eq!(e.len(), nt * 3);
            let (nvi, nti) = (nv as c_int, nt as c_int);
            let mut n = vec![0.0; nv * 3];
            let mut n2 = n.clone();
            for area in [true, false] {
                compare(
                    &format!("normals {name} area {area}"),
                    || C_Mod_BuildNormals(0, nvi, nti, v.as_ptr(), e.as_ptr(), n.as_mut_ptr(), area),
                    || xrs_mod_buildnormals(0, nvi, nti, v.as_ptr(), e.as_ptr(), n2.as_mut_ptr(), area),
                );
            }
            let (mut s, mut t) = (n.clone(), n.clone());
            let (mut s2, mut t2) = (n.clone(), n.clone());
            for area in [true, false] {
                compare(
                    &format!("tangents {name} area {area}"),
                    || C_Mod_BuildTextureVectorsFromNormals(0, nvi, nti, v.as_ptr(), tc.as_ptr(), n.as_ptr(), e.as_ptr(), s.as_mut_ptr(), t.as_mut_ptr(), area),
                    || xrs_mod_buildtexturevectorsfromnormals(0, nvi, nti, v.as_ptr(), tc.as_ptr(), n.as_ptr(), e.as_ptr(), s2.as_mut_ptr(), t2.as_mut_ptr(), area),
                );
            }
            let (mut o, mut o2) = (e.clone(), e.clone());
            compare(
                &format!("degenerate {name}"),
                || { C_Mod_RemoveDegenerateTriangles(nti, e.as_ptr(), o.as_mut_ptr(), v.as_ptr()); },
                || { xrs_mod_removedegeneratetriangles(nti, e.as_ptr(), o2.as_mut_ptr(), v.as_ptr()); },
            );
            let (mut ei, mut es) = (e.clone(), e.iter().map(|&e| e as u16).collect::<Vec<_>>());
            let (pi, ps) = (ei.as_mut_ptr(), es.as_mut_ptr());
            compare(
                &format!("validate {name}"),
                || assert!(C_Mod_ValidateElements(pi, ps, nti, 0, nvi, c"".as_ptr(), 0)),
                || assert!(R_Mod_ValidateElements(pi, ps, nti, 0, nvi, c"".as_ptr(), 0)),
            );
            compare(
                &format!("remap {name}"),
                || { C_Mod_BuildVertexRemapTableFromElements(nti * 3, e.as_ptr(), nvi, o.as_mut_ptr()); },
                || { xrs_mod_buildvertexremaptable(nti * 3, e.as_ptr(), nvi, o2.as_mut_ptr()); },
            );
            let mut m: Box<model_t> = Box::new(zeroed());
            m.surfmesh.num_vertices = nvi;
            m.surfmesh.data_vertex3f = v.as_ptr() as *mut f32;
            let m: *mut model_t = &mut *m;
            compare(&format!("bounds {name}"), || C_Mod_Mesh_ComputeBounds(m), || xrs_mod_mesh_computebounds(m));
        }
        for (ns, nt) in [(1usize, 1u32), (4, 3), (12, 8), (60, 20), (300, 40)] {
            let mut surfaces: Vec<msurface_t> = (0..ns)
                .map(|_| {
                    let mut s: msurface_t = zeroed();
                    s.texture = std::ptr::without_provenance_mut((1 + r.n(nt) as usize) * size_of::<texture_t>());
                    s
                })
                .collect();
            let mut list = vec![0; ns];
            let mut m: Box<model_t> = Box::new(zeroed());
            m.num_surfaces = ns as c_int;
            m.data_surfaces = surfaces.as_mut_ptr();
            m.modelsurfaces_sorted = list.as_mut_ptr();
            let m: *mut model_t = &mut *m;
            compare(&format!("sort {ns} surfaces {nt} textures"), || C_Mod_Mesh_MakeSortedSurfaces(m), || xrs_mod_mesh_makesortedsurfaces(m));
        }
        for (w, tess) in [(3, 1), (3, 4), (9, 3)] {
            let v = r.floats((w * w * 4) as usize, 0);
            let d = xrs_q3patch_dimfortess(w, tess);
            let mut o = vec![0.0; (d * d * 4) as usize];
            let mut o2 = o.clone();
            for n in [2, 3, 4] {
                compare(
                    &format!("tesselate {w}x{w} tess {tess} n {n}"),
                    || C_Q3PatchTesselateFloat(n, n * 4, o.as_mut_ptr(), w, w, n * 4, v.as_ptr(), tess, tess),
                    || xrs_q3patch_tesselatefloat(n, n * 4, o2.as_mut_ptr(), w, w, n * 4, v.as_ptr(), tess, tess),
                );
            }
            compare(
                &format!("factors {w}x{w}"),
                || { std::hint::black_box((C_Q3PatchTesselationOnX(w, w, 3, v.as_ptr(), 4.0), C_Q3PatchTesselationOnY(w, w, 3, v.as_ptr(), 4.0))); },
                || { std::hint::black_box((xrs_q3patch_tesselationonx(w, w, 3, v.as_ptr(), 4.0), xrs_q3patch_tesselationony(w, w, 3, v.as_ptr(), 4.0))); },
            );
            let mut e = vec![0; (d * d * 6) as usize];
            let mut e2 = e.clone();
            compare(&format!("elements {d}x{d}"), || C_Q3PatchTriangleElements(e.as_mut_ptr(), d, d, 5), || xrs_q3patch_triangleelements(e2.as_mut_ptr(), d, d, 5));
            // patches of a map: most pairs are apart, but walls share x or y
            let far: Vec<f32> = v.iter().enumerate().map(|(i, x)| if i % 3 == 0 { *x } else { x + 9000.0 }).collect();
            let info = PatchInfo { xsize: w, ysize: w, lods: [PatchLod { xtess: 1, ytess: 1 }; 2] };
            for (name, other) in [("apart", &far), ("same place", &v)] {
                let (mut a1, mut a2, mut b1, mut b2) = (info, info, info, info);
                compare(
                    &format!("adjust {w}x{w} {name}"),
                    || { C_Q3PatchAdjustTesselation(3, &mut a1, v.as_ptr(), &mut a2, other.as_ptr()); },
                    || { xrs_q3patch_adjusttesselation(3, &mut b1, v.as_ptr(), &mut b2, other.as_ptr()); },
                );
            }
        }
    }
}
