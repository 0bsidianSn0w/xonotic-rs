// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_brush.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! How finely the curved surfaces of a map are divided, so that neighbours meet without a gap.

use super::lump::Subdivisions;
use crate::meshbuild::curves::{largest_area, tesselation_for, xrs_q3patch_adjusttesselation, PatchInfo, PatchLod};
use core::ffi::c_int;

/// indices of `PatchInfo::lods`
pub const LOD_COLLISION: usize = 0;
pub const LOD_VISUAL: usize = 1;

/// a curved surface
pub struct Patch {
    pub info: PatchInfo,
    /// number of its face
    pub face: usize,
    /// a box that patches which must be divided alike have in common
    pub lodgroup: [f32; 6],
    /// its first control point
    pub firstvertex: usize,
}

/// `bound(min, num, max)` of mathlib.h, which gives `min` if the limits are the wrong way round and `num` is below it
fn bound(min: c_int, num: c_int, max: c_int) -> c_int {
    if num >= min { num.min(max) } else { min }
}

/// The divisions of a patch of `size` control points at both levels of detail.
pub fn divide(size: [usize; 2], points: &[[f32; 3]], visual: &Subdivisions, collision: &Subdivisions) -> [PatchLod; 2] {
    let [w, h] = size;
    let points = points.as_flattened();
    // how curved it is in each direction (the C computes it again for each level)
    let x = largest_area(points, w, 3, 0..h, (0..w - 1).step_by(2), 3);
    let y = largest_area(points, w, 3, (0..h - 1).step_by(2), 0..w, w * 3);
    let lod = |s: &Subdivisions| {
        // the user's limits, then sanity limits
        let limit = |tess| bound(0, bound(s.mintess, tess, s.maxtess), 1024);
        PatchLod { xtess: limit(tesselation_for(x, s.tolerance)), ytess: limit(tesselation_for(y, s.tolerance)) }
    };
    let mut lods = [PatchLod::default(); 2];
    lods[LOD_VISUAL] = lod(visual);
    lods[LOD_COLLISION] = lod(collision);
    lods
}

/// two different elements
fn pair(patches: &mut [Patch], a: usize, b: usize) -> (&mut Patch, &mut Patch) {
    debug_assert!(a < b);
    let (first, rest) = patches.split_at_mut(b);
    (&mut first[a], &mut rest[0])
}

/// Where the control points of a patch are, for a quick look at whether two patches can touch.
#[derive(Clone, Copy)]
struct Bounds {
    mins: [f32; 3],
    maxs: [f32; 3],
}

impl Bounds {
    /// None if a coordinate is NaN, which is equal to everything for Q3PatchAdjustTesselation
    fn of(points: &[[f32; 3]]) -> Option<Bounds> {
        let mut b = Bounds { mins: [f32::INFINITY; 3], maxs: [f32::NEG_INFINITY; 3] };
        let mut nan = false;
        for p in points {
            for k in 0..3 {
                b.mins[k] = b.mins[k].min(p[k]);
                b.maxs[k] = b.maxs[k].max(p[k]);
                nan |= p[k].is_nan();
            }
        }
        (!nan).then_some(b)
    }

    /// Is any point in one at least 0.05 away from any point in the other on some axis? Then none are equal for
    /// Q3PatchAdjustTesselation, which takes the same float difference: that only grows when the points are further
    /// apart, also after rounding.
    fn apart(&self, o: &Bounds) -> bool {
        (0..3).any(|k| o.mins[k] - self.maxs[k] >= 0.05 || self.mins[k] - o.maxs[k] >= 0.05)
    }
}

/// Raises the divisions of patches that touch each other to those of their neighbours, until nothing changes.
///
/// Only patches with the same lodgroup are compared. The C goes through all pairs of patches in the map to find them,
/// here they're sorted into groups first. No group affects another, and within one the pairs are taken in the C's
/// order, so the result is the same.
///
/// # Safety
/// The control points of all patches are in `vertices`, and the sizes in `info` are at least 1.
pub unsafe fn close_seams(patches: &mut [Patch], vertices: &[[f32; 3]]) {
    let key = |p: &Patch| p.lodgroup.map(|v| (v + 0.0).to_bits()); // + 0: the two zeros are equal
    let mut order: Vec<([u32; 6], u32)> = patches
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.lodgroup.iter().any(|v| v.is_nan())) // equal to nothing
        .map(|(i, p)| (key(p), i as u32))
        .collect();
    order.sort_unstable();
    let points = |p: &Patch| &vertices[p.firstvertex..][..(p.info.xsize * p.info.ysize) as usize];
    let mut near = Vec::new();
    for group in order.chunk_by(|a, b| a.0 == b.0) {
        if group.len() < 2 {
            continue;
        }
        let bounds: Vec<Option<Bounds>> = group.iter().map(|&(_, i)| Bounds::of(points(&patches[i as usize]))).collect();
        near.clear();
        let mut again = false;
        let adjust = |patches: &mut [Patch], a: u32, b: u32| {
            let (p, q) = pair(patches, a as usize, b as usize);
            let (v, w) = (points(p).as_ptr() as *const f32, points(q).as_ptr() as *const f32);
            xrs_q3patch_adjusttesselation(3, &mut p.info, v, &mut q.info, w) != 0
        };
        for (n, &(_, a)) in group.iter().enumerate() {
            for (m, &(_, b)) in group.iter().enumerate().skip(n + 1) {
                if let (Some(p), Some(q)) = (&bounds[n], &bounds[m]) {
                    if p.apart(q) {
                        continue;
                    }
                }
                near.push((a, b));
                again |= adjust(patches, a, b);
            }
        }
        while again {
            again = false;
            for &(a, b) in &near {
                again |= adjust(patches, a, b);
            }
        }
    }
}
