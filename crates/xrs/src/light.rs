// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_brush.c (the LightPoint functions) and engine/r_shadow.c
// (R_CompleteLightPoint) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Light at a point: the Q3 light grid (Mod_Q3BSP_LightPoint), the Q1/Q2/HL lightmap under the point
//! (Mod_BSP_LightPoint) and R_CompleteLightPoint, which adds the world and dynamic lights and reduces it all to an
//! ambient color, a diffuse color and a direction. Exact: the same float math in the same order.
//!
//! Colors are summed as four-float vectors (the fourth lane is unused or holds another channel), which compiles to
//! SSE2 on x86-64 and changes no result: every lane does what the C does for that component.
//!
//! Where the C reads out of bounds on a broken map (grid size that doesn't match the grid, node surface ranges past
//! the surfaces, lightmaps one luxel wide), those samples are left out here.

use crate::sys::{dlight_t, matrix4x4_t, memexpandablearray_t, mnode_t, model_t, msurface_lightmapinfo_s, q3dlightgrid_t, rtlight_t};

type V4 = [f32; 4];

const PLANE_X: i32 = 0;
const PLANE_Y: i32 = 1;
const PLANE_Z: i32 = 2;
const MATERIALFLAG_WALL: i32 = 0x40;
const MAXLIGHTMAPS: usize = 4;
const MAX_LIGHTSTYLES: usize = 256;

/// `acc += v * s` per lane
#[inline(always)]
fn add_scaled(acc: &mut V4, v: V4, s: f32) {
    for i in 0..4 {
        acc[i] += v[i] * s;
    }
}

#[inline(always)]
fn dot3(v: &V4) -> f32 {
    v[0] * v[0] + v[1] * v[1] + v[2] * v[2]
}

/// `VectorNormalize`: the length is rounded to float, the reciprocal is computed in double
#[inline(always)]
fn normalize(v: &mut V4) {
    let mut il = dot3(v);
    if il != 0.0 {
        il = (1.0 / (il as f64).sqrt()) as f32;
    }
    for x in v {
        *x *= il;
    }
}

/// `VectorLength` stored in a float (the square root of a float, so the double square root rounds the same)
#[inline(always)]
fn length(v: &V4) -> f32 {
    dot3(v).sqrt()
}

// ---------------------------------------------------------------------------------------------- Q3 light grid

/// `bound(0, v, size - 1)`; NaN gives 0
#[inline(always)]
fn clamp_index(v: f32, size: i32) -> f32 {
    let max = size.wrapping_sub(1) as f32;
    if v >= 0.0 {
        if v < max {
            v
        } else {
            max
        }
    } else {
        0.0
    }
}

