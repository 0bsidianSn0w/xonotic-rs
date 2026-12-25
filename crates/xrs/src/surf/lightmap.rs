// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rsurf.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Lightmaps of q1bsp and q2bsp maps, which change with their light styles and get stains from explosions.

use crate::matrix::Matrix4x4;
use crate::sys::{model_t, mnode_t, msurface_lightmapinfo_t, msurface_t};
use crate::v4::c_int as float_to_int;
use core::ffi::c_int;
use core::mem::MaybeUninit;

extern "C" {
    fn rand() -> c_int;
}
#[cfg(windows)]
const RAND_MAX: f64 = 32767.0;
#[cfg(not(windows))]
const RAND_MAX: f64 = 2147483647.0;

/// texels that are worked on at a time: their sums fit into the first level cache
const BLOCK: usize = 256;

/// sets all of `part`, which is initialised from then on
#[inline(always)]
fn fill<T: Copy>(part: &mut [MaybeUninit<T>], value: T) -> &mut [T] {
    part.fill(MaybeUninit::new(value));
    // SAFETY: every element was just written
    unsafe { &mut *(part as *mut [MaybeUninit<T>] as *mut [T]) }
}

/// The styles of a surface that are lit: how bright they are, and which of its lightmaps they have.
unsafe fn styles(info: &msurface_lightmapinfo_t, brightness: *const u16) -> impl Iterator<Item = (u16, usize)> + Clone + '_ {
    info.styles.iter().take_while(|&&s| s != 255).enumerate().map(move |(i, &s)| (*brightness.add(s as usize), i))
}

/// The first part of `R_BuildLightMap`: adds up the lightmaps of all styles, with stains, as BGRA. `size` texels.
///
/// # Safety
/// `out` has 4 bytes per texel. The samples of the surface, if it has any, have 3 per texel and style; `brightness` is
/// r_refdef.scene.lightstylevalue.
#[no_mangle]
pub unsafe extern "C" fn xrs_surf_lightmap(info: *const msurface_lightmapinfo_t, haslight: bool, brightness: *const u16, size: c_int, out: *mut u8) {
    let info = &*info;
    let size = size.max(0) as usize;
    let mut sums = [const { MaybeUninit::uninit() }; BLOCK * 3];
    let mut start = 0;
    while start < size {
        let n = (size - start).min(BLOCK);
        // only the part that is needed is cleared, as most surfaces are small
        let sums = &mut sums[..n * 3];
        // full bright if there is no light data
        let sums = fill(sums, if haslight { 0i32 } else { 128 * 256 });
        if haslight && !info.samples.is_null() {
            for (scale, i) in styles(info, brightness) {
                let samples = core::slice::from_raw_parts(info.samples.add((i * size + start) * 3), n * 3);
                for (sum, &s) in sums.iter_mut().zip(samples) {
                    *sum = sum.wrapping_add(s as i32 * scale as i32);
                }
            }
        }
        // the >> 16 shift adjusts down 8 bits to account for the stainmap scaling, and remaps the 0-65536 (2x overbright)
        // to 0-256, it will be doubled during rendering to achieve 2x overbright (0 = 0.0, 128 = 1.0, 256 = 2.0)
        if info.stainsamples.is_null() {
            sums.iter_mut().for_each(|s| *s >>= 8);
        } else {
            let stains = core::slice::from_raw_parts(info.stainsamples.add(start * 3), n * 3);
            for (sum, &s) in sums.iter_mut().zip(stains) {
                *sum = sum.wrapping_mul(s as i32) >> 16;
            }
        }
        let out = core::slice::from_raw_parts_mut(out.add(start * 4), n * 4);
        for (o, s) in out.chunks_exact_mut(4).zip(sums.chunks_exact(3)) {
            let c = |i: usize| s[i].min(255) as u8 as u32;
            o.copy_from_slice(&(0xFF000000 | c(0) << 16 | c(1) << 8 | c(2)).to_le_bytes());
        }
        start += n;
    }
}

