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

//! The surfaces of the map. All of them share one mesh; curved ones (patches) are turned into triangles here, once to
//! be drawn and once, coarser, to collide with.

use super::lump::*;
use super::patches::{close_seams, divide, Patch, LOD_COLLISION, LOD_VISUAL};
use crate::meshbuild::{
    curves::{xrs_q3patch_dimfortess, xrs_q3patch_tesselatefloat, xrs_q3patch_triangleelements, PatchInfo, PatchLod},
    elements::xrs_mod_removedegeneratetriangles,
    normals::xrs_mod_buildtexturevectorsfromnormals,
};
use crate::sys::{msurface_s, texture_s};
use core::ffi::{c_char, c_int};
use core::ptr::{copy_nonoverlapping, null_mut};

const FLAT: c_int = 1;
const PATCH: c_int = 2;
// 3 is a mesh, which is stored as a flat one is
const FLARE: c_int = 4;

/// The most vertices and triangles the C's int arithmetic can handle (Mod_AllocSurfMesh multiplies the vertices by
/// 20). The C goes on with whatever remains of a larger number.
const MAX_VERTICES: i64 = c_int::MAX as i64 / 20;
const MAX_TRIANGLES: i64 = c_int::MAX as i64 / 6;

/// what is used of a q3dface_t
struct Face {
    texture: c_int,
    effect: c_int,
    kind: c_int,
    firstvertex: c_int,
    numvertices: c_int,
    firstelement: c_int,
    numelements: c_int,
    lightmap: c_int,
    lodgroup: [f32; 6],
    patchsize: [c_int; 2],
}

/// size of a q3dface_t
pub const FACE: usize = 104;

impl Face {
    #[inline(always)]
    fn read(r: &[u8; FACE]) -> Face {
        Face {
            texture: int(r, 0),
            effect: int(r, 4),
            kind: int(r, 8),
            firstvertex: int(r, 12),
            numvertices: int(r, 16),
            firstelement: int(r, 20),
            numelements: int(r, 24),
            lightmap: int(r, 28),
            lodgroup: [60, 64, 68, 72, 76, 80].map(|i| float(r, i)),
            patchsize: [int(r, 96), int(r, 100)],
        }
    }
}

/// vertices and triangles of a patch of this size after the division: Q3PatchDimForTess without the overflow
fn patch_counts(size: [c_int; 2], lod: PatchLod) -> (i64, i64) {
    let side = |size: c_int, tess: c_int| {
        let steps = size as i64 - 1;
        1 + if tess > 0 { steps * tess as i64 } else { steps / 2 }
    };
    let (w, h) = (side(size[0], lod.xtess), side(size[1], lod.ytess));
    (w.saturating_mul(h), ((w - 1) * 2).saturating_mul(h - 1))
}

unsafe fn texture_name(texture: *const texture_s) -> *const c_char {
    if texture.is_null() { c"(none)".as_ptr() } else { (*texture).name.as_ptr() }
}