/// Blends the up to eight grid cells around `p`: adds to the colors, returns the direction.
#[inline]
fn grid_sample(m: &matrix4x4_t, size: [i32; 3], grid: &[q3dlightgrid_t], sin: &[f32; 320], p: [f32; 3], ambient: &mut [f32; 3], diffuse: &mut [f32; 3]) -> [f32; 3] {
    let m = &m.m;
    let mut index = [0i32; 3];
    // weights of the lower and the upper cell on each axis
    let mut w = [[0.0f32; 2]; 3];
    for a in 0..3 {
        let t = clamp_index(p[0] * m[a][0] + p[1] * m[a][1] + p[2] * m[a][2] + m[a][3], size[a]);
        // t >= 0 for a valid size, where truncation is floor; a size below 1 has no cell that passes the checks
        index[a] = t as i32;
        let f = t - index[a] as f32;
        w[a] = [1.0 - f, f];
    }
    // lanes: ambient r g b, diffuse r | diffuse g b
    let mut acc0 = [ambient[0], ambient[1], ambient[2], diffuse[0]];
    let mut acc1 = [diffuse[1], diffuse[2], 0.0, 0.0];
    let mut dir = [0.0f32; 4];
    let (sx, sy) = (size[0] as i64, size[1] as i64);
    for k in 0..2 {
        let blend1 = w[2][k];
        let z = index[2] as i64 + k as i64;
        if blend1 < 0.001 || z >= size[2] as i64 {
            continue;
        }
        for j in 0..2 {
            let blend2 = blend1 * w[1][j];
            let y = index[1] as i64 + j as i64;
            if blend2 < 0.001 || y >= sy {
                continue;
            }
            let row = z.wrapping_mul(sy).wrapping_add(y).wrapping_mul(sx);
            for i in 0..2 {
                let blend = blend2 * w[0][i];
                let x = index[0] as i64 + i as i64;
                if blend < 0.001 || x >= sx {
                    continue;
                }
                let Some(s) = usize::try_from(row.wrapping_add(x)).ok().and_then(|c| grid.get(c)) else { continue };
                let c = blend * (1.0 / 128.0);
                let (a, d) = (s.ambientrgb, s.diffusergb);
                add_scaled(&mut acc0, [a[0] as f32, a[1] as f32, a[2] as f32, d[0] as f32], c);
                add_scaled(&mut acc1, [d[1] as f32, d[2] as f32, 0.0, 0.0], c);
                // the angles are 0-255 for a full turn, 64 more in the table is the cosine
                let (yaw, pitch) = (s.diffuseyaw as usize, s.diffusepitch as usize);
                add_scaled(&mut dir, [sin[64 + yaw] * sin[pitch], sin[yaw] * sin[pitch], sin[64 + pitch], 0.0], blend);
            }
        }
    }
    *ambient = [acc0[0], acc0[1], acc0[2]];
    *diffuse = [acc0[3], acc1[0], acc1[1]];
    normalize(&mut dir);
    [dir[0], dir[1], dir[2]]
}

/// Mod_Q3BSP_LightPoint. `sin` is mod_md3_sin.
///
/// # Safety
/// `model` valid with `num_lightgrid` cells at `data_lightgrid`; `p` and the outputs 3 floats, the outputs distinct;
/// `sin` 320 floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3bsp_lightpoint(model: *const model_t, p: *const f32, ambientcolor: *mut f32, diffusecolor: *mut f32, diffusenormal: *mut f32, sin: *const f32) {
    let b = &(*model).brushq3;
    let ambient = &mut *(ambientcolor as *mut [f32; 3]);
    if b.num_lightgrid == 0 {
        *ambient = [1.0; 3];
        return;
    }
    let grid: &[q3dlightgrid_t] = if b.num_lightgrid > 0 && !b.data_lightgrid.is_null() { std::slice::from_raw_parts(b.data_lightgrid, b.num_lightgrid as usize) } else { &[] };
    let diffuse = &mut *(diffusecolor as *mut [f32; 3]);
    let p = *(p as *const [f32; 3]);
    *(diffusenormal as *mut [f32; 3]) = grid_sample(&b.num_lightgrid_indexfromworld, b.num_lightgrid_isize, grid, &*(sin as *const [f32; 320]), p, ambient, diffuse);
}

// ------------------------------------------------------------------------------------ lightmap under the point

