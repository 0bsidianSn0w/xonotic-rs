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

//! Planes, brushes, effects (fog volumes), vertices and triangles.

use super::lump::*;
use crate::sys::{colplanef_s, colplanef_s__bindgen_ty_1, mplane_s, mplane_s__bindgen_ty_1, q3deffect_s, q3mbrush_s, q3mbrushside_s};
use core::ffi::{c_char, c_int};
use core::mem::MaybeUninit;

/// `PlaneClassify`: which axis the normal lies on (3: none), and the signs of its parts
#[inline(always)]
pub fn plane(v: [f32; 4]) -> mplane_s {
    let type_ = if v[0] == 1.0 {
        0
    } else if v[1] == 1.0 {
        1
    } else if v[2] == 1.0 {
        2
    } else {
        3
    };
    mplane_s {
        __bindgen_anon_1: mplane_s__bindgen_ty_1 { normal_and_dist: v },
        type_,
        signbits: (v[0] < 0.0) as c_int | ((v[1] < 0.0) as c_int) << 1 | ((v[2] < 0.0) as c_int) << 2,
    }
}

/// Mod_Q3BSP_LoadPlanes
///
/// # Safety
/// `loader` and `lump` valid, xrs_q3load_header was called.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_planes(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let records = l.records::<16>(&*lump, c"Mod_Q3BSP_LoadPlanes: funny lump size in %s")?;
        let brush = &raw mut (*l.model).brush;
        let count = records.len() as c_int;
        (*brush).data_planes = l.alloc(records.len());
        (*brush).num_planes = count;
        for (out, r) in slice_mut((*brush).data_planes, count).iter_mut().zip(records) {
            *out = plane([float(r, 0), float(r, 4), float(r, 8), float(r, 12)]);
        }
        Ok(())
    })
}

/// Brush sides, in records of `N` bytes that start with a plane and a texture number.
unsafe fn brushsides<const N: usize>(l: &Loader, lump: &Lump) -> Result {
    let records = l.records::<N>(lump, c"Mod_Q3BSP_LoadBrushSides: funny lump size in %s")?;
    let model = l.model;
    let brush = &raw mut (*model).brush;
    let count = records.len() as c_int;
    (*brush).data_brushsides = l.alloc(records.len());
    (*brush).num_brushsides = count;
    let (planes, num_planes) = ((*brush).data_planes, (*brush).num_planes);
    let (textures, num_textures) = ((*model).data_textures, (*model).num_textures);
    for (out, r) in slice_mut((*brush).data_brushsides, count).iter_mut().zip(records) {
        let (p, t) = (int(r, 0), int(r, 4));
        // as unsigned numbers, negative ones are too large
        if p as u32 >= num_planes as u32 {
            return number_error(c"Mod_Q3BSP_LoadBrushSides: invalid planeindex %i (%i planes)", [p, num_planes]);
        }
        if t as u32 >= num_textures as u32 {
            return number_error(c"Mod_Q3BSP_LoadBrushSides: invalid textureindex %i (%i textures)", [t, num_textures]);
        }
        *out = q3mbrushside_s { plane: planes.add(p as usize), texture: textures.add(t as usize) };
    }
    Ok(())
}

/// Mod_Q3BSP_LoadBrushSides, or with `ig` Mod_Q3BSP_LoadBrushSides_IG
///
/// # Safety
/// As xrs_q3load_planes, and the planes and textures are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_brushsides(loader: *const Loader, lump: *const Lump, ig: bool) {
    (*loader).run(|l| if ig { brushsides::<12>(l, &*lump) } else { brushsides::<8>(l, &*lump) })
}

/// Collision_NewBrushFromPlanes fails from this many planes on, before it looks at them
pub(crate) const MAXPLANES: usize = 256;