/// First pass: texture, effect and lightmap of each surface, and how many vertices and triangles it has. Faces with
/// bad numbers in them stay empty. Returns the patches, and the vertices and triangles of all surfaces (of a patch:
/// its control points).
unsafe fn read_surfaces(l: &Loader, faces: &[[u8; FACE]], surfaces: &mut [msurface_s]) -> (Vec<Patch>, i64, i64) {
    let model = l.model;
    let q3 = &raw const (*model).brushq3;
    let num_textures = (*model).num_textures;
    let (num_vertices, num_elements) = ((*q3).num_vertices, (*q3).num_triangles * 3);
    let vertices = slice((*q3).data_vertex3f as *const [f32; 3], num_vertices);
    let mut patches = Vec::new();
    let (mut meshvertices, mut meshtriangles) = (0i64, 0i64);
    for (i, (out, r)) in surfaces.iter_mut().zip(faces).enumerate() {
        let f = Face::read(r);
        let id = i as c_int;
        if !(FLAT..=FLARE).contains(&f.kind) {
            (l.dprintf)(c"Mod_Q3BSP_LoadFaces: face #%i: unknown face type %i\n".as_ptr(), id, f.kind);
            continue;
        }
        if f.texture < 0 || f.texture >= num_textures {
            (l.dprintf)(c"Mod_Q3BSP_LoadFaces: face #%i: invalid textureindex %i (%i textures)\n".as_ptr(), id, f.texture, num_textures);
            continue;
        }
        out.texture = (*model).data_textures.add(f.texture as usize);
        let name = texture_name(out.texture);
        let num_effects = (*q3).num_effects;
        if f.effect < -1 || f.effect >= num_effects {
            if l.developer_extra != 0 {
                (l.dprintf)(c"Mod_Q3BSP_LoadFaces: face #%i (texture \"%s\"): invalid effectindex %i (%i effects)\n".as_ptr(), id, name, f.effect, num_effects);
            }
        } else if f.effect >= 0 {
            out.effect = (*q3).data_effects.add(f.effect as usize);
        }

        if l.dedicated == 0 {
            out.lightmaptexture = null_mut();
            out.deluxemaptexture = l.blanknormalmap;
            let num_lightmaps = (*q3).num_originallightmaps;
            if f.lightmap >= 0 {
                let merged = f.lightmap as usize >> (*q3).num_lightmapmergedwidthheightdeluxepower;
                // (an odd number of lightmaps in a deluxemapped map leaves the last one without a texture)
                if f.lightmap < num_lightmaps && merged < (*q3).num_mergedlightmaps.max(0) as usize {
                    out.lightmaptexture = *(*q3).data_lightmaps.add(merged);
                    if (*q3).deluxemapping {
                        out.deluxemaptexture = *(*q3).data_deluxemaps.add(merged);
                    }
                    (*model).lit = true;
                } else if num_lightmaps != 0 {
                    (l.printf)(c"Mod_Q3BSP_LoadFaces: face #%i (texture \"%s\"): invalid lightmapindex %i (%i lightmaps)\n".as_ptr(), id, name, f.lightmap, num_lightmaps);
                }
            }
        }

        let numtriangles = f.numelements / 3;
        if numtriangles * 3 != f.numelements {
            (l.printf)(c"Mod_Q3BSP_LoadFaces: face #%i (texture \"%s\"): numelements %i is not a multiple of 3\n".as_ptr(), id, name, f.numelements);
            continue;
        }
        // (the C lets negative numbers through, and then allocates too little for the other surfaces)
        if f.numvertices < 0 || !in_range(f.firstvertex, f.numvertices, num_vertices) {
            let end = f.firstvertex.wrapping_add(f.numvertices);
            (l.printf)(c"Mod_Q3BSP_LoadFaces: face #%i (texture \"%s\"): invalid vertex range %i : %i (%i vertices)\n".as_ptr(), id, name, f.firstvertex, end, num_vertices);
            continue;
        }
        if f.numelements < 0 || !in_range(f.firstelement, f.numelements, num_elements) {
            let end = f.firstelement.wrapping_add(f.numelements);
            (l.printf)(c"Mod_Q3BSP_LoadFaces: face #%i (texture \"%s\"): invalid element range %i : %i (%i elements)\n".as_ptr(), id, name, f.firstelement, end, num_elements);
            continue;
        }
        if f.kind == PATCH {
            let [w, h] = f.patchsize;
            let points = w as i64 * h as i64;
            if points != f.numvertices as i64 || w < 3 || h < 3 || w & 1 == 0 || h & 1 == 0 || points >= l.maxpatchvertices as i64 {
                (l.printf)(c"Mod_Q3BSP_LoadFaces: face #%i (texture \"%s\"): invalid patchsize %ix%i\n".as_ptr(), id, name, w, h);
                continue;
            }
            let firstvertex = f.firstvertex as usize;
            let lods = divide([w as usize, h as usize], &vertices[firstvertex..][..points as usize], &l.visual, &l.collision);
            patches.push(Patch { info: PatchInfo { xsize: w, ysize: h, lods }, face: i, lodgroup: f.lodgroup, firstvertex });
        } else if f.kind == FLARE {
            if l.developer_extra != 0 {
                (l.dprintf)(c"Mod_Q3BSP_LoadFaces: face #%i (texture \"%s\"): Q3FACETYPE_FLARE not supported (yet)\n".as_ptr(), id, name);
            }
            // don't render it
            continue;
        }
        out.num_vertices = f.numvertices;
        out.num_triangles = numtriangles;
        meshvertices += f.numvertices as i64;
        meshtriangles += numtriangles as i64;
    }
    (patches, meshvertices, meshtriangles)
}

/// The arrays of the mesh being filled: where the next surface goes, and in parallel its source.
struct Mesh {
    vertex3f: *mut f32,
    normal3f: *mut f32,
    texcoord2f: *mut f32,
    lightcoord2f: *mut f32,
    color4f: *mut f32,
}

