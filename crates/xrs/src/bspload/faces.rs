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

//! The faces of all formats but Quake 3: polygons made of edges, and their lightmaps.

use super::{records, ushort};
use crate::meshbuild::normals::{xrs_mod_buildnormals, xrs_mod_buildtexturevectorsfromnormals};
use crate::msg::write::c_int_f64;
use crate::q3load::faces::{c_max, c_min, extend};
use crate::q3load::lump::*;
use crate::shadow::atlas::{xrs_atlas_block, xrs_atlas_reset, Packer};
use crate::sys::{msurface_lightmapinfo_s, msurface_s, rtexture_s};
use core::ffi::{c_int, c_uchar};
use core::ptr::null_mut;

const TEX_SPECIAL: c_int = 1;
const Q2SURF_SKY: c_int = 4;
const Q2SURF_WARP: c_int = 8;
/// no lightmap
const UNLIT: c_int = -1;
/// largest size of the lightmap of a face
const MAX_SIZE: c_int = 256;

/// xrs_bspfaces_t of model_brush.c: what only faces need
#[repr(C)]
pub struct Settings {
    /// gl_max_lightmapsize
    pub maxlightmapsize: c_int,
    /// cl_stainmaps
    pub stainmaps: c_int,
    /// how many bytes the light of the map (and the light directions, if it has them) has
    pub lightsize: usize,
    /// makes an empty lightmap (number, is it a deluxemap, width and height)
    pub newlightmap: unsafe extern "C" fn(c_int, bool, c_int) -> *mut rtexture_s,
}

/// dface_t, or the one of BSP2 with larger numbers
struct Face {
    plane: c_int,
    firstedge: c_int,
    numedges: c_int,
    texinfo: c_int,
    styles: [u8; 4],
    lightofs: c_int,
}

/// Mod_Q1BSP_LoadFaces
///
/// Errors that the C doesn't have: edges that don't exist, more vertices than fit an int, and lightmaps with a size
/// below 1 (from texture coordinates that are too large). A face whose light isn't all in the map is unlit. A face
/// with less than two edges has no triangles; the C gives it a negative number of them, and overwrites those of the
/// face before.
///
/// # Safety
/// `loader` valid, for the lump; `settings` valid; the vertexes, edges, light, planes and texture info are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_faces(loader: *const Loader, settings: *const Settings) {
    (*loader).run(|l| {
        let funnysize = c"Mod_Q1BSP_LoadFaces: funny lump size in %s";
        if (*l.model).brush.isbsp2 {
            let records = records::<28>(l, funnysize)?;
            let read = |r: &[u8; 28]| Face { plane: int(r, 0), firstedge: int(r, 8), numedges: int(r, 12), texinfo: int(r, 16), styles: [r[20], r[21], r[22], r[23]], lightofs: int(r, 24) };
            faces(l, &*settings, records, read)
        } else {
            let records = records::<20>(l, funnysize)?;
            let read = |r: &[u8; 20]| Face { plane: ushort(r, 0), firstedge: int(r, 4), numedges: ushort(r, 8), texinfo: ushort(r, 10), styles: [r[12], r[13], r[14], r[15]], lightofs: int(r, 16) };
            faces(l, &*settings, records, read)
        }
    })
}

/// `floor` or `ceil` of a texture coordinate, to 16 units
fn snap(x: f32, round: impl Fn(f64) -> f64) -> c_int {
    c_int_f64(round(x as f64 / 16.0)).wrapping_mul(16)
}

/// a texture coordinate of a vertex
#[inline(always)]
fn coord(v: &[f32; 3], vec: &[f32; 4]) -> f32 {
    v[0] * vec[0] + v[1] * vec[1] + v[2] * vec[2] + vec[3]
}

/// width and height of a lightmap
fn size(info: &msurface_lightmapinfo_s) -> [c_int; 2] {
    info.extents.map(|e| (e >> 4) + 1)
}

