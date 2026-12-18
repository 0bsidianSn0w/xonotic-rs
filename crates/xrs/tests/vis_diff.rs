// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! World visibility: the Rust PVS leaf walk, surface frustum culling and cluster leaf table against the engine's C
//! (gl_rsurf.c), on random worlds: leafs with random boxes, clusters (some leafs outside every cluster, some
//! models with a leaf past the last cluster, PVS data too short for the clusters), surfaces shared between leafs,
//! sparse and dense PVS bit patterns, frustums of random, axis-aligned and degenerate planes (zero, huge, NaN and
//! infinite components, 4 to 6 planes, the nearclip plane 4 skipped), r_trippy on and off.
//! Compared: the cluster table arrays, the leaf count, and every leaf and surface flag.
#![cfg(feature = "difftest")]

use xrs::sys::{mleaf_t, model_t, mplane_t, msurface_t};
use xrs::vis::*;

extern "C" {
    fn C_R_View_WorldVisibility_PVSLeafs(m: *mut model_t, p: *const mplane_t, n: i32, trippy: i32, pvs: *const u8, lv: *mut u8, sv: *mut u8) -> i32;
    fn C_R_View_WorldVisibility_CullSurfacesFrustum(m: *mut model_t, p: *const mplane_t, n: i32, trippy: i32, sv: *mut u8);
    fn C_R_View_WorldVisibility_MakeClusterLeafs(m: *mut model_t);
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
    fn f(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * (self.u() as f32 / 2147483648.0)
    }
}

/// one random world: everything the visibility functions read
struct World {
    leafs: Vec<mleaf_t>,
    marks: Vec<Vec<i32>>,
    surfaces: Vec<msurface_t>,
    leafclusters: Vec<i32>,
    nclusters: i32,
    clusterbytes: i32,
    sstart: i32,
    send: i32,
}

fn world(r: &mut Rng) -> World {
    let nleafs = 1 + r.n(600) as usize;
    let nclusters = 1 + r.n(300) as i32;
    let nsurf = 1 + r.n(2000) as usize;
    let mut leafs: Vec<mleaf_t> = (0..nleafs).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut marks = vec![];
    for l in leafs.iter_mut() {
        let c = [r.f(-4000.0, 4000.0), r.f(-4000.0, 4000.0), r.f(-1000.0, 1000.0)];
        let e = r.f(0.0, 600.0);
        for k in 0..3 {
            l.mins[k] = c[k] - e * r.f(0.0, 1.0);
            l.maxs[k] = c[k] + e * r.f(0.0, 1.0);
        }
        l.clusterindex = if r.n(8) == 0 { -1 } else { r.n(nclusters as u32) as i32 };
        let m: Vec<i32> = (0..r.n(12)).map(|_| r.n(nsurf as u32) as i32).collect();
        marks.push(m);
    }
    if r.n(10) == 0 {
        let k = r.n(nleafs as u32) as usize;
        leafs[k].clusterindex = nclusters + r.n(5) as i32; // past the clusters: no table
    }
    let mut surfaces: Vec<msurface_t> = (0..nsurf).map(|_| unsafe { std::mem::zeroed() }).collect();
    for s in surfaces.iter_mut() {
        let c = [r.f(-4000.0, 4000.0), r.f(-4000.0, 4000.0), r.f(-1000.0, 1000.0)];
        let e = r.f(0.0, 300.0);
        for k in 0..3 {
            s.mins[k] = c[k] - e;
            s.maxs[k] = c[k] + e * r.f(0.0, 2.0);
        }
    }
    let leafclusters = leafs.iter().map(|l| l.clusterindex).collect();
    let full = (nclusters + 7) >> 3;
    let clusterbytes = match r.n(12) {
        0 => 0,
        1 => full - 1,
        _ => full + r.n(3) as i32,
    };
    let sstart = if r.n(3) == 0 { r.n(nsurf as u32) as i32 } else { 0 };
    let send = sstart + r.n((nsurf as i32 - sstart) as u32 + 1) as i32;
    World { leafs, marks, surfaces, leafclusters, nclusters, clusterbytes, sstart, send }
}