impl Mesh {
    fn at(&self, vertex: usize) -> Mesh {
        Mesh {
            vertex3f: self.vertex3f.wrapping_add(vertex * 3),
            normal3f: self.normal3f.wrapping_add(vertex * 3),
            texcoord2f: self.texcoord2f.wrapping_add(vertex * 2),
            lightcoord2f: self.lightcoord2f.wrapping_add(vertex * 2),
            color4f: self.color4f.wrapping_add(vertex * 4),
        }
    }

    /// Copies `count` vertices from `from`.
    unsafe fn copy(&self, from: &Mesh, count: usize) {
        copy_nonoverlapping(from.vertex3f, self.vertex3f, count * 3);
        copy_nonoverlapping(from.normal3f, self.normal3f, count * 3);
        copy_nonoverlapping(from.texcoord2f, self.texcoord2f, count * 2);
        copy_nonoverlapping(from.lightcoord2f, self.lightcoord2f, count * 2);
        copy_nonoverlapping(from.color4f, self.color4f, count * 4);
    }

    /// Makes the vertices of a patch from its control points `from`.
    unsafe fn tesselate(&self, from: &Mesh, size: [c_int; 2], lod: PatchLod) {
        for (n, to, from) in [
            (3, self.vertex3f, from.vertex3f),
            (3, self.normal3f, from.normal3f),
            (2, self.texcoord2f, from.texcoord2f),
            (2, self.lightcoord2f, from.lightcoord2f),
            (4, self.color4f, from.color4f),
        ] {
            xrs_q3patch_tesselatefloat(n, n * 4, to, size[0], size[1], n * 4, from, lod.xtess, lod.ytess);
        }
    }
}

/// `Mod_SnapVertices(3, n, v, 1)`: rounds down to whole units
pub fn snap_down(v: &mut [f32]) {
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::*;
        let (fours, rest) = v.as_chunks_mut::<4>();
        // SAFETY: SSE2 is part of x86-64
        let floor = |v: &mut [f32; 4]| unsafe {
            let x = _mm_loadu_ps(v.as_ptr());
            let sign = _mm_set1_ps(-0.0);
            // from 2^23 on (and NaN) there is nothing after the point, and it may not fit an int
            let small = _mm_cmplt_ps(_mm_andnot_ps(sign, x), _mm_set1_ps(8388608.0));
            let t = _mm_cvtepi32_ps(_mm_cvttps_epi32(x));
            let down = _mm_sub_ps(t, _mm_and_ps(_mm_cmpgt_ps(t, x), _mm_set1_ps(1.0)));
            // -0 stays -0
            let down = _mm_or_ps(down, _mm_and_ps(sign, x));
            _mm_storeu_ps(v.as_mut_ptr(), _mm_or_ps(_mm_and_ps(small, down), _mm_andnot_ps(small, x)));
        };
        fours.iter_mut().for_each(floor);
        let mut last = [0.0; 4];
        last[..rest.len()].copy_from_slice(rest);
        floor(&mut last);
        rest.copy_from_slice(&last[..rest.len()]);
    }
    #[cfg(not(target_arch = "x86_64"))]
    for v in v {
        *v = v.floor();
    }
}

/// `min(a, b)` and `max(a, b)` of mathlib.h: with a NaN, or two zeros, `b`
#[inline(always)]
pub fn c_min(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}
#[inline(always)]
pub fn c_max(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// extends a box to a point
#[inline(always)]
pub fn extend(mins: &mut [f32; 3], maxs: &mut [f32; 3], v: &[f32; 3]) {
    for k in 0..3 {
        mins[k] = c_min(mins[k], v[k]);
        maxs[k] = c_max(maxs[k], v[k]);
    }
}

/// Second pass over a face that isn't a patch: its indices, now into the mesh. Returns how many point outside of its
/// vertices.
unsafe fn copy_elements(from: *const c_int, to: *mut c_int, numelements: usize, firstvertex: c_int, numvertices: c_int) -> usize {
    let (from, to) = (core::slice::from_raw_parts(from, numelements), core::slice::from_raw_parts_mut(to, numelements));
    let mut invalid = 0u32;
    for (o, &e) in to.iter_mut().zip(from) {
        *o = e.wrapping_add(firstvertex);
        // (xrs_q3load_triangles leaves no negative ones)
        invalid += (e >= numvertices) as u32;
    }
    invalid as usize
}

/// Mod_Q3BSP_LoadFaces
///
/// Two things the C doesn't check are errors here: a map with faces but no textures, and one with more vertices or
/// triangles than fit in an int. Faces that were skipped because of a bad type or texture number get the first
/// texture instead of none, as code that goes through the surfaces of a model relies on there being one.
///
/// # Safety
/// `loader` and `lump` valid, xrs_q3load_header was called, and the textures, effects, vertices, triangles and
/// lightmaps are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_faces(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| load_faces(l, &*lump))
}