unsafe fn faces<const N: usize>(l: &Loader, settings: &Settings, records: &[[u8; N]], read: impl Fn(&[u8; N]) -> Face) -> Result {
    let model = l.model;
    let (q1, mesh) = (&raw mut (*model).brushq1, &raw mut (*model).surfmesh);
    let count = records.len() as c_int;
    let (num_surfedges, num_texinfo, num_planes) = ((*q1).numsurfedges, (*q1).numtexinfo, (*model).brush.num_planes);
    let mut vertices = 0i64;
    let mut triangles = 0i64;
    for r in records {
        let f = read(r);
        if f.numedges < 0 || !in_range(f.firstedge, f.numedges, num_surfedges) {
            return number_error(c"Mod_Q1BSP_LoadFaces: invalid edge range (firstedge %i, numedges %i, model edges %i)", [f.firstedge, f.numedges, num_surfedges]);
        }
        if f.texinfo as u32 >= num_texinfo as u32 {
            return number_error(c"Mod_Q1BSP_LoadFaces: invalid texinfo index %i(model has %i texinfos)", [f.texinfo, num_texinfo]);
        }
        if f.plane as u32 >= num_planes as u32 {
            return number_error(c"Mod_Q1BSP_LoadFaces: invalid plane index %i (model has %i planes)", [f.plane, num_planes]);
        }
        vertices += f.numedges as i64;
        triangles += (f.numedges - 2).max(0) as i64;
    }
    // (Mod_AllocSurfMesh computes with 16 numbers for each vertex in an int)
    if vertices > c_int::MAX as i64 / 16 {
        return map_error(c"Mod_Q1BSP_LoadFaces: too many vertices in %s");
    }

    (*model).data_surfaces = l.alloc::<msurface_s>(records.len());
    (*model).data_surfaces_lightmapinfo = l.alloc::<msurface_lightmapinfo_s>(records.len());
    (*model).num_surfaces = count;
    (*q1).firstrender = true;
    (*q1).lightmapupdateflags = l.alloc::<c_uchar>(records.len());
    (l.allocsurfmesh)((*model).mempool, vertices as c_int, triangles as c_int, true, false);

    let surfaces = slice_mut((*model).data_surfaces, count);
    let infos = (*model).data_surfaces_lightmapinfo;
    let update = slice_mut((*q1).lightmapupdateflags, count);
    let surfedges = slice((*q1).surfedges, num_surfedges);
    let edges = slice((*q1).edges, (*q1).numedges);
    let vertexes = slice((*q1).vertexes, (*q1).numvertexes);
    let vertex3f = slice_mut((*mesh).data_vertex3f as *mut [f32; 3], vertices as c_int);
    let texcoord2f = slice_mut((*mesh).data_texcoordtexture2f as *mut [f32; 2], vertices as c_int);
    let element3i = slice_mut((*mesh).data_element3i as *mut [c_int; 3], triangles as c_int);
    let isq2 = (*model).brush.isq2bsp;
    // how many bytes the light has for each sample in the file: Quake's is white, and has been expanded
    let samplesize = if (*model).brush.ishlbsp || isq2 { 1 } else { 3 };
    let areaweighting = l.areaweighting != 0;
    let mut largest = bound(MAX_SIZE, settings.maxlightmapsize, l.maxtexturesize);
    let mut totalsamples: c_int = 0;
    let (mut firstvertex, mut firsttriangle) = (0usize, 0usize);

    for (i, (surface, r)) in surfaces.iter_mut().zip(records).enumerate() {
        let mut f = read(r);
        let info = &mut *infos.add(i);
        surface.lightmapinfo = info;
        info.styles = f.styles;
        info.texinfo = (*q1).texinfo.add(f.texinfo as usize);
        let texinfo = &*info.texinfo;
        surface.texture = (*model).data_textures.add(texinfo.textureindex as usize);
        let texture = &*surface.texture;
        // Quake 2 doesn't use lightmaps on sky or warped surfaces (water), but still has an offset of 0
        if f.lightofs == 0 && texture.q2flags & (Q2SURF_SKY | Q2SURF_WARP) != 0 {
            f.lightofs = UNLIT;
        }

        let (numvertices, numtriangles) = (f.numedges as usize, (f.numedges - 2).max(0) as usize);
        surface.num_firstvertex = firstvertex as c_int;
        surface.num_vertices = f.numedges;
        surface.num_firsttriangle = firsttriangle as c_int;
        surface.num_triangles = numtriangles as c_int;
        let polygon = &mut vertex3f[firstvertex..][..numvertices];
        let texcoords = &mut texcoord2f[firstvertex..][..numvertices];
        let elements = &mut element3i[firsttriangle..][..numtriangles];
        firstvertex += numvertices;
        firsttriangle += numtriangles;

        // convert edges back to a normal polygon; negative ones go from the second vertex to the first
        let (mut texmins, mut texmaxs) = ([0f32; 2], [0f32; 2]);
        let scale = [texture.width as f32, texture.height as f32];
        for (k, &e) in surfedges[f.firstedge as usize..][..numvertices].iter().enumerate() {
            let Some(edge) = edges.get(e.unsigned_abs() as usize) else {
                return number_error(c"Mod_Q1BSP_LoadFaces: invalid edge index %i (model has %i edges)", [e, (*q1).numedges]);
            };
            // (xrs_q1bsp_edges leaves only valid ones)
            let v = vertexes[edge.v[(e < 0) as usize] as usize].position;
            polygon[k] = v;
            let st = [coord(&v, &texinfo.vecs[0]), coord(&v, &texinfo.vecs[1])];
            texcoords[k] = [st[0] / scale[0], st[1] / scale[1]];
            if k == 0 {
                (surface.mins, surface.maxs) = (v, v);
                (texmins, texmaxs) = (st, st);
            } else {
                extend(&mut surface.mins, &mut surface.maxs, &v);
                for j in 0..2 {
                    texmins[j] = c_min(texmins[j], st[j]);
                    texmaxs[j] = c_max(texmaxs[j], st[j]);
                }
            }
        }
        for (k, e) in elements.iter_mut().enumerate() {
            *e = [0, k as c_int + 1, k as c_int + 2].map(|n| n + surface.num_firstvertex);
        }
        let (first, elements) = (surface.num_firstvertex, elements.as_ptr() as *const c_int);
        xrs_mod_buildnormals(first, f.numedges, surface.num_triangles, (*mesh).data_vertex3f, elements, (*mesh).data_normal3f, areaweighting);
        xrs_mod_buildtexturevectorsfromnormals(
            first, f.numedges, surface.num_triangles, (*mesh).data_vertex3f, (*mesh).data_texcoordtexture2f, (*mesh).data_normal3f, elements, (*mesh).data_svector3f, (*mesh).data_tvector3f,
            areaweighting,
        );

        for j in 0..2 {
            info.texturemins[j] = snap(texmins[j], f64::floor);
            info.extents[j] = snap(texmaxs[j], f64::ceil).wrapping_sub(info.texturemins[j]);
        }
        let [width, height] = size(info);

        surface.deluxemaptexture = l.blanknormalmap;
        let special = texinfo.q1flags & TEX_SPECIAL != 0;
        let bad = c"Bad surface extents";
        if f.lightofs == UNLIT {
            // give non-lightmapped water a 1x white lightmap
            if !isq2 && texture.name[0] == b'*' as _ && special && width <= MAX_SIZE && height <= MAX_SIZE {
                if width < 1 || height < 1 {
                    return number_error(bad, []);
                }
                let bytes = (width * height * 3) as usize;
                info.samples = l.alloc(bytes);
                info.samples.write_bytes(128, bytes);
                info.styles[0] = 0;
            }
        } else {
            let maps = info.styles.iter().take_while(|&&s| s != 255).count() as i64;
            let bytes = maps * width as i64 * height as i64 * 3;
            let offset = f.lightofs as i64 * samplesize;
            if offset >= 0 && offset + bytes.max(0) <= settings.lightsize as i64 {
                info.samples = (*q1).lightdata.wrapping_add(offset as usize);
                if samplesize == 3 && !(*q1).nmaplightdata.is_null() {
                    info.nmapsamples = (*q1).nmaplightdata.wrapping_add(offset as usize);
                }
            }
        }

        // (the C looks at the size before it reads any light, so also for those whose light isn't in the file)
        let lit = f.lightofs > 0 || f.lightofs == 0 && !(*q1).lightdata.is_null();
        if lit && special && (width > MAX_SIZE || height > MAX_SIZE) {
            return number_error(bad, []);
        }

        // does this need a lightmap
        if !special || !info.samples.is_null() {
            if width > MAX_SIZE || height > MAX_SIZE || width < 1 || height < 1 {
                return number_error(bad, []);
            }
            largest = largest.max(width).max(height);
            totalsamples = totalsamples.wrapping_add(width * height);
            // upload it the first time the surface is seen. The code below looks at this, too.
            update[i] = 1;
            (*model).lit = true;
        }
    }

    // small maps (such as ammo boxes) don't need big lightmap textures, so guess a good size from the number of samples
    let limit = bound(128, settings.maxlightmapsize, l.maxtexturesize);
    let mut lightmapsize = 64;
    while lightmapsize < largest && lightmapsize < limit && totalsamples > lightmapsize * lightmapsize {
        lightmapsize *= 2;
    }
    if l.dedicated == 0 {
        lightmaps(l, settings, lightmapsize);
    }

    // 16 bit elements if possible
    if !(*mesh).data_element3s.is_null() {
        let out = slice_mut((*mesh).data_element3s, triangles as c_int * 3);
        for (o, &e) in out.iter_mut().zip(slice((*mesh).data_element3i, triangles as c_int * 3)) {
            *o = e as u16;
        }
    }
    Ok(())
}