/// Bilinear sample of one surface's lightmap styles at (x, y, z), added to `ambient`; false if the point is outside
/// the lightmap.
///
/// # Safety
/// `info` valid, its `samples` non-null and large enough for its extents and styles.
#[inline]
unsafe fn lightmap_sample(info: &msurface_lightmapinfo_s, stylevalue: &[f32; MAX_LIGHTSTYLES], x: f32, y: f32, z: f32, ambient: &mut V4) -> bool {
    let v = &(*info.texinfo).vecs;
    let ds = ((x * v[0][0] + y * v[0][1] + z * v[0][2] + v[0][3]) - info.texturemins[0] as f32) * 0.0625;
    let dt = ((x * v[1][0] + y * v[1][1] + z * v[1][2] + v[1][3]) - info.texturemins[1] as f32) * 0.0625;
    // truncation is floor from 0 up; below 0 is outside (also NaN), and too large for an int is too in both languages
    if !(ds >= 0.0 && dt >= 0.0) {
        return false;
    }
    let (mut dsi, mut dti) = (ds as i32, dt as i32);
    let lmwidth = (info.extents[0] >> 4) + 1;
    let lmheight = (info.extents[1] >> 4) + 1;
    if dsi >= lmwidth || dti >= lmheight {
        return false;
    }
    // the last row and column extrapolate from the ones before
    dsi = dsi.min(lmwidth - 2);
    dti = dti.min(lmheight - 2);
    let dsfrac = ds - dsi as f32;
    let dtfrac = dt - dti as f32;
    let w = [
        (1.0 - dsfrac) * (1.0 - dtfrac) * (1.0f32 / 128.0),
        dsfrac * (1.0 - dtfrac) * (1.0f32 / 128.0),
        (1.0 - dsfrac) * dtfrac * (1.0f32 / 128.0),
        dsfrac * dtfrac * (1.0f32 / 128.0),
    ];
    let line3 = lmwidth as isize * 3;
    let size3 = line3 * lmheight as isize;
    let mut o = dti as isize * line3 + dsi as isize * 3;
    for &style in info.styles.iter().take(MAXLIGHTMAPS).take_while(|&&s| s != 255) {
        let scale = stylevalue[style as usize];
        for (w, o) in w.iter().zip([o, o + 3, o + line3, o + line3 + 3]) {
            // a lightmap one luxel wide or high has no column or row before the last: the C reads what is in front of
            // the lightmap there
            if o >= 0 {
                let l = info.samples.offset(o);
                add_scaled(ambient, [*l as f32, *l.add(1) as f32, *l.add(2) as f32, 0.0], w * scale);
            }
        }
        o += size3;
    }
    true
}

/// Mod_BSP_LightPoint_RecursiveBSPNode: walks the line straight down from `startz` to `endz` at (x, y), front to
/// back, to the first surface with a lightmap there.
///
/// # Safety
/// `node` in the valid tree of `model`, with the model's surfaces, textures and lightmaps valid.
unsafe fn lightmap_below(model: &model_t, stylevalue: &[f32; MAX_LIGHTSTYLES], ambient: &mut V4, mut node: *const mnode_t, x: f32, y: f32, mut startz: f32, endz: f32) -> bool {
    loop {
        let n = &*node;
        if n.plane.is_null() {
            return false;
        }
        let plane = &*n.plane;
        let nd = &plane.__bindgen_anon_1.__bindgen_anon_1;
        let dist = nd.dist;
        let (side, mid);
        match plane.type_ {
            PLANE_X => {
                node = n.children[(x < dist) as usize];
                continue;
            }
            PLANE_Y => {
                node = n.children[(y < dist) as usize];
                continue;
            }
            PLANE_Z => {
                side = startz < dist;
                if (endz < dist) == side {
                    node = n.children[side as usize];
                    continue;
                }
                mid = dist;
            }
            _ => {
                let level = x * nd.normal[0] + y * nd.normal[1];
                let front = level + startz * nd.normal[2];
                let back = level + endz * nd.normal[2];
                side = front < dist;
                if (back < dist) == side {
                    node = n.children[side as usize];
                    continue;
                }
                mid = startz + (endz - startz) * (front - dist) / (front - back);
            }
        }

        // the near side first
        let near = n.children[side as usize];
        if !(*near).plane.is_null() && lightmap_below(model, stylevalue, ambient, near, x, y, startz, mid) {
            return true;
        }

        // then the surfaces on this node
        let surfaces = model.num_surfaces.max(0) as u32;
        let first = n.firstsurface.min(surfaces);
        let count = n.numsurfaces.min(surfaces - first);
        for i in first..first + count {
            let s = &*model.data_surfaces.add(i as usize);
            if s.texture.is_null() || (*s.texture).basematerialflags & MATERIALFLAG_WALL == 0 || s.lightmapinfo.is_null() || (*s.lightmapinfo).samples.is_null() {
                continue; // no lightmap
            }
            if lightmap_sample(&*s.lightmapinfo, stylevalue, x, y, mid, ambient) {
                return true;
            }
        }

        // and on to the far side
        node = n.children[!side as usize];
        startz = mid;
    }
}