/// The second part of `R_BuildLightMap`: the average light direction of all styles, as a normalmap.
///
/// # Safety
/// As [`xrs_surf_lightmap`].
#[no_mangle]
pub unsafe extern "C" fn xrs_surf_deluxemap(info: *const msurface_lightmapinfo_t, brightness: *const u16, size: c_int, out: *mut u8) {
    let info = &*info;
    let size = size.max(0) as usize;
    let mut sums = [const { MaybeUninit::uninit() }; BLOCK];
    let mut start = 0;
    while start < size {
        let n = (size - start).min(BLOCK);
        let sums = fill(&mut sums[..n], [0i32; 3]);
        if !info.samples.is_null() && !info.nmapsamples.is_null() {
            for (scale, i) in styles(info, brightness) {
                let at = (i * size + start) * 3;
                let light = core::slice::from_raw_parts(info.samples.add(at), n * 3);
                let normals = core::slice::from_raw_parts(info.nmapsamples.add(at), n * 3);
                for ((sum, light), normal) in sums.iter_mut().zip(light.chunks_exact(3)).zip(normals.chunks_exact(3)) {
                    // add the normalmap with weighting proportional to the style's lightmap intensity
                    let l = light.iter().fold(0, |l, &c| l + c as i32 * c as i32);
                    // at most 442 * 65535, so the saturating conversion is the C's
                    let l = ((l as f64).sqrt() * scale as f64) as i32;
                    for (s, &c) in sum.iter_mut().zip(normal) {
                        *s = s.wrapping_add((c as i32 - 128).wrapping_mul(l));
                    }
                }
            }
        }
        // we simply renormalize the weighted normals to get a valid deluxemap
        let out = core::slice::from_raw_parts_mut(out.add(start * 4), n * 4);
        for (o, s) in out.chunks_exact_mut(4).zip(sums) {
            let v = s.map(|c| c as f32);
            let mut ilength = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
            if ilength != 0.0 {
                ilength = (1.0 / (ilength as f64).sqrt()) as f32;
            }
            // between -1 and 1, so in range
            let c = |i: usize| ((v[i] * ilength * 128.0 + 128.0) as i32).clamp(0, 255) as u8;
            o.copy_from_slice(&[c(2), c(1), c(0), 255]);
        }
        start += n;
    }
}

/// A stain: a sphere that colors the lightmaps it touches
struct Stain {
    radius: f32,
    /// a color with alpha, and how much of a second one is added at random
    color: [f32; 8],
}

