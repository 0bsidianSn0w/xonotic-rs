// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Lightmaps: a place for each triangle, and the pixels.

use super::env::{Env, Rows};
use super::mesh::{triangle_normal, Triangle};
use super::sample::Sampler;
use crate::sys::{model_t, msurface_t, rtexture_t};
use crate::v4::{c_int as int, normalize, V4};
use core::ffi::{c_char, c_int, c_void, CStr};
use core::mem::{size_of, zeroed};
use core::ptr::null_mut;

/// `Mod_GenerateLightmaps_DestroyLightmaps`
pub unsafe fn destroy_lightmaps(env: &Env, model: &mut model_t) {
    for i in 0..model.num_surfaces.max(0) as usize {
        let surface = &mut *model.data_surfaces.add(i);
        surface.lightmaptexture = null_mut();
        surface.deluxemaptexture = null_mut();
    }
    let count = model.brushq3.num_mergedlightmaps.max(0) as usize;
    for maps in [&mut model.brushq3.data_lightmaps, &mut model.brushq3.data_deluxemaps] {
        if maps.is_null() {
            continue;
        }
        for i in 0..count {
            let texture = *maps.add(i);
            if !texture.is_null() {
                (env.freetexture)(texture);
            }
        }
        (env.free)(*maps as *mut c_void);
        *maps = null_mut();
    }
}

/// The lightmaps while triangles are placed
struct Layout<'a> {
    env: &'a Env,
    border: c_int,
    size: c_int,
    /// of the lightmap that is being filled
    number: c_int,
    rows: Rows,
}

impl Layout<'_> {
    /// tries to place all triangles of a surface in the lightmap
    unsafe fn place(&mut self, triangles: &mut [Triangle], scale: f32) -> bool {
        for t in triangles {
            t.lightmapindex = self.number;
            t.scale = scale;
            // calculate lightmap bounds in 3D pixel coordinates, limit size, pick two planar axes for projection
            // lightmap projections are snapped to pixel grid explicitly, such that two neighboring triangles sharing an
            // edge and projection axis will have identical sample spacing along their shared edge
            for (k, j) in (0..3).filter(|&j| j != t.axis).enumerate() {
                let min = ((t.mins[j] * scale).floor() as f64 - self.border as f64) as f32;
                let max = ((t.maxs[j] * scale).floor() as f64 + self.border as f64) as f32;
                t.size[k] = int(max - min);
                t.base[k] = min / scale;
            }
            let [x, y] = &mut t.offset;
            if !(self.env.rows_block)(&mut self.rows, t.size[0], t.size[1], x, y) {
                return false;
            }
        }
        true
    }

    unsafe fn start(&mut self, model: &model_t, size: c_int) {
        self.size = size;
        self.number = 0;
        (self.env.rows_init)(&mut self.rows, model.mempool, size, size);
    }
}

unsafe fn triangles_of<'a>(triangles: *mut Triangle, surface: &msurface_t) -> &'a mut [Triangle] {
    if surface.num_triangles <= 0 {
        return &mut [];
    }
    core::slice::from_raw_parts_mut(triangles.offset(surface.num_firsttriangle as isize), surface.num_triangles as usize)
}

/// Finds a place for all triangles, those of a surface in the same lightmap. The number of lightmaps and their size.
unsafe fn place_all(env: &Env, model: &model_t, triangles: *mut Triangle) -> (c_int, c_int) {
    let unit = *env.unitspersample;
    let basescale = 1.0 / if 0.0001 > unit { 0.0001 } else { unit };
    let border = *env.borderpixels;
    let maxsize = *env.maxtexturesize as c_int;
    let smallest = border.wrapping_mul(2).wrapping_add(1);
    let mut l = Layout { env, border, size: 0, number: 0, rows: zeroed() };
    l.start(model, if 64 >= smallest { maxsize.min(64) } else { smallest });
    let mut i = 0;
    'surfaces: while i < model.num_surfaces {
        let list = triangles_of(triangles, &*model.data_surfaces.offset(i as isize));
        i += 1;
        let mut scale = basescale;
        for retry in 0..30 {
            // after a couple failed attempts, degrade quality to make it fit
            if retry > 1 {
                scale *= 0.5;
            }
            if l.place(list, scale) {
                break;
            }
            // if we haven't maxed out the lightmap size yet, we start again
            if l.size.wrapping_mul(2) <= maxsize.min(*env.texturesize) {
                (env.rows_free)(&mut l.rows);
                l.start(model, l.size * 2);
                i = 0;
                continue 'surfaces;
            }
            // if we have maxed out the lightmap size, and this triangle does not fit in the same texture as the rest of
            // the surface, we have to retry the entire surface in a new texture (can only use one)
            // with multiple retries, the lightmap quality degrades until it fits (or gives up)
            if i > 1 {
                l.number += 1;
            }
            (env.rows_reset)(&mut l.rows);
        }
    }
    (env.rows_free)(&mut l.rows);
    (l.number + 1, l.size)
}

/// The pixels of all lightmaps and deluxemaps
struct Pixels {
    light: *mut [u8; 4],
    dir: *mut [u8; 4],
    count: usize,
    size: c_int,
}