/// Mod_BSP_LightPoint. `rtlightstylevalue` is r_refdef.scene.rtlightstylevalue.
///
/// # Safety
/// `model` a valid Q1, Q2 or HL BSP model; `p` and the outputs 3 floats, the outputs distinct; `rtlightstylevalue`
/// MAX_LIGHTSTYLES floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_lightpoint(model: *const model_t, p: *const f32, ambientcolor: *mut f32, diffusecolor: *mut f32, diffusenormal: *mut f32, rtlightstylevalue: *const f32) {
    let model = &*model;
    let p = *(p as *const [f32; 3]);
    let ambient = &mut *(ambientcolor as *mut [f32; 3]);
    // no light grid that knows the direction: pretend the light comes from above
    *(diffusenormal as *mut [f32; 3]) = [0.0, 0.0, 1.0];
    if model.brushq1.lightdata.is_null() {
        *ambient = [1.0; 3];
        *(diffusecolor as *mut [f32; 3]) = [0.0; 3];
        return;
    }
    let mut a = [ambient[0], ambient[1], ambient[2], 0.0];
    let root = model.brush.data_nodes.offset(model.brushq1.hulls[0].firstclipnode as isize);
    // 0.125 is a double in the C, 65536 an int
    lightmap_below(model, &*(rtlightstylevalue as *const [f32; MAX_LIGHTSTYLES]), &mut a, root, p[0], p[1], (p[2] as f64 + 0.125) as f32, p[2] - 65536.0);
    *ambient = [a[0], a[1], a[2]];
}

// ------------------------------------------------------------------------------------------ all lights at a point

/// `brush.LightPoint` of a model
type LightPointFn = unsafe extern "C" fn(model: *mut model_t, p: *const f32, ambientcolor: *mut f32, diffusecolor: *mut f32, diffusenormal: *mut f32);

/// What R_CompleteLightPoint reads from the renderer (xrs_lightsources_t in engine/r_shadow.c)
#[repr(C)]
pub struct LightSources {
    /// the world model and its LightPoint if the map is lit; `lightpoint` null: fullbright
    pub worldmodel: *mut model_t,
    pub lightpoint: Option<LightPointFn>,
    /// r_shadow_worldlightsarray (of dlight_t); only read with LP_RTWORLD
    pub worldlights: *const memexpandablearray_t,
    /// r_refdef.scene.lights; only read with LP_DYNLIGHT
    pub lights: *const *mut rtlight_t,
    /// whether something solid is between the point and the light (CL_TraceLine)
    pub blocked: unsafe extern "C" fn(p: *const f32, lightorigin: *const f32) -> bool,
    pub numlights: i32,
    /// LIGHTFLAG_* a world light needs in this mode
    pub worldlightflag: i32,
    /// r_shadow_lightattenuationlinearscale, r_shadow_lightattenuationdividebias, r_shadow_lightintensityscale
    pub linearscale: f32,
    pub dividebias: f32,
    pub intensityscale: f32,
    pub lightmapintensity: f32,
    pub ambientintensity: f32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<LightSources>() == 72 && core::mem::offset_of!(LightSources, numlights) == 40);

pub const LP_LIGHTMAP: i32 = 1;
pub const LP_RTWORLD: i32 = 2;
pub const LP_DYNLIGHT: i32 = 4;

/// Directional lights combined as first order spherical harmonics: the ambient color, the color times each
/// direction component, and the direction weighted by intensity.
struct Sum {
    a: V4,
    x: V4,
    y: V4,
    z: V4,
    d: V4,
}

