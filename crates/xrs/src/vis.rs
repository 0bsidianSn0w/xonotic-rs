// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), David Knapp (Cloudwalk), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rsurf.c and gl_rmain.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! World visibility: which leafs and surfaces of the world model are drawn (replaces the PVS leaf walk, the
//! surface frustum culling and the cluster leaf table of R_View_WorldVisibility in engine/gl_rsurf.c).
//! Exact: the same frustum test as the engine's C on this CPU (SSE on x86-64, R_CullFrustum's corner test
//! elsewhere), the same leafs in the same order, the same flags.

use crate::sys::{mleaf_t, model_t, mplane_t};
use std::ffi::c_void;
use std::ptr;

extern "C" {
    /// Mem_Alloc(pool, size) of the engine (zeroed)
    fn xrs_mem_alloc(pool: *mut c_void, size: usize) -> *mut c_void;
}

/// R_FrustumSIMD_*: the view frustum minus the nearclip plane (index 4); `trippy` (r_trippy) culls nothing
#[cfg(target_arch = "x86_64")]
mod frustum {
    use crate::sys::{mplane_t, vec3_t};
    use std::arch::x86_64::*;

    pub struct Frustum {
        n: [[__m128; 3]; 2],
        d: [__m128; 2],
        never: bool,
    }

    impl Frustum {
        /// planes: `numplanes` (at most 6, r_refdef.view.frustum) valid planes
        pub unsafe fn new(planes: *const mplane_t, numplanes: i32, trippy: i32) -> Frustum {
            // unused slots never cull anything: 0 < -1 is false
            let mut n = [[0f32; 8]; 3];
            let mut d = [-1f32; 8];
            let mut k = 0;
            for i in 0..numplanes.max(0) as usize {
                if i == 4 {
                    continue;
                }
                let p = (*planes.add(i)).__bindgen_anon_1.__bindgen_anon_1;
                for j in 0..3 {
                    n[j][k] = p.normal[j];
                }
                d[k] = p.dist;
                k += 1;
            }
            let row = |a: &[f32; 8], i: usize| _mm_loadu_ps(a.as_ptr().add(i * 4));
            Frustum {
                n: [[row(&n[0], 0), row(&n[1], 0), row(&n[2], 0)], [row(&n[0], 1), row(&n[1], 1), row(&n[2], 1)]],
                d: [row(&d, 0), row(&d, 1)],
                never: trippy != 0,
            }
        }

        /// true = the box is off screen; the larger product per axis belongs to the corner furthest along
        /// the normal, summed x + y then + z, as the C
        #[inline]
        pub fn cull(&self, mins: &vec3_t, maxs: &vec3_t) -> bool {
            if self.never {
                return false;
            }
            unsafe {
                for i in 0..2 {
                    let s = |j: usize| _mm_max_ps(_mm_mul_ps(self.n[i][j], _mm_set1_ps(mins[j])), _mm_mul_ps(self.n[i][j], _mm_set1_ps(maxs[j])));
                    let sum = _mm_add_ps(_mm_add_ps(s(0), s(1)), s(2));
                    if _mm_movemask_ps(_mm_cmplt_ps(sum, self.d[i])) != 0 {
                        return true;
                    }
                }
            }
            false
        }
    }
}

/// without SSE the C uses R_CullFrustum's own test: per plane the corner picked by its sign bits
#[cfg(not(target_arch = "x86_64"))]
mod frustum {
    use crate::sys::{mplane_t, vec3_t};

    pub struct Frustum {
        planes: [([f32; 3], f32, i32); 8],
        len: usize,
        never: bool,
    }

    impl Frustum {
        pub unsafe fn new(planes: *const mplane_t, numplanes: i32, trippy: i32) -> Frustum {
            let mut f = Frustum { planes: [([0.0; 3], 0.0, 0); 8], len: 0, never: trippy != 0 };
            for i in 0..numplanes.max(0) as usize {
                if i == 4 {
                    continue;
                }
                let p = &*planes.add(i);
                let nd = p.__bindgen_anon_1.__bindgen_anon_1;
                f.planes[f.len] = (nd.normal, nd.dist, p.signbits);
                f.len += 1;
            }
            f
        }

        #[inline]
        pub fn cull(&self, mins: &vec3_t, maxs: &vec3_t) -> bool {
            if self.never {
                return false;
            }
            for &(n, dist, sb) in &self.planes[..self.len] {
                let c = [
                    if sb & 1 != 0 { mins[0] } else { maxs[0] },
                    if sb & 2 != 0 { mins[1] } else { maxs[1] },
                    if sb & 4 != 0 { mins[2] } else { maxs[2] },
                ];
                if n[0] * c[0] + n[1] * c[1] + n[2] * c[2] < dist {
                    return true;
                }
            }
            false
        }
    }
}

use frustum::Frustum;

/// true if the 8 bytes at `p` are all 0 (the C's memcpy into a uint64_t)
#[inline]
unsafe fn zero8(p: *const u8) -> bool {
    ptr::read_unaligned(p as *const u64) == 0
}

/// marks one on-screen leaf and its surfaces
#[inline]
unsafe fn mark(leaf: &mleaf_t, j: usize, leafvisible: *mut u8, surfacevisible: *mut u8) {
    *leafvisible.add(j) = 1;
    for i in 0..leaf.numleafsurfaces.max(0) as usize {
        *surfacevisible.add(*leaf.firstleafsurface.add(i) as isize as usize) = 1;
    }
}