/// Mod_Q3BSP_LoadBrushes: the brushes, and a collision brush built from the planes of each
///
/// # Safety
/// As xrs_q3load_planes, and the textures and brush sides are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_brushes(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let records = l.records::<12>(&*lump, c"Mod_Q3BSP_LoadBrushes: funny lump size in %s")?;
        let model = l.model;
        let brush = &raw mut (*model).brush;
        (*brush).data_brushes = l.alloc(records.len());
        (*brush).num_brushes = records.len() as c_int;
        let num_sides = (*brush).num_brushsides;
        let num_textures = (*model).num_textures;
        let sides = slice((*brush).data_brushsides, num_sides);
        let mut planes = [const { MaybeUninit::<colplanef_s>::uninit() }; MAXPLANES];
        for (i, r) in records.iter().enumerate() {
            let (first, count, t) = (int(r, 0), int(r, 4), int(r, 8));
            if !in_range(first, count, num_sides) {
                return number_error(c"Mod_Q3BSP_LoadBrushes: invalid brushside range %i : %i (%i brushsides)", [first, first.wrapping_add(count), num_sides]);
            }
            if t as u32 >= num_textures as u32 {
                return number_error(c"Mod_Q3BSP_LoadBrushes: invalid textureindex %i (%i textures)", [t, num_textures]);
            }
            let texture = (*model).data_textures.add(t as usize);

            // the planes in the form the collision code takes, and all surface flags together
            let mut surfaceflags = 0;
            if count > 0 && (count as usize) < MAXPLANES {
                for (out, side) in planes.iter_mut().zip(&sides[first as usize..][..count as usize]) {
                    let flags = (*side.texture).surfaceflags;
                    out.write(colplanef_s {
                        texture: side.texture,
                        q3surfaceflags: flags,
                        __bindgen_anon_1: colplanef_s__bindgen_ty_1 { normal_and_dist: (*side.plane).__bindgen_anon_1.normal_and_dist },
                    });
                    surfaceflags |= flags;
                }
            }
            let colbrushf = (l.newbrush)((*model).mempool, count, planes.as_ptr() as *const colplanef_s, (*texture).supercontents, surfaceflags, texture, 1);
            *(*brush).data_brushes.add(i) = q3mbrush_s {
                colbrushf,
                numbrushsides: count,
                firstbrushside: (*brush).data_brushsides.wrapping_add(first as usize),
                texture,
            };

            // this whole loop can take a while (e.g. on redstarrepublic4)
            (l.keepalive)();
        }
        Ok(())
    })
}

/// Mod_Q3BSP_LoadEffects
///
/// # Safety
/// As xrs_q3load_planes, and the brushes are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_effects(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let records = l.records::<72>(&*lump, c"Mod_Q3BSP_LoadEffects: funny lump size in %s")?;
        let q3 = &raw mut (*l.model).brushq3;
        let count = records.len() as c_int;
        (*q3).data_effects = l.alloc::<q3deffect_s>(records.len());
        (*q3).num_effects = count;
        let num_brushes = (*l.model).brush.num_brushes;
        for (out, r) in slice_mut((*q3).data_effects, count).iter_mut().zip(records) {
            // 63 bytes at most: the last one stays 0
            for (o, &c) in out.shadername.iter_mut().zip(&r[..63]).take_while(|(_, &c)| c != 0) {
                *o = c as c_char;
            }
            let mut n = int(r, 64);
            if n >= num_brushes {
                (l.printf)(c"Mod_Q3BSP_LoadEffects: invalid brushindex %i (%i brushes), setting to -1\n".as_ptr(), n, num_brushes);
                n = -1;
            }
            out.brushindex = n;
            out.unknown = int(r, 68);
        }
        Ok(())
    })
}

/// Image_LinearFloatFromsRGB, with the C library's pow and the promotions of the C
pub fn linear_from_srgb(c: u8) -> f32 {
    let c = c as f32 * (1.0f32 / 255.0);
    if c <= 0.04045f32 { c * (1.0f32 / 12.92) } else { (((c + 0.055f32) * (1.0f32 / 1.055)) as f64).powf(2.4f32 as f64) as f32 }
}

/// Image_sRGBFloatFromLinear_Lightmap: light in lightmaps is halved, to allow for brighter than white
pub fn srgb_from_linear_lightmap(c: u8) -> f32 {
    let c = c as f32 * (2.0f32 / 255.0);
    (if c < 0.0031308f32 { c * 12.92f32 } else { 1.055f32 * (c as f64).powf((1.0f32 / 2.4f32) as f64) as f32 - 0.055f32 }) * 0.5
}

