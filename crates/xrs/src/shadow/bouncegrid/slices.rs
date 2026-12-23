// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c (R_Shadow_BounceGrid_Slice) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Adds the light of all paths to the grid, one z slice at a time.
//!
//! The C looks at every photon (444 bytes apart) for every slice. Here one pass sorts the paths by the slices they
//! touch first, and each slice only visits its own, in the same order (float sums depend on it). Four pixels of a
//! row are measured at once.

use super::super::simd::{c_floor, prefetch, V4};
use super::*;

/// Which paths touch each slice.
pub struct PathSort {
    /// `starts[z]..starts[z + 1]` of `paths` is slice z; empty if there would be too many
    starts: Vec<usize>,
    /// photon number * MAX_PATHS + path number, ascending within a slice
    paths: Vec<u32>,
}

/// give up sorting beyond this many entries (4 bytes each)
const MAX_ENTRIES: usize = 1 << 26;

/// the paths of all photons, by number
unsafe fn all_paths(s: &State) -> impl Iterator<Item = (u32, *const Path)> + '_ {
    (0..s.numphotons.max(0) as usize).flat_map(move |i| {
        let p = s.photons.add(i);
        let n = ((*p).numpaths.max(0) as usize).min(MAX_PATHS);
        (0..n).map(move |j| ((i * MAX_PATHS + j) as u32, (&raw const (*p).paths as *const Path).add(j)))
    })
}

/// the slices a path touches, not clamped
#[inline(always)]
fn slice_range(s: &State, p: &Path) -> (i32, i32) {
    let (a, b) = (p.start[2] - s.mins[2], p.end[2] - s.mins[2]);
    let radius = s.settings.lightpathsize;
    (c_floor((min(a, b) - radius) * s.ispacing[2]), c_floor((max(a, b) + radius) * s.ispacing[2] + 1.0))
}

/// Sorts all paths by the slices they touch, for `xrs_bouncegrid_slice`. Free it with `xrs_bouncegrid_freepaths`.
///
/// # Safety
/// `state` valid, all photons traced and not changing any more.
#[no_mangle]
pub unsafe extern "C" fn xrs_bouncegrid_sortpaths(state: *const State) -> *mut PathSort {
    Box::into_raw(Box::new(sort_paths(&*state, MAX_ENTRIES)))
}

/// `xrs_bouncegrid_sortpaths` with another limit, for the tests
///
/// # Safety
/// as `xrs_bouncegrid_sortpaths`
pub unsafe fn sort_paths(s: &State, limit: usize) -> PathSort {
    let slices = s.resolution[2].max(0) as usize;
    // the first and last slice get no light
    let range = |p: *const Path| {
        let (lo, hi) = slice_range(s, &*p);
        (lo.max(1) as usize, hi.min(s.resolution[2] - 1).max(0) as usize)
    };
    // count (two places ahead), sum up, then fill, which moves the starts to where they belong
    let mut starts = vec![0usize; slices + 2];
    let mut total = 0usize;
    for (_, p) in all_paths(s) {
        let (lo, hi) = range(p);
        for z in lo..hi {
            starts[z + 2] += 1;
        }
        total += hi.saturating_sub(lo);
    }
    if total > limit || s.numphotons as usize > u32::MAX as usize / MAX_PATHS {
        return PathSort { starts: vec![], paths: vec![] };
    }
    for z in 2..starts.len() {
        starts[z] += starts[z - 1];
    }
    let mut paths = vec![0u32; total];
    for (i, p) in all_paths(s) {
        let (lo, hi) = range(p);
        for z in lo..hi {
            paths[starts[z + 1]] = i;
            starts[z + 1] += 1;
        }
    }
    PathSort { starts, paths }
}

/// # Safety
/// `sort` from `xrs_bouncegrid_sortpaths` or null, and no slice is using it any more.
#[no_mangle]
pub unsafe extern "C" fn xrs_bouncegrid_freepaths(sort: *mut PathSort) {
    if !sort.is_null() {
        drop(Box::from_raw(sort));
    }
}

/// R_Shadow_BounceGrid_Slice: adds the light of all paths to slice `z` of `state.highpixels`.
///
/// # Safety
/// `state` valid, `sort` null or made from the same photons, slice `z` of `highpixels` not in use elsewhere (other
/// slices may be).
#[no_mangle]
pub unsafe extern "C" fn xrs_bouncegrid_slice(state: *const State, sort: *const PathSort, z: i32) {
    let s = &*state;
    if z < 0 || z >= s.resolution[2] {
        return;
    }
    let slice = Slice::new(s, z);
    if let Some(sort) = sort.as_ref().filter(|sort| !sort.starts.is_empty()) {
        let list = &sort.paths[sort.starts[z as usize]..sort.starts[z as usize + 1]];
        let path = |i: u32| (&raw const (*s.photons.add(i as usize / MAX_PATHS)).paths as *const Path).add(i as usize % MAX_PATHS);
        for (i, &p) in list.iter().enumerate() {
            if let Some(&ahead) = list.get(i + 8) {
                let ahead = path(ahead);
                prefetch(ahead);
                prefetch(&raw const (*ahead).color[2]);
            }
            slice.add_path(&*path(p));
        }
    } else {
        for (_, p) in all_paths(s) {
            slice.add_path(&*p);
        }
    }
}