/// `R_View_WorldVisibility_PVSLeafs`: marks the leafs of the clusters in `pvs` that are on screen, and their
/// surfaces; returns how many leafs it marked. With the cluster leaf table (and a PVS) it visits only the
/// clusters whose bits are set, otherwise every leaf through data_leafclusters.
///
/// # Safety
/// As the C: a loaded brush model with data_leafclusters (and the cluster table if set), `pvs` covering its
/// clusters, flag arrays covering its leafs and surfaces.
#[no_mangle]
pub unsafe extern "C" fn xrs_vis_pvs_leafs(
    model: *mut model_t,
    planes: *const mplane_t,
    numplanes: i32,
    trippy: i32,
    pvs: *const u8,
    leafvisible: *mut u8,
    surfacevisible: *mut u8,
) -> i32 {
    let f = Frustum::new(planes, numplanes, trippy);
    let b = &(*model).brush;
    let mut count = 0;
    if !b.data_clusterleafs_start.is_null() && !pvs.is_null() {
        let nclusters = b.num_pvsclusters;
        let nbytes = (nclusters + 7) >> 3;
        let mut byte = 0;
        while byte < nbytes {
            if byte + 8 <= nbytes && zero8(pvs.add(byte as usize)) {
                byte += 8;
                continue;
            }
            let bits = *pvs.add(byte as usize);
            if bits != 0 {
                for bit in 0..8 {
                    let c = byte * 8 + bit;
                    if bits & (1 << bit) == 0 || c >= nclusters {
                        continue;
                    }
                    let (k0, k1) = (*b.data_clusterleafs_start.add(c as usize), *b.data_clusterleafs_start.add(c as usize + 1));
                    for k in k0..k1 {
                        let j = *b.data_clusterleafs.add(k as usize) as usize;
                        let leaf = &*b.data_leafs.add(j);
                        if !f.cull(&leaf.mins, &leaf.maxs) {
                            count += 1;
                            mark(leaf, j, leafvisible, surfacevisible);
                        }
                    }
                }
            }
            byte += 1;
        }
    } else {
        for j in 0..b.num_leafs.max(0) as usize {
            let c = *b.data_leafclusters.add(j);
            // CHECKPVSBIT
            if c < 0 || *pvs.add((c >> 3) as usize) & (1 << (c & 7)) == 0 {
                continue;
            }
            let leaf = &*b.data_leafs.add(j);
            if !f.cull(&leaf.mins, &leaf.maxs) {
                count += 1;
                mark(leaf, j, leafvisible, surfacevisible);
            }
        }
    }
    count
}

/// `R_View_WorldVisibility_CullSurfacesFrustum`: clears the flags of the marked surfaces that are off screen.
///
/// # Safety
/// A loaded model whose submodel surface range `surfacevisible` covers.
#[no_mangle]
pub unsafe extern "C" fn xrs_vis_cull_surfaces(model: *mut model_t, planes: *const mplane_t, numplanes: i32, trippy: i32, surfacevisible: *mut u8) {
    let f = Frustum::new(planes, numplanes, trippy);
    let m = &*model;
    let end = m.submodelsurfaces_end;
    let mut s = m.submodelsurfaces_start;
    while s < end {
        // most surfaces are not visible, so skip over them quickly
        if s + 8 <= end && zero8(surfacevisible.add(s as usize)) {
            s += 8;
            continue;
        }
        let v = surfacevisible.add(s as usize);
        if *v != 0 {
            let surf = &*m.data_surfaces.add(s as usize);
            if f.cull(&surf.mins, &surf.maxs) {
                *v = 0;
            }
        }
        s += 1;
    }
}

/// `R_View_WorldVisibility_MakeClusterLeafs`: the leafs of each PVS cluster as one array, in leaf order within
/// a cluster (data_clusterleafs, indexed by data_clusterleafs_start[cluster .. cluster + 1]). Left out (no
/// table) when the model's PVS data doesn't cover its clusters or a leaf's cluster is out of range: the per-leaf
/// walk handles those exactly as upstream.
///
/// # Safety
/// A loaded brush model.
#[no_mangle]
pub unsafe extern "C" fn xrs_vis_make_cluster_leafs(model: *mut model_t) {
    let m = &mut *model;
    let b = &mut m.brush;
    b.clusterleafs_checked = true;
    let n = b.num_pvsclusters;
    if n <= 0 || b.num_pvsclusterbytes == 0 || b.num_pvsclusterbytes < ((n + 7) >> 3) {
        return;
    }
    let leafs = std::slice::from_raw_parts(b.data_leafs, b.num_leafs.max(0) as usize);
    if leafs.iter().any(|l| l.clusterindex >= n) {
        return; // the per-leaf loop reads such bits past the clusters; keep it exactly
    }
    let n = n as usize;
    let start = xrs_mem_alloc(m.mempool as *mut c_void, (n + 1) * 4) as *mut i32;
    let start = std::slice::from_raw_parts_mut(start, n + 1);
    start.fill(0);
    for l in leafs {
        if l.clusterindex >= 0 {
            start[l.clusterindex as usize + 1] += 1;
        }
    }
    for c in 0..n {
        start[c + 1] += start[c];
    }
    let total = start[n] as usize;
    let data = xrs_mem_alloc(m.mempool as *mut c_void, total.max(1) * 4) as *mut i32;
    // start[c] serves as the cursor of cluster c; afterwards it holds the old start[c + 1], so shift back
    for (j, l) in leafs.iter().enumerate() {
        if l.clusterindex >= 0 {
            let c = l.clusterindex as usize;
            *data.add(start[c] as usize) = j as i32;
            start[c] += 1;
        }
    }
    for c in (1..=n).rev() {
        start[c] = start[c - 1];
    }
    start[0] = 0;
    b.data_clusterleafs = data;
    b.data_clusterleafs_start = start.as_mut_ptr();
}