/// computes the texture coordinates and pixels of a triangle
unsafe fn bake(sampler: &Sampler, t: &Triangle, texcoords: [*mut [f32; 2]; 3], out: &Pixels) {
    let size = out.size;
    let axis = t.axis;
    let (axis1, axis2) = (if axis == 0 { 1 } else { 0 }, if axis == 2 { 1 } else { 2 });
    // FIXME: this is supposed to be interpolated per pixel from vertices
    let normal = normalize(V4::load3(triangle_normal(&t.vertex).as_ptr())).xyz();
    let n = if normal[axis] < 0.0 { normal.map(|n| -n) } else { normal };
    // the third coordinate from the two of the lightmap
    let unit = |axis: usize| {
        let mut u = [0.0f32; 3];
        u[axis] = 1.0;
        u
    };
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let c = cross(unit(axis2), n);
    let slopex = c[axis] / c[axis1];
    let c = cross(unit(axis1), n);
    let slopey = c[axis] / c[axis2];
    let v = &t.vertex;
    let slopebase = v[0][axis] - v[0][axis1] * slopex - v[0][axis2] * slopey;
    for (v, texcoord) in v.iter().zip(texcoords) {
        *texcoord = [
            ((v[axis1] - t.base[0]) * t.scale + t.offset[0] as f32) / size as f32,
            ((v[axis2] - t.base[1]) * t.scale + t.offset[1] as f32) / size as f32,
        ];
    }

    let iscale = 1.0 / t.scale;
    let mut center = [0.0; 3];
    for y in 0..t.size[1] {
        let row = (t.lightmapindex as i64 * size as i64 + y as i64 + t.offset[1] as i64) * size as i64 + t.offset[0] as i64;
        center[axis2] = (y as f32 + 0.5) * iscale + t.base[1];
        for x in 0..t.size[0] {
            // a triangle that didn't fit anywhere can end behind the last lightmap
            let pixel = (row + x as i64) as usize;
            if pixel >= out.count {
                break;
            }
            center[axis1] = (x as f32 + 0.5) * iscale + t.base[0];
            center[axis] = center[axis1] * slopex + center[axis2] * slopey + slopebase;
            let pos = [0, 1, 2].map(|k| center[k] + 0.125 * normal[k]);
            let (light, dir) = sampler.pixel(&pos, &normal);
            *out.light.add(pixel) = light;
            *out.dir.add(pixel) = dir;
        }
    }
}

/// `Mod_GenerateLightmaps_CreateLightmaps`
pub unsafe fn create_lightmaps(env: &Env, model: *mut model_t, triangles: *mut Triangle, sampler: &Sampler) {
    let m = &mut *model;
    if m.texturepool.is_null() {
        m.texturepool = (env.alloctexturepool)();
    }
    let (number, size) = place_all(env, m, triangles);
    let count = number as usize;

    m.brushq3.deluxemapping_modelspace = true;
    m.brushq3.deluxemapping = true;
    m.brushq3.num_mergedlightmaps = number;
    m.brushq3.data_lightmaps = (env.alloc)(m.mempool, count * size_of::<*mut rtexture_t>()) as *mut *mut rtexture_t;
    m.brushq3.data_deluxemaps = (env.alloc)(m.mempool, count * size_of::<*mut rtexture_t>()) as *mut *mut rtexture_t;
    let area = size as usize * size as usize;
    let pixels = Pixels {
        light: (env.alloc)(*env.tempmempool, count * area * 4) as *mut [u8; 4],
        dir: (env.alloc)(*env.tempmempool, count * area * 4) as *mut [u8; 4],
        count: count * area,
        size,
    };
    let texcoords = m.surfmesh.data_texcoordlightmap2f as *mut [f32; 2];
    for i in 0..m.num_surfaces.max(0) as usize {
        let surface = &*m.data_surfaces.add(i);
        for (j, t) in triangles_of(triangles, surface).iter().enumerate() {
            let e = *(m.surfmesh.data_element3i as *const [c_int; 3]).offset(surface.num_firsttriangle as isize + j as isize);
            bake(sampler, t, e.map(|e| texcoords.offset(e as isize)), &pixels);
        }
    }

    let load = |name: &CStr, i: usize, pixels: *mut [u8; 4]| {
        let mut text = [0 as c_char; 32];
        (env.snprintf)(text.as_mut_ptr(), text.len(), name.as_ptr(), i as c_int);
        (env.loadtexture)(m.texturepool, text.as_ptr(), size, pixels.add(i * area) as *const u8)
    };
    for i in 0..count {
        *m.brushq3.data_lightmaps.add(i) = load(c"lightmap%i", i, pixels.light);
        *m.brushq3.data_deluxemaps.add(i) = load(c"deluxemap%i", i, pixels.dir);
    }
    (env.free)(pixels.light as *mut c_void);
    (env.free)(pixels.dir as *mut c_void);

    for i in 0..m.num_surfaces.max(0) as usize {
        let surface = &mut *m.data_surfaces.add(i);
        if let Some(first) = triangles_of(triangles, surface).first() {
            surface.lightmaptexture = *m.brushq3.data_lightmaps.offset(first.lightmapindex as isize);
            surface.deluxemaptexture = *m.brushq3.data_deluxemaps.offset(first.lightmapindex as isize);
            surface.lightmapinfo = null_mut();
        }
    }

    // the lightmaps of Quake are gone
    m.brush.LightPoint = Some(env.lightpoint);
    m.brushq1.lightdata = null_mut();
    forget_lightstyles(model);
    for i in 0..(*model).brush.numsubmodels.max(0) as usize {
        forget_lightstyles(*(*model).brush.submodels.add(i));
    }
}

unsafe fn forget_lightstyles(model: *mut model_t) {
    let b = &mut (*model).brushq1;
    b.lightmapupdateflags = null_mut();
    b.firstrender = false;
    b.num_lightstyles = 0;
    b.data_lightstyleinfo = null_mut();
}