impl Stain {
    /// Colors one surface; `impact` is the point of its plane next to the center of the sphere, `dist2` the squared
    /// distance between them. Returns whether it changed.
    unsafe fn surface(&self, info: &msurface_lightmapinfo_t, impact: &[f32; 3], dist2: f32) -> bool {
        const WIDTH: usize = 256;
        let maxdist = self.radius * self.radius;
        let maxdist3 = maxdist - dist2;
        let invradius = 1.0 / self.radius;
        let smax = (info.extents[0] >> 4) + 1;
        let tmax = (info.extents[1] >> 4) + 1;
        let texinfo = &*info.texinfo;
        let impacts = |i: usize| {
            let v = &texinfo.vecs[i];
            float_to_int(impact[0] * v[0] + impact[1] * v[1] + impact[2] * v[2] + v[3] - info.texturemins[i] as f32)
        };
        let (impacts, impactt) = (impacts(0), impacts(1));
        // C's bound, the distance to the nearest texel
        let outside = |x: c_int, max: c_int| (if x < 0 { 0 } else { x.min(max) }).wrapping_sub(x);
        let (s, t) = (outside(impacts, smax * 16), outside(impactt, tmax * 16));
        let i = float_to_int(s.wrapping_mul(s).wrapping_add(t.wrapping_mul(t)) as f32 + dist2);
        if i as f32 > maxdist || smax > WIDTH as c_int || smax <= 0 {
            return false;
        }

        // reduce calculations
        let mut table = [0f32; WIDTH];
        let table = &mut table[..smax as usize];
        for (s, d) in table.iter_mut().enumerate() {
            let i = impacts.wrapping_sub(s as c_int * 16);
            *d = i.wrapping_mul(i) as f32 + dist2;
        }

        let c = &self.color;
        let mut stained = false;
        for t in 0..tmax.max(0) as usize {
            let i = impactt.wrapping_sub(t as c_int * 16);
            let td = i.wrapping_mul(i) as f32;
            // make sure some part of it is visible on this line
            if td >= maxdist3 {
                continue;
            }
            let maxdist2 = maxdist - td;
            let row = info.stainsamples.add(t * smax as usize * 3);
            for (s, &sd) in table.iter().enumerate() {
                if sd >= maxdist2 {
                    continue;
                }
                let ratio = ((rand() as f64 + 0.5) / (RAND_MAX + 1.0)) as f32;
                let a = ((c[3] + ratio * c[7]) as f64 * (1.0 - ((sd + td) as f64).sqrt() * invradius as f64)) as f32;
                if a >= 1.0 / 64.0 {
                    let a = a.min(1.0);
                    for j in 0..3 {
                        let texel = row.add(s * 3 + j);
                        let old = *texel as f32;
                        *texel = float_to_int(old + a * ((c[j] + ratio * c[j + 4]) - old)) as u8;
                    }
                    stained = true;
                }
            }
        }
        stained
    }

    /// `R_StainNode`
    unsafe fn node(&self, model: &model_t, mut node: *const mnode_t, origin: &[f32; 3]) {
        while !(*node).plane.is_null() {
            let plane = &*(*node).plane;
            let nd = plane.__bindgen_anon_1.__bindgen_anon_1;
            let axial = plane.type_ < 3;
            let along = if axial { origin[plane.type_ as usize] } else { origin[0] * nd.normal[0] + origin[1] * nd.normal[1] + origin[2] * nd.normal[2] };
            let dist = along - nd.dist;
            let [front, back] = (*node).children;
            if dist > self.radius {
                node = front;
                continue;
            }
            if dist < -self.radius {
                node = back;
                continue;
            }
            let mut impact = *origin;
            if axial {
                impact[plane.type_ as usize] -= dist;
            } else {
                for i in 0..3 {
                    impact[i] = origin[i] - nd.normal[i] * dist;
                }
            }
            for i in (*node).firstsurface as usize..(*node).firstsurface as usize + (*node).numsurfaces as usize {
                let surface: &msurface_t = &*model.data_surfaces.add(i);
                let info = &*surface.lightmapinfo;
                if !info.stainsamples.is_null() && self.surface(info, &impact, dist * dist) {
                    // force lightmap upload
                    *model.brushq1.lightmapupdateflags.add(i) = 1;
                }
            }
            node = if (*front).plane.is_null() {
                back
            } else {
                if !(*back).plane.is_null() {
                    self.node(model, front, origin);
                    node = back;
                    continue;
                }
                front
            };
        }
    }
}

/// `R_Stain` for one model, `matrix` (may be null) takes the center of the stain into its space.
///
/// # Safety
/// A q1bsp or q2bsp model, 8 floats of `color`.
#[no_mangle]
pub unsafe extern "C" fn xrs_surf_stain(model: *const model_t, matrix: *const Matrix4x4, origin: *const [f32; 3], radius: f32, color: *const [f32; 8]) {
    let model = &*model;
    let origin = if matrix.is_null() { *origin } else { (*matrix).transform(&*origin) };
    let node = model.brush.data_nodes.offset(model.brushq1.hulls[0].firstclipnode as isize);
    Stain { radius, color: *color }.node(model, node, &origin);
}