/// Mod_Q3BSP_LoadVertices: into one array each for positions, normals, texture and lightmap coordinates and colors.
/// The surfaces are made from them, then they're freed.
///
/// # Safety
/// As xrs_q3load_planes.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_vertices(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let records = l.records::<44>(&*lump, c"Mod_Q3BSP_LoadVertices: funny lump size in %s")?;
        let q3 = &raw mut (*l.model).brushq3;
        let count = records.len();
        (*q3).num_vertices = count as c_int;
        let data: *mut f32 = l.alloc::<[f32; 3 + 3 + 2 + 2 + 4]>(count) as *mut f32;
        (*q3).data_vertex3f = data;
        (*q3).data_normal3f = data.wrapping_add(count * 3);
        (*q3).data_texcoordtexture2f = data.wrapping_add(count * 6);
        (*q3).data_texcoordlightmap2f = data.wrapping_add(count * 8);
        (*q3).data_color4f = data.wrapping_add(count * 10);
        if count == 0 {
            return Ok(());
        }

        // if lightmaps are sRGB, vertex colors are sRGB too, so they are linearized (except in the fallback mode,
        // where the brightness is fixed later through lightmapscale)
        let convert: Option<fn(u8) -> f32> = match (l.srgblightmaps != 0, l.srgbfallback != 0) {
            (true, false) => Some(linear_from_srgb),
            (false, true) => Some(srgb_from_linear_lightmap),
            _ => None,
        };
        let (positions, rest) = core::slice::from_raw_parts_mut(data, count * 14).split_at_mut(count * 3);
        let (normals, rest) = rest.split_at_mut(count * 3);
        let (texcoords, rest) = rest.split_at_mut(count * 2);
        let (lightcoords, colors) = rest.split_at_mut(count * 2);
        let positions = positions.as_chunks_mut::<3>().0.iter_mut();
        let normals = normals.as_chunks_mut::<3>().0;
        let texcoords = texcoords.as_chunks_mut::<2>().0;
        let lightcoords = lightcoords.as_chunks_mut::<2>().0;
        let colors = colors.as_chunks_mut::<4>().0;
        // 0xffffff as long as all are white
        let mut white = !0u32;
        for ((((p, n), t), c), (m, r)) in positions.zip(&mut *normals).zip(&mut *texcoords).zip(&mut *colors).zip(lightcoords.iter_mut().zip(records)) {
            *p = [float(r, 0), float(r, 4), float(r, 8)];
            *t = [float(r, 12), float(r, 16)];
            *m = [float(r, 20), float(r, 24)];
            *n = [float(r, 28), float(r, 32), float(r, 36)];
            *c = [r[40], r[41], r[42], r[43]].map(|c| c as f32 * (1.0f32 / 255.0));
            white &= u32::from_le_bytes([r[40], r[41], r[42], r[43]]);
        }
        if let Some(convert) = convert {
            let table: [f32; 256] = core::array::from_fn(|i| convert(i as u8));
            for (c, r) in colors.iter_mut().zip(records) {
                for k in 0..3 {
                    c[k] = table[r[40 + k] as usize];
                }
            }
        }
        if white & 0xffffff != 0xffffff {
            (*l.model).lit = true;
        }
        Ok(())
    })
}

/// Copies a list of numbers; false if any is negative or not below `limit`.
#[inline]
pub fn copy_indices(records: &[[u8; 4]], out: &mut [c_int], limit: c_int) -> bool {
    let limit = limit.max(0) as u32;
    let mut bad = false;
    for (o, r) in out.iter_mut().zip(records) {
        let n = u32::from_le_bytes(*r);
        *o = n as c_int;
        bad |= n >= limit;
    }
    !bad
}

/// Mod_Q3BSP_LoadTriangles
///
/// # Safety
/// As xrs_q3load_planes, and the vertices are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_triangles(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let triangles = l.records::<12>(&*lump, c"Mod_Q3BSP_LoadTriangles: funny lump size in %s")?;
        let records = triangles.as_flattened().as_chunks::<4>().0;
        let q3 = &raw mut (*l.model).brushq3;
        let num_vertices = (*q3).num_vertices;
        if num_vertices == 0 {
            if !records.is_empty() {
                (l.printf)(c"Mod_Q3BSP_LoadTriangles: %s has triangles but no vertexes, broken compiler, ignoring problem\n".as_ptr(), l.name());
            }
            (*q3).num_triangles = 0;
            return Ok(());
        }
        (*q3).data_element3i = l.alloc(records.len());
        (*q3).num_triangles = triangles.len() as c_int;
        let out = slice_mut((*q3).data_element3i, records.len() as c_int);
        if !copy_indices(records, out, num_vertices) {
            for n in out {
                if *n < 0 || *n >= num_vertices {
                    (l.printf)(c"Mod_Q3BSP_LoadTriangles: invalid vertexindex %i (%i vertices), setting to 0\n".as_ptr(), *n, num_vertices);
                    *n = 0;
                }
            }
        }
        Ok(())
    })
}