/// a model over `w` (its arrays stay owned by `w`)
unsafe fn model(w: &mut World) -> Box<model_t> {
    let mut m: Box<model_t> = Box::new(std::mem::zeroed());
    for (l, mk) in w.leafs.iter_mut().zip(w.marks.iter_mut()) {
        l.numleafsurfaces = mk.len() as i32;
        l.firstleafsurface = mk.as_mut_ptr();
    }
    m.brush.num_leafs = w.leafs.len() as i32;
    m.brush.data_leafs = w.leafs.as_mut_ptr();
    m.brush.data_leafclusters = w.leafclusters.as_mut_ptr();
    m.brush.num_pvsclusters = w.nclusters;
    m.brush.num_pvsclusterbytes = w.clusterbytes;
    m.data_surfaces = w.surfaces.as_mut_ptr();
    m.num_surfaces = w.surfaces.len() as i32;
    m.submodelsurfaces_start = w.sstart;
    m.submodelsurfaces_end = w.send;
    m
}

/// `boxes`: some planes touch the furthest corner of one of them exactly (computed as the C sums it), where the
/// rounding of the test decides the outcome
fn frustum(r: &mut Rng, boxes: &[([f32; 3], [f32; 3])]) -> Vec<mplane_t> {
    let n = 4 + r.n(3) as usize;
    (0..n)
        .map(|_| {
            let mut p: mplane_t = unsafe { std::mem::zeroed() };
            let mut nrm = match r.n(10) {
                0 => {
                    let mut a = [0.0f32; 3];
                    a[r.n(3) as usize] = if r.n(2) == 0 { 1.0 } else { -1.0 };
                    a
                }
                1 => [0.0, 0.0, 0.0],
                2 => [r.f(-1.0, 1.0), -0.0, r.f(-1e30, 1e30)],
                _ => {
                    let v = [r.f(-1.0, 1.0), r.f(-1.0, 1.0), r.f(-1.0, 1.0)];
                    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
                    [v[0] / l, v[1] / l, v[2] / l]
                }
            };
            if r.n(40) == 0 {
                nrm[r.n(3) as usize] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY][r.n(3) as usize];
            }
            let dist = match r.n(20) {
                0 => f32::NAN,
                1 => f32::INFINITY,
                2..=9 if !boxes.is_empty() => {
                    let (mn, mx) = boxes[r.n(boxes.len() as u32) as usize];
                    let s = |k: usize| (nrm[k] * mn[k]).max(nrm[k] * mx[k]);
                    let d = (s(0) + s(1)) + s(2);
                    // on it, or one step either side
                    match r.n(3) { 0 => d, 1 => f32::from_bits(d.to_bits().wrapping_add(1)), _ => f32::from_bits(d.to_bits().wrapping_sub(1)) }
                }
                _ => r.f(-3000.0, 3000.0),
            };
            p.__bindgen_anon_1.__bindgen_anon_1.normal = nrm;
            p.__bindgen_anon_1.__bindgen_anon_1.dist = dist;
            // as the engine sets it: bit k = normal[k] < 0
            p.signbits = (0..3).map(|k| ((nrm[k] < 0.0) as i32) << k).sum();
            p
        })
        .collect()
}

fn pvs(r: &mut Rng, bytes: usize) -> Vec<u8> {
    let mode = r.n(4);
    (0..bytes + 8)
        .map(|_| match mode {
            0 => r.u() as u8,
            1 => if r.n(20) == 0 { r.u() as u8 } else { 0 },
            2 => if r.n(200) == 0 { 1 << r.n(8) } else { 0 },
            _ => if r.n(3) == 0 { 0xff } else { 0 },
        })
        .collect()
}

unsafe fn arr<T: Copy>(p: *const T, n: usize) -> Vec<T> {
    if p.is_null() { vec![] } else { std::slice::from_raw_parts(p, n).to_vec() }
}