unsafe fn load_faces(l: &Loader, lump: &Lump) -> Result {
    let faces = l.records::<FACE>(lump, c"Mod_Q3BSP_LoadFaces: funny lump size in %s")?;
    let model = l.model;
    let brush = &raw mut (*model).brush;
    let q3 = &raw mut (*model).brushq3;
    let mesh = &raw mut (*model).surfmesh;
    (*model).data_surfaces = l.alloc(faces.len());
    (*model).num_surfaces = faces.len() as c_int;
    if !faces.is_empty() && (*model).num_textures == 0 {
        return map_error(c"Mod_Q3BSP_LoadFaces: %s has faces but no textures");
    }
    let surfaces = slice_mut((*model).data_surfaces, faces.len() as c_int);
    let (mut patches, mut meshvertices, mut meshtriangles) = read_surfaces(l, faces, surfaces);

    // fix patch tesselations so that they make no seams
    let controlpoints = slice((*q3).data_vertex3f as *const [f32; 3], (*q3).num_vertices);
    close_seams(&mut patches, controlpoints);

    // now it's known how many vertices and triangles they become (the control points stay counted too)
    let (mut collisionvertices, mut collisiontriangles) = (0i64, 0i64);
    for p in &patches {
        let size = [p.info.xsize, p.info.ysize];
        let (v, t) = patch_counts(size, p.info.lods[LOD_VISUAL]);
        let (cv, ct) = patch_counts(size, p.info.lods[LOD_COLLISION]);
        meshvertices = meshvertices.saturating_add(v);
        meshtriangles = meshtriangles.saturating_add(t);
        collisionvertices = collisionvertices.saturating_add(cv);
        collisiontriangles = collisiontriangles.saturating_add(ct);
        // (if they don't fit an int, neither do the sums)
        let out = &mut surfaces[p.face];
        out.num_vertices = v as c_int;
        out.num_triangles = t as c_int;
        out.num_collisionvertices = cv as c_int;
        out.num_collisiontriangles = ct as c_int;
    }
    if meshvertices.max(collisionvertices) > MAX_VERTICES || meshtriangles.max(collisiontriangles) > MAX_TRIANGLES {
        return map_error(c"Mod_Q3BSP_LoadFaces: %s has too many vertices or triangles");
    }
    (l.allocsurfmesh)((*model).mempool, meshvertices as c_int, meshtriangles as c_int, false, true);
    if collisiontriangles > 0 {
        (*brush).data_collisionvertex3f = l.alloc::<[f32; 3]>(collisionvertices as usize) as *mut f32;
        (*brush).data_collisionelement3i = l.alloc::<[c_int; 3]>(collisiontriangles as usize) as *mut c_int;
    }

    let source = Mesh {
        vertex3f: (*q3).data_vertex3f,
        normal3f: (*q3).data_normal3f,
        texcoord2f: (*q3).data_texcoordtexture2f,
        lightcoord2f: (*q3).data_texcoordlightmap2f,
        color4f: (*q3).data_color4f,
    };
    let target = Mesh {
        vertex3f: (*mesh).data_vertex3f,
        normal3f: (*mesh).data_normal3f,
        texcoord2f: (*mesh).data_texcoordtexture2f,
        lightcoord2f: (*mesh).data_texcoordlightmap2f,
        color4f: (*mesh).data_lightmapcolor4f,
    };
    let (mut meshvertices, mut meshtriangles) = (0usize, 0usize);
    let (mut collisionvertices, mut collisiontriangles) = (0usize, 0usize);
    // the lightmap texture last seen, and its size in lightmaps
    let mut merged = (null_mut(), [1; 2]);
    let mut patch = patches.iter();
    for (i, (out, r)) in surfaces.iter_mut().zip(faces).enumerate() {
        if out.num_vertices < 3 || out.num_triangles < 1 {
            continue;
        }
        let f = Face::read(r);
        let firstvertex = meshvertices as c_int;
        out.num_firstvertex = firstvertex;
        out.num_firsttriangle = meshtriangles as c_int;
        out.num_firstcollisiontriangle = collisiontriangles as c_int;
        let from = source.at(f.firstvertex as usize);
        let to = target.at(meshvertices);
        let elements = (*mesh).data_element3i.add(meshtriangles * 3);
        let mut invalidelements = 0;
        if f.kind != PATCH {
            to.copy(&from, out.num_vertices as usize);
            let from = (*q3).data_element3i.add(f.firstelement as usize);
            invalidelements = copy_elements(from, elements, out.num_triangles as usize * 3, firstvertex, out.num_vertices);
        } else {
            // all patches have more than 3 vertices, so this comes to each of them, in order
            let p = patch.next().filter(|p| p.face == i).expect("patch without its size");
            let size = f.patchsize;
            let (visual, collision) = (p.info.lods[LOD_VISUAL], p.info.lods[LOD_COLLISION]);
            to.tesselate(&from, size, visual);
            let (w, h) = (xrs_q3patch_dimfortess(size[0], visual.xtess), xrs_q3patch_dimfortess(size[1], visual.ytess));
            xrs_q3patch_triangleelements(elements, w, h, firstvertex);
            let numtriangles = out.num_triangles;
            out.num_triangles = xrs_mod_removedegeneratetriangles(numtriangles, elements, elements, target.vertex3f);
            if l.developer_extra != 0 {
                let n = out.num_triangles;
                if n < numtriangles {
                    (l.dprintf)(
                        c"Mod_Q3BSP_LoadFaces: %ix%i curve subdivided to %i vertices / %i triangles, %i degenerate triangles removed (leaving %i)\n".as_ptr(),
                        size[0], size[1], out.num_vertices, numtriangles, numtriangles - n, n,
                    );
                } else {
                    (l.dprintf)(c"Mod_Q3BSP_LoadFaces: %ix%i curve subdivided to %i vertices / %i triangles\n".as_ptr(), size[0], size[1], out.num_vertices, n);
                }
            }

            // q3map does not put in collision brushes for curves... ugh
            // build the lower quality collision geometry
            let (w, h) = (xrs_q3patch_dimfortess(size[0], collision.xtess), xrs_q3patch_dimfortess(size[1], collision.ytess));
            let (cv, ct) = (out.num_collisionvertices, out.num_collisiontriangles);
            let vertices = (*brush).data_collisionvertex3f.add(collisionvertices * 3);
            let elements = (*brush).data_collisionelement3i.add(collisiontriangles * 3);
            xrs_q3patch_tesselatefloat(3, 12, vertices, size[0], size[1], 12, from.vertex3f, collision.xtess, collision.ytess);
            xrs_q3patch_triangleelements(elements, w, h, collisionvertices as c_int);
            snap_down(slice_mut(vertices, cv * 3));
            out.num_collisiontriangles = xrs_mod_removedegeneratetriangles(ct, elements, elements, (*brush).data_collisionvertex3f);
            if l.developer_extra != 0 {
                (l.dprintf)(
                    c"Mod_Q3BSP_LoadFaces: %ix%i curve became %i:%i vertices / %i:%i triangles (%i:%i degenerate)\n".as_ptr(),
                    size[0], size[1], out.num_vertices, cv, numtriangles, ct, numtriangles - out.num_triangles, ct - out.num_collisiontriangles,
                );
            }
            collisionvertices += cv as usize;
            collisiontriangles += out.num_collisiontriangles as usize;
        }
        let numvertices = out.num_vertices as usize;
        meshvertices += numvertices;
        meshtriangles += out.num_triangles as usize;

        if invalidelements > 0 {
            let elements = slice_mut(elements, out.num_triangles * 3);
            (l.printf)(
                c"^3Mod_Q3BSP_LoadFaces: Warning: face #%i has %i invalid elements, type = %i, texture->name = \"%s\", texture->surfaceflags = %i, firstvertex = %i, numvertices = %i, firstelement = %i, numelements = %i, elements list:\n".as_ptr(),
                i as c_int, invalidelements as c_int, f.kind, texture_name(out.texture), (*out.texture).surfaceflags, f.firstvertex, out.num_vertices, f.firstelement, out.num_triangles * 3,
            );
            for e in elements {
                (l.printf)(c" %i".as_ptr(), *e - firstvertex);
                if *e - firstvertex >= out.num_vertices {
                    *e = firstvertex;
                }
            }
            (l.printf)(c"%s".as_ptr(), c"\n".as_ptr());
        }

        if l.dedicated == 0 && !out.lightmaptexture.is_null() {
            // figure out which part of the merged lightmap this fits into
            if merged.0 != out.lightmaptexture {
                let mut size = [0; 2];
                (l.texturesize)(out.lightmaptexture, size.as_mut_ptr());
                // (at least 1, or the C would divide by zero)
                merged = (out.lightmaptexture, size.map(|s| (s / (*q3).lightmapsize.max(1)).max(1)));
            }
            let [w, h] = merged.1;
            let index = f.lightmap >> (*q3).deluxemapping as c_int & w.wrapping_mul(h).wrapping_sub(1);
            let scale = [1.0 / w as f32, 1.0 / h as f32];
            let base = [(index % w) as f32 * scale[0], (index / w) as f32 * scale[1]];
            // modify the lightmap texcoords to match this region of the merged lightmap
            for v in core::slice::from_raw_parts_mut(to.lightcoord2f as *mut [f32; 2], numvertices) {
                *v = [v[0] * scale[0] + base[0], v[1] * scale[1] + base[1]];
            }
        }

        // calculate a bounding box
        let vertices = core::slice::from_raw_parts(to.vertex3f as *const [f32; 3], numvertices);
        let (mut mins, mut maxs) = (vertices[0], vertices[0]);
        for v in &vertices[1..] {
            extend(&mut mins, &mut maxs, v);
        }
        out.mins = mins.map(|v| v - 1.0);
        out.maxs = maxs.map(|v| v + 1.0);
    }

    let vertices = slice((*mesh).data_vertex3f, (*mesh).num_vertices * 3);
    for (i, out) in surfaces.iter_mut().enumerate() {
        let id = i as c_int;
        if out.num_vertices == 0 {
            (l.printf)(c"Mod_Q3BSP_LoadFaces: surface %d (texture %s) has no vertices, ignoring\n".as_ptr(), id, texture_name(out.texture));
            if out.num_triangles == 0 {
                (l.printf)(c"Mod_Q3BSP_LoadFaces: surface %d (texture %s) has no triangles, ignoring\n".as_ptr(), id, texture_name(out.texture));
            }
        } else if out.num_triangles == 0 {
            // (x of the first three vertices of the surface, 0 for those past the end of the mesh)
            let near = |k: usize| vertices.get(out.num_firstvertex as usize * 3 + k * 3).copied().unwrap_or(0.0) as f64;
            (l.printf)(
                c"Mod_Q3BSP_LoadFaces: surface %d (texture %s, near %f %f %f) has no triangles, ignoring\n".as_ptr(),
                id, texture_name(out.texture), near(0), near(1), near(2),
            );
        }
        if out.texture.is_null() {
            out.texture = (*model).data_textures;
        }
    }

    // for per pixel lighting
    let (num_vertices, num_triangles) = ((*mesh).num_vertices, (*mesh).num_triangles);
    if num_vertices == 0 {
        // empty faces can still ask for triangles, which nothing may look at now (the C crashes)
        surfaces.iter_mut().for_each(|s| s.num_triangles = 0);
    } else {
        xrs_mod_buildtexturevectorsfromnormals(
            0, num_vertices, num_triangles, target.vertex3f, target.texcoord2f, target.normal3f, (*mesh).data_element3i,
            (*mesh).data_svector3f, (*mesh).data_tvector3f, l.areaweighting != 0,
        );
    }

    // generate ushort elements array if possible
    let elements = slice((*mesh).data_element3i, num_triangles * 3);
    for (s, &e) in slice_mut((*mesh).data_element3s, num_triangles * 3).iter_mut().zip(elements) {
        *s = e as u16;
    }

    // free the no longer needed vertex and triangle data
    (*q3).num_vertices = 0;
    l.free((*q3).data_vertex3f);
    (*q3).data_vertex3f = null_mut();
    (*q3).data_normal3f = null_mut();
    (*q3).data_texcoordtexture2f = null_mut();
    (*q3).data_texcoordlightmap2f = null_mut();
    (*q3).data_color4f = null_mut();
    (*q3).num_triangles = 0;
    l.free((*q3).data_element3i);
    (*q3).data_element3i = null_mut();
    Ok(())
}