impl Sum {
    /// Adds a world (`cap`: intensity at most 1 before the scale) or dynamic light, if it reaches `p`.
    ///
    /// # Safety
    /// `p` 3 floats, `s.blocked` callable.
    #[inline(always)]
    unsafe fn add_light(&mut self, s: &LightSources, light: &rtlight_t, p: *const f32, cap: bool) {
        let radius2 = light.radius * light.radius;
        let o = &light.shadoworigin;
        let mut dir = [o[0] - *p, o[1] - *p.add(1), o[2] - *p.add(2), 0.0];
        let dist2 = dot3(&dir);
        if dist2 >= radius2 {
            return;
        }
        let dist = ((dist2 as f64).sqrt() / light.radius as f64) as f32;
        let mut intensity = (1.0 - dist) * s.linearscale / (s.dividebias + dist * dist);
        if cap && 1.0 < intensity {
            intensity = 1.0;
        }
        intensity *= s.intensityscale;
        if intensity <= 0.0 || (light.shadow != 0 && (s.blocked)(p, o.as_ptr())) {
            return;
        }
        let c = &light.currentcolor;
        let color = [c[0] * intensity, c[1] * intensity, c[2] * intensity, 0.0];
        let intensity = length(&color);
        normalize(&mut dir);
        add_scaled(&mut self.a, color, 0.5);
        add_scaled(&mut self.x, color, dir[0]);
        add_scaled(&mut self.y, color, dir[1]);
        add_scaled(&mut self.z, color, dir[2]);
        add_scaled(&mut self.d, dir, intensity);
    }
}

/// R_CompleteLightPoint: the light at `p` from the sources chosen by `flags` (LP_*).
///
/// # Safety
/// `src` valid with the pointers `flags` needs, `p` and the outputs 3 floats, the outputs distinct.
#[no_mangle]
pub unsafe extern "C" fn xrs_completelightpoint(src: *const LightSources, ambient: *mut f32, diffuse: *mut f32, lightdir: *mut f32, p: *const f32, flags: i32) {
    let src = &*src;
    let mut s = Sum { a: [0.0; 4], x: [0.0; 4], y: [0.0; 4], z: [0.0; 4], d: [0.0; 4] };

    if flags & LP_LIGHTMAP != 0 {
        let scale = src.lightmapintensity;
        if let Some(lightpoint) = src.lightpoint {
            let (mut amb, mut color, mut dir) = ([0.0f32; 4], [0.0f32; 4], [0.0f32; 4]);
            lightpoint(src.worldmodel, p, amb.as_mut_ptr(), color.as_mut_ptr(), dir.as_mut_ptr());
            let intensity = length(&color);
            for q in 0..4 {
                s.a[q] += (0.5 * color[q] + amb[q]) * scale;
                s.x[q] += (dir[0] * color[q]) * scale;
                s.y[q] += (dir[1] * color[q]) * scale;
                s.z[q] += (dir[2] * color[q]) * scale;
                s.d[q] += (intensity * dir[q]) * scale;
            }
        } else {
            // unlit map: fullbright
            for a in &mut s.a {
                *a += scale;
            }
        }
    }

    if flags & LP_RTWORLD != 0 {
        let l = &*src.worldlights;
        for i in 0..l.numarrays {
            let a = &*l.arrays.add(i);
            // as Mem_ExpandableArray_IndexRange, stop after the last record in use
            let mut left = a.numflaggedrecords;
            for j in 0..l.numrecordsperarray {
                if left == 0 {
                    break;
                }
                if *a.allocflags.add(j) == 0 {
                    continue;
                }
                left -= 1;
                let light = &raw const (*(a.data.add(j * l.recordsize) as *const dlight_t)).rtlight;
                if (*light).flags & src.worldlightflag != 0 {
                    s.add_light(src, &*light, p, true);
                }
            }
        }
    }

    if flags & LP_DYNLIGHT != 0 {
        for i in 0..src.numlights.max(0) as usize {
            s.add_light(src, &**src.lights.add(i), p, false);
        }
    }

    // the weighted average direction, the diffuse color along it, and some of that taken off the ambient
    normalize(&mut s.d);
    let d = s.d;
    let (mut dif, mut amb) = ([0.0f32; 4], [0.0f32; 4]);
    for q in 0..4 {
        dif[q] = d[0] * s.x[q] + d[1] * s.y[q] + d[2] * s.z[q];
        amb[q] = s.a[q] + -0.333 * dif[q] + src.ambientintensity;
    }
    *(lightdir as *mut [f32; 3]) = [d[0], d[1], d[2]];
    *(diffuse as *mut [f32; 3]) = [dif[0], dif[1], dif[2]];
    *(ambient as *mut [f32; 3]) = [amb[0], amb[1], amb[2]];
}