/// the C's bound(min, x, max) of ints
fn bound(min: c_int, x: c_int, max: c_int) -> c_int {
    if x >= min { x.min(max) } else { min }
}

/// The second half of Mod_Q1BSP_LoadFaces: a place in a lightmap texture for each face that needs one, and memory for
/// permanent marks on walls.
unsafe fn lightmaps(l: &Loader, settings: &Settings, lightmapsize: c_int) {
    let model = l.model;
    let (q1, q3, mesh) = (&raw mut (*model).brushq1, &raw mut (*model).brushq3, &raw mut (*model).surfmesh);
    let count = (*model).num_surfaces;
    let update = slice((*q1).lightmapupdateflags, count);
    let surfaces = || slice_mut((*model).data_surfaces, count).iter_mut().zip(update).filter(|(_, &u)| u != 0).map(|(s, _)| s);

    // (the rows stay allocated, as in the C)
    let mut packer = Packer { width: lightmapsize, height: lightmapsize, current_y: 0, rows: l.alloc(lightmapsize as usize) };
    xrs_atlas_reset(&mut packer);
    let deluxe = !(*q1).nmaplightdata.is_null();
    let (mut lightmap, mut deluxemap) = (null_mut::<rtexture_s>(), l.blanknormalmap);
    let mut number = 0;
    let mut stainsize = 0usize;
    let scale = 1.0f32 / lightmapsize as f32;
    for surface in surfaces() {
        let info = &mut *surface.lightmapinfo;
        let [width, height] = size(info);
        stainsize += (width * height * 3) as usize;
        let (mut x, mut y) = (0, 0);
        if lightmap.is_null() || !xrs_atlas_block(&mut packer, width, height, &mut x, &mut y) {
            // could not find room, make a new lightmap
            (*q3).num_mergedlightmaps = number + 1;
            // (the callback also makes the texture pool, before the arrays grow)
            lightmap = (settings.newlightmap)(number, false, lightmapsize);
            (*q3).data_lightmaps = grow(l, (*q3).data_lightmaps, number as usize);
            (*q3).data_deluxemaps = grow(l, (*q3).data_deluxemaps, number as usize);
            *(*q3).data_lightmaps.add(number as usize) = lightmap;
            if deluxe {
                deluxemap = (settings.newlightmap)(number, true, lightmapsize);
                *(*q3).data_deluxemaps.add(number as usize) = deluxemap;
            }
            number += 1;
            xrs_atlas_reset(&mut packer);
            xrs_atlas_block(&mut packer, width, height, &mut x, &mut y);
        }
        surface.lightmaptexture = lightmap;
        surface.deluxemaptexture = deluxemap;
        info.lightmaporigin = [x, y];

        let base = [x as f32 * scale, y as f32 * scale];
        let first = surface.num_firstvertex as usize;
        let vertex3f = slice(((*mesh).data_vertex3f as *const [f32; 3]).add(first), surface.num_vertices);
        let coords = slice_mut(((*mesh).data_texcoordlightmap2f as *mut [f32; 2]).add(first), surface.num_vertices);
        let offsets = slice_mut((*mesh).data_lightmapoffsets.add(first), surface.num_vertices);
        let texinfo = &*info.texinfo;
        for ((v, coord2f), offset) in vertex3f.iter().zip(coords).zip(offsets) {
            // in samples of the lightmap
            let uv: [f32; 2] = core::array::from_fn(|j| ((coord(v, &texinfo.vecs[j]) + 8.0 - info.texturemins[j] as f32) as f64 * (1.0 / 16.0)) as f32);
            *coord2f = [uv[0] * scale + base[0], uv[1] * scale + base[1]];
            // where the light of the vertex is, for vertex lighting
            let at = [bound(0, c_int_f64(uv[0] as f64), width - 1), bound(0, c_int_f64(uv[1] as f64), height - 1)];
            *offset = (at[1] * width + at[0]) * 3;
        }
    }

    if settings.stainmaps != 0 {
        // permanent marks on walls start out white
        let mut stains = l.alloc::<c_uchar>(stainsize);
        if stainsize > 0 {
            stains.write_bytes(255, stainsize);
        }
        for surface in surfaces() {
            let info = &mut *surface.lightmapinfo;
            let [width, height] = size(info);
            info.stainsamples = stains;
            stains = stains.wrapping_add((width * height * 3) as usize);
        }
    }
}

/// the array with room for one more
unsafe fn grow(l: &Loader, old: *mut *mut rtexture_s, count: usize) -> *mut *mut rtexture_s {
    let new = l.alloc(count + 1);
    if !old.is_null() {
        core::ptr::copy_nonoverlapping(old, new, count);
        l.free(old);
    }
    new
}