struct Slice<'a> {
    s: &'a State,
    z: i32,
    /// where in a pixel the samples are
    offsets: [f32; 4],
    samples: usize,
    /// the share of one sample
    share: f32,
    bands: usize,
    /// floats from a pixel to the same one in the next band
    stride: usize,
}

impl Slice<'_> {
    fn new(s: &State, z: i32) -> Slice<'_> {
        let samples = s.settings.subsamples;
        let isamples = 1.0 / samples as f32;
        Slice {
            s,
            z,
            offsets: core::array::from_fn(|i| (i as f32 + 0.5) * isamples),
            samples: samples.clamp(0, 4) as usize,
            share: isamples * isamples * isamples,
            bands: s.pixelbands.clamp(0, 8) as usize,
            stride: s.pixelsperband as usize * 4,
        }
    }

    /// # Safety
    /// the slice's pixels are writable and not in use elsewhere
    #[inline]
    unsafe fn add_path(&self, path: &Path) {
        let s = self.s;
        let (zlo, zhi) = slice_range(s, path);
        if self.z < zlo || self.z >= zhi {
            return;
        }
        let (start, end) = (sub(&path.start, &s.mins), sub(&path.end, &s.mins));
        let radius = s.settings.lightpathsize;
        let lo = |i: usize| (min(start[i], end[i]) - radius) * s.ispacing[i];
        let hi = |i: usize| (max(start[i], end[i]) + radius) * s.ispacing[i];
        // the outermost pixels get no light
        let (x0, x1) = (c_floor(lo(0)).max(1), c_floor(hi(0)).min(s.resolution[0] - 1));
        let (y0, y1) = (c_floor(lo(1) + 1.0).max(1), c_floor(hi(1) + 1.0).min(s.resolution[1] - 1));
        if x0 >= x1 || y0 >= y1 {
            return;
        }

        let delta = sub(&end, &start);
        let length2 = dot(&delta, &delta);
        let ilength = if length2 > 0.0 { (1.0 / (length2 as f64).sqrt()) as f32 } else { 0.0 };
        let dir = scale(&delta, ilength);
        let colors = band_colors(&scale(&path.color, self.share), &dir, self.bands);

        let splat = |v: &Vec3| v.map(V4::splat);
        let (vstart, vend, vdelta, vdir) = (splat(&start), splat(&end), splat(&delta), splat(&dir));
        let (zero, one, iradius, ilength) = (V4::splat(0.0), V4::splat(1.0), V4::splat(1.0 / radius), V4::splat(ilength));
        let row = s.highpixels.add(4 * (self.z as usize * s.resolution[1] as usize * s.resolution[0] as usize));
        let samples = &self.offsets[..self.samples];
        for y in y0..y1 {
            let row = row.add(4 * (y as usize * s.resolution[0] as usize));
            for x in (x0..x1).step_by(4) {
                let pixels = row.add(4 * x as usize);
                let inside = if x1 - x >= 4 { 0xf } else { (1 << (x1 - x)) - 1 };
                let vx = V4::new([x as f32, (x + 1) as f32, (x + 2) as f32, (x + 3) as f32]);
                for oz in samples {
                    let pz = V4::splat((self.z as f32 + oz) * s.spacing[2]);
                    for oy in samples {
                        let py = V4::splat((y as f32 + oy) * s.spacing[1]);
                        for ox in samples {
                            let p = [(vx + V4::splat(*ox)) * V4::splat(s.spacing[0]), py, pz];
                            // the nearest point of the path, and how far it is, in radii
                            let along = (p[0] * vdir[0] + p[1] * vdir[1] + p[2] * vdir[2]) * ilength;
                            let (before, after) = (along.le(zero), one.le(along));
                            let d = |i: usize| {
                                let nearest = before.select(vstart[i], after.select(vend[i], vstart[i] + along * vdelta[i]));
                                (p[i] - nearest) * iradius
                            };
                            let d = [d(0), d(1), d(2)];
                            let distance2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                            let hits = distance2.lt(one).bits() & inside;
                            if hits == 0 {
                                continue;
                            }
                            let w = distance2.one_minus_sqrt();
                            let w = (w * w).array();
                            for (band, &color) in colors[..self.bands].iter().enumerate() {
                                let pixels = pixels.add(band * self.stride);
                                let mut left = hits;
                                while left != 0 {
                                    let i = left.trailing_zeros() as usize;
                                    left &= left - 1;
                                    let p = pixels.add(4 * i);
                                    // alpha is 0 in all bands but the second
                                    (V4::load(p) + color * V4::splat(w[i])).store(p);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What a path adds per band: its color; its direction weighted by, and with, its intensity; the red, green and blue
/// going toward +x +y +z; and those going toward -x -y -z.
#[inline(always)]
fn band_colors(c: &Vec3, dir: &Vec3, bands: usize) -> [V4; 8] {
    let zero = V4::splat(0.0);
    let mut out = [zero; 8];
    out[0] = V4::new([c[0], c[1], c[2], 0.0]);
    if bands > 1 {
        let intensity = length(c) as f32;
        out[1] = V4::new([dir[0], dir[1], dir[2], 1.0]) * V4::splat(intensity);
        let ahead = zero.max(V4::new([dir[0], dir[1], dir[2], 0.0]));
        let back = zero.max(V4::new([-dir[0], -dir[1], -dir[2], 0.0]));
        for i in 0..3 {
            out[2 + i] = V4::splat(c[i]) * ahead;
            out[5 + i] = V4::splat(c[i]) * back;
        }
    }
    out
}