#[test]
fn visibility_matches() {
    let mut r = Rng(11);
    let (mut tables, mut leafs_marked, mut culled) = (0, 0u64, 0u64);
    unsafe {
        for _ in 0..3000 {
            let mut wc = world(&mut r);
            let mut wr = World {
                leafs: wc.leafs.clone(),
                marks: wc.marks.clone(),
                surfaces: wc.surfaces.clone(),
                leafclusters: wc.leafclusters.clone(),
                nclusters: wc.nclusters,
                clusterbytes: wc.clusterbytes,
                sstart: wc.sstart,
                send: wc.send,
            };
            let mut mc = model(&mut wc);
            let mut mr = model(&mut wr);
            // the cluster table (sometimes left out, as the per-leaf walk must also match)
            let usetable = r.n(4) != 0;
            if usetable {
                C_R_View_WorldVisibility_MakeClusterLeafs(&mut *mc);
                xrs_vis_make_cluster_leafs(&mut *mr);
                assert_eq!(mc.brush.clusterleafs_checked, mr.brush.clusterleafs_checked);
                assert_eq!(mc.brush.data_clusterleafs_start.is_null(), mr.brush.data_clusterleafs_start.is_null());
                if !mc.brush.data_clusterleafs_start.is_null() {
                    tables += 1;
                    let n = mc.brush.num_pvsclusters as usize;
                    let sc = arr(mc.brush.data_clusterleafs_start, n + 1);
                    assert_eq!(sc, arr(mr.brush.data_clusterleafs_start, n + 1), "cluster starts");
                    let total = sc[n] as usize;
                    assert_eq!(arr(mc.brush.data_clusterleafs, total), arr(mr.brush.data_clusterleafs, total), "cluster leafs");
                }
            }
            let nleafs = wc.leafs.len();
            let nsurf = wc.surfaces.len();
            for _ in 0..6 {
                let boxes: Vec<_> = wc.leafs.iter().map(|l| (l.mins, l.maxs)).chain(wc.surfaces.iter().map(|x| (x.mins, x.maxs))).collect();
                let planes = frustum(&mut r, &boxes);
                let trippy = (r.n(15) == 0) as i32;
                let bits = pvs(&mut r, ((wc.nclusters + 7) >> 3) as usize);
                // flags start random: the walk only ever sets them
                let lv0: Vec<u8> = (0..nleafs).map(|_| (r.n(10) == 0) as u8).collect();
                let sv0: Vec<u8> = (0..nsurf).map(|_| (r.n(10) == 0) as u8).collect();
                let (mut lvc, mut svc, mut lvr, mut svr) = (lv0.clone(), sv0.clone(), lv0.clone(), sv0.clone());
                let np = planes.len() as i32;
                let a = C_R_View_WorldVisibility_PVSLeafs(&mut *mc, planes.as_ptr(), np, trippy, bits.as_ptr(), lvc.as_mut_ptr(), svc.as_mut_ptr());
                let b = xrs_vis_pvs_leafs(&mut *mr, planes.as_ptr(), np, trippy, bits.as_ptr(), lvr.as_mut_ptr(), svr.as_mut_ptr());
                assert_eq!(a, b, "leaf count");
                assert_eq!(lvc, lvr, "leaf flags");
                assert_eq!(svc, svr, "surface flags after the leaf walk");
                leafs_marked += a as u64;
                // then the surface culling, on the surface flags the walk left
                C_R_View_WorldVisibility_CullSurfacesFrustum(&mut *mc, planes.as_ptr(), np, trippy, svc.as_mut_ptr());
                xrs_vis_cull_surfaces(&mut *mr, planes.as_ptr(), np, trippy, svr.as_mut_ptr());
                assert_eq!(svc, svr, "surface flags after culling");
                culled += svc.iter().zip(&svr).filter(|(x, _)| **x == 0).count() as u64;
            }
        }
    }
    // the inputs must exercise both outcomes
    assert!(tables > 1500 && leafs_marked > 100_000 && culled > 1_000_000, "tables {tables} leafs {leafs_marked} culled {culled}");
}
