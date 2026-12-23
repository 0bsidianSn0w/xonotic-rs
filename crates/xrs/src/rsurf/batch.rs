// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! `RSurf_PrepareVerticesForBatch`: decides how a batch of surfaces is drawn.
//!
//! Nearly always the model's own arrays and GL buffers can be used and only pointers are set; if the surfaces are
//! not neighbours, they are drawn one by one (multidraw) or their triangles are copied together. Only shaders that
//! change vertices on the CPU (and a few callers) get their vertices copied. That part is kept out of the function
//! for the ordinary cases.

use super::deform::{self, deforms};
use super::simd::copy_indices;
use super::state::*;
use super::{light, skeletal, texcoord, wave};
use crate::sys::msurface_t;
use core::ffi::c_int;
use core::mem::MaybeUninit;
use core::ptr::{addr_of, addr_of_mut, copy_nonoverlapping, null, null_mut, write_bytes};

/// what a batch adds to its statistics
#[derive(Clone, Copy)]
struct Counts {
    surfaces: c_int,
    vertices: c_int,
    triangles: c_int,
}

impl Counts {
    /// adds the batch to the group of four statistics from `group` on
    #[inline(always)]
    unsafe fn add(self, env: &Env, group: usize) {
        let s = env.stats.add(group);
        *s = (*s).wrapping_add(1);
        *s.add(1) = (*s.add(1)).wrapping_add(self.surfaces);
        *s.add(2) = (*s.add(2)).wrapping_add(self.vertices);
        *s.add(3) = (*s.add(3)).wrapping_add(self.triangles);
    }
}

/// Points `rsurface.batch*` at vertices and triangles for the surfaces, with everything in `batchneed` and all that
/// the current texture's shader wants done to them.
///
/// # Safety
/// `rs` is the engine's `rsurface` (or laid out like it) with a texture and model arrays set, `list` has `numsurfaces`
/// surfaces of that model, and the addresses in `env` are valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_rsurf_prepare(rs: *mut RSurface, env: *const Env, mut batchneed: c_int, numsurfaces: c_int, list: *const *const msurface_t) {
    if numsurfaces <= 0 {
        return;
    }
    let (rs, env) = (&mut *rs, &*env);
    let surfaces = core::slice::from_raw_parts(list, numsurfaces as usize);
    // find vertex range of this surface batch
    let first = surfaces[0];
    let mut gaps = false;
    let mut firstvertex = (*first).num_firstvertex;
    let mut endvertex = firstvertex;
    let mut counts = Counts { surfaces: numsurfaces, vertices: 0, triangles: 0 };
    for (i, &surface) in surfaces.iter().enumerate() {
        gaps |= surface != first.wrapping_add(i);
        let surface = &*surface;
        firstvertex = firstvertex.min(surface.num_firstvertex);
        endvertex = endvertex.max(surface.num_firstvertex + surface.num_vertices);
        counts.vertices += surface.num_vertices;
        counts.triangles += surface.num_triangles;
    }
    let stats = env.stats;
    // from the second on these are withgaps, surfaces, vertices and triangles
    *stats = (*stats).wrapping_add(1);
    *stats.add(1) = (*stats.add(1)).wrapping_add(gaps as c_int);
    *stats.add(2) = (*stats.add(2)).wrapping_add(counts.surfaces);
    *stats.add(3) = (*stats.add(3)).wrapping_add(counts.vertices);
    *stats.add(4) = (*stats.add(4)).wrapping_add(counts.triangles);

    // we now know the vertex range used, and if there are any gaps in it
    rs.batchfirstvertex = firstvertex;
    rs.batchnumvertices = endvertex - firstvertex;
    rs.batchfirsttriangle = (*first).num_firsttriangle;
    rs.batchnumtriangles = counts.triangles;

    // check if any dynamic vertex processing must occur
    //
    // we must use vertexbuffers for rendering, we can upload vertex buffers
    // easily enough but if the basevertex is non-zero it becomes more
    // difficult, so force dynamicvertex path in that case - it's suboptimal
    // but the most optimal case is to have the geometry sources provide their
    // own anyway.
    let mut dynamic = rs.model.vertex3f.buffer.is_null() && firstvertex != 0;
    // only the first reason is counted
    let mut because = |reason: usize| {
        if !dynamic {
            counts.add(env, reason);
        }
        dynamic = true;
    };

    // a cvar to force the dynamic vertex path to be taken, for debugging
    if *env.debugdynamicvertexpath != 0 {
        because(stat::CVAR);
    }
    // if there is a chance of animated vertex colors, it's a dynamic batch
    let lightstyles = batchneed & NEED_VERTEXCOLOR != 0 && !(*first).lightmapinfo.is_null();
    if lightstyles {
        because(stat::LIGHTMAPVERTEX);
    }

    let mut index = 0;
    while let Some((kind, d)) = deforms(rs, env, index) {
        index += 1;
        match kind {
            deform::AUTOSPRITE => {
                because(stat::AUTOSPRITE);
                batchneed |= NEED_VERTEX | NEED_NORMAL | NEED_VECTOR | NEED_TEXCOORD;
            }
            deform::AUTOSPRITE2 => {
                because(stat::AUTOSPRITE2);
                batchneed |= NEED_VERTEX | NEED_TEXCOORD;
            }
            deform::NORMAL => {
                because(stat::NORMAL);
                batchneed |= NEED_VERTEX | NEED_NORMAL | NEED_TEXCOORD;
            }
            // if wavefunc is a nop, ignore this transform
            deform::WAVE if wave::test(rs, (*d).wavefunc, &(*d).waveparms) => {
                because(stat::WAVE);
                batchneed |= NEED_VERTEX | NEED_NORMAL | NEED_TEXCOORD;
            }
            deform::BULGE => {
                because(stat::BULGE);
                batchneed |= NEED_VERTEX | NEED_NORMAL | NEED_TEXCOORD;
            }
            deform::MOVE if wave::test(rs, (*d).wavefunc, &(*d).waveparms) => {
                because(stat::MOVE);
                batchneed |= NEED_VERTEX;
            }
            _ => {}
        }
    }
    let pass = (*rs.texture).materialshaderpass;
    if !pass.is_null() {
        match texcoord::tcgen(pass) {
            texcoord::LIGHTMAP => {
                because(stat::TCGEN_LIGHTMAP);
                batchneed |= NEED_LIGHTMAP;
            }
            texcoord::VECTOR => {
                because(stat::TCGEN_VECTOR);
                batchneed |= NEED_VERTEX;
            }
            texcoord::ENVIRONMENT => {
                because(stat::TCGEN_ENVIRONMENT);
                batchneed |= NEED_VERTEX | NEED_NORMAL;
            }
            _ => {}
        }
        if texcoord::first_tcmod(pass) == texcoord::TURBULENT {
            because(stat::TURBULENT);
            batchneed |= NEED_VERTEX | NEED_TEXCOORD;
        }
    }

    // the caller can specify NEED_NOGAPS to force a batch with
    // firstvertex = 0 and endvertex = numvertices (no gaps, no firstvertex),
    // we ensure this by treating the vertex batch as dynamic...
    if batchneed & NEED_ALWAYSCOPY != 0 || (batchneed & NEED_NOGAPS != 0 && (gaps || firstvertex > 0)) {
        because(stat::NOGAPS);
    }

    rs.batchmultidraw = false;
    rs.batchmultidrawnumsurfaces = 0;
    rs.batchmultidrawsurfacelist = null();

    // if any dynamic vertex processing has to occur in software, we copy the
    // entire surface list together before processing to rebase the vertices
    // to start at 0 (otherwise we waste a lot of room in a vertex buffer).
    //
    // if any gaps exist and we do not have a static vertex buffer, we have to
    // copy the surface list together to avoid wasting upload bandwidth on the
    // vertices in the gaps.
    //
    // if gaps exist and we have a static vertex buffer, we can choose whether
    // to combine the index buffer ranges into one dynamic index buffer or
    // simply issue multiple glDrawElements calls (NEED_ALLOWMULTIDRAW).
    //
    // in many cases the batch is reduced to one draw call.
    if dynamic {
        counts.add(env, stat::DYNAMIC);
        copy_batch(rs, env, batchneed, surfaces, counts, lightstyles);
        return;
    }

    // static vertex data, just set pointers...
    rs.batchgeneratedvertex = false;
    Arrays::copy_to(addr_of!(rs.model), addr_of_mut!(rs.batch));
    rs.batch.skeletalnumtransforms.write(rs.entityskeletalnumtransforms);
    rs.batchskeletaltransform3x4 = rs.entityskeletaltransform3x4;
    rs.batchskeletaltransform3x4buffer = rs.entityskeletaltransform3x4buffer;
    rs.batchskeletaltransform3x4offset = rs.entityskeletaltransform3x4offset;
    rs.batchskeletaltransform3x4size = rs.entityskeletaltransform3x4size;
    if !gaps {
        counts.add(env, stat::FAST);
        return;
    }

    // if there are gaps, we want to build a combined index buffer,
    // otherwise use the original static buffer with an appropriate offset
    counts.add(env, stat::COPYTRIANGLES);
    if batchneed & NEED_ALLOWMULTIDRAW != 0 && *env.multidraw != 0 && counts.triangles >= *env.multidraw_mintriangles {
        rs.batchmultidraw = true;
        rs.batchmultidrawnumsurfaces = numsurfaces;
        rs.batchmultidrawsurfacelist = list;
        return;
    }
    // build a new triangle elements array for this batch
    let total = counts.triangles as usize;
    rs.batch.element3i = Buf { data: env.alloc(total * 3), buffer: null(), offset: 0 };
    // make a 16bit (unsigned short) index array if possible
    rs.batch.element3s_data = if endvertex <= 65536 { env.alloc(total * 3) } else { null_mut() };
    rs.batch.element3s_buffer = null();
    rs.batch.element3s_offset = 0;
    rs.batchfirsttriangle = 0;
    copy_elements(rs, surfaces, false);
}

/// Calls `f(first vertex, vertices, first triangle, triangles)` for the surfaces, once for those that follow each
/// other in the model's arrays.
#[inline(always)]
unsafe fn for_runs(surfaces: &[*const msurface_t], mut f: impl FnMut(c_int, usize, c_int, usize)) {
    let mut i = 0;
    while i < surfaces.len() {
        let s = &*surfaces[i];
        let (firstvertex, firsttriangle) = (s.num_firstvertex, s.num_firsttriangle);
        let (mut vertices, mut triangles) = (s.num_vertices, s.num_triangles);
        i += 1;
        while i < surfaces.len() {
            let s = &*surfaces[i];
            if s.num_firstvertex != firstvertex + vertices || s.num_firsttriangle != firsttriangle + triangles {
                break;
            }
            vertices += s.num_vertices;
            triangles += s.num_triangles;
            i += 1;
        }
        f(firstvertex, vertices.max(0) as usize, firsttriangle, triangles.max(0) as usize);
    }
}

/// Copies the surfaces' triangles together as 32-bit and (if there is an array for them) 16-bit indices. With
/// `rebase` they refer to vertices that were copied together the same way.
unsafe fn copy_elements(rs: &mut RSurface, surfaces: &[*const msurface_t], rebase: bool) {
    let (mut out3i, mut out3s) = (rs.batch.element3i.data, rs.batch.element3s_data);
    let model = rs.model.element3i.data;
    let mut numvertices = 0;
    for_runs(surfaces, |firstvertex, vertices, firsttriangle, triangles| {
        let adjust = if rebase { numvertices - firstvertex } else { 0 };
        numvertices += vertices as c_int;
        let count = triangles * 3;
        if count == 0 {
            return;
        }
        copy_indices(model.offset(firsttriangle as isize * 3), count, adjust, out3i, out3s);
        out3i = out3i.add(count);
        if !out3s.is_null() {
            out3s = out3s.add(count);
        }
    });
}

/// Something needs software processing: copies all surfaces together into new arrays and does it. We also apply any
/// skeletal animation here that would have been done in the vertex shader, because most of the dynamic vertex
/// animation cases need actual vertex positions and normals.
#[inline(never)]
unsafe fn copy_batch(rs: &mut RSurface, env: &Env, mut batchneed: c_int, surfaces: &[*const msurface_t], counts: Counts, lightstyles: bool) {
    let vertices = counts.vertices as usize;
    let triangles = counts.triangles as usize;
    let transforms = rs.entityskeletaltransform3x4;
    let skeletal = !transforms.is_null();
    // if we're going to have to apply the skeletal transform manually, we need to batch the skeletal data
    if skeletal {
        batchneed |= NEED_SKELETAL;
    }

    rs.batchgeneratedvertex = true;
    rs.batch = Arrays::EMPTY;
    rs.batch.skeletalnumtransforms.write(if skeletal { 0 } else { rs.entityskeletalnumtransforms });
    // applied below
    rs.batchskeletaltransform3x4 = null_mut();
    rs.batchskeletaltransform3x4buffer = null();
    rs.batchskeletaltransform3x4offset = 0;
    rs.batchskeletaltransform3x4size = 0;

    let (m, b) = (&rs.model, &mut rs.batch);
    // both or neither, as the C
    let modeltvector3f = if m.svector3f.data.is_null() { null_mut() } else { m.tvector3f.data };
    // one allocation for all of them, each aligned to 16 bytes as R_FrameData_Alloc does
    let bytes = |need: c_int, size: usize| if batchneed & need != 0 { (vertices * size + 15) & !15 } else { 0 };
    let index_bytes = (triangles * 12 + 15) & !15;
    // a 16bit index array as well if possible
    // (in general, dynamic batches fit)
    let short = counts.vertices <= 65536;
    let mut memory: *mut u8 = env.alloc(
        index_bytes + if short { triangles * 6 } else { 0 } + bytes(NEED_VERTEX, 12) + bytes(NEED_NORMAL, 12) + 2 * bytes(NEED_VECTOR, 12)
            + bytes(NEED_VERTEXCOLOR, 16) + bytes(NEED_TEXCOORD, 8) + bytes(NEED_LIGHTMAP, 8) + 2 * bytes(NEED_SKELETAL, 4),
    );
    b.element3i.data = memory as *mut c_int;
    memory = memory.add(index_bytes);

    let mut arrays = [const { MaybeUninit::<VertexArray>::uninit() }; 9];
    let mut count = 0;
    // we'll only be setting up certain arrays as needed
    let mut new = |need: c_int, from: *const u8, size: usize| -> *mut u8 {
        if batchneed & need == 0 {
            return null_mut();
        }
        let to = memory;
        memory = memory.add(bytes(need, size));
        if from.is_null() {
            write_bytes(to, 0, vertices * size);
        } else if !(lightstyles && need == NEED_VERTEXCOLOR) {
            // (with lightstyles they are computed below)
            arrays[count].write(VertexArray { from, to, size });
            count += 1;
        }
        to
    };
    b.vertex3f.data = new(NEED_VERTEX, m.vertex3f.data as _, 12) as _;
    b.normal3f.data = new(NEED_NORMAL, m.normal3f.data as _, 12) as _;
    b.svector3f.data = new(NEED_VECTOR, m.svector3f.data as _, 12) as _;
    b.tvector3f.data = new(NEED_VECTOR, modeltvector3f as _, 12) as _;
    b.lightmapcolor4f.data = new(NEED_VERTEXCOLOR, m.lightmapcolor4f.data as _, 16) as _;
    b.texcoordtexture2f.data = new(NEED_TEXCOORD, m.texcoordtexture2f.data as _, 8) as _;
    b.texcoordlightmap2f.data = new(NEED_LIGHTMAP, m.texcoordlightmap2f.data as _, 8) as _;
    if batchneed & NEED_SKELETAL != 0 {
        b.skeletalindex4ub.data = new(NEED_SKELETAL, m.skeletalindex4ub.data, 4);
        // both or neither, as the C
        let weights = if m.skeletalindex4ub.data.is_null() { null_mut() } else { m.skeletalweight4ub.data };
        b.skeletalweight4ub.data = new(NEED_SKELETAL, weights, 4);
        if weights.is_null() {
            core::slice::from_raw_parts_mut(b.skeletalweight4ub.data as *mut [u8; 4], vertices).fill([255, 0, 0, 0]);
        }
    }
    b.element3s_data = if short { memory as *mut u16 } else { null_mut() };

    // Safety: these were written above
    let arrays = core::slice::from_raw_parts(arrays.as_ptr() as *const VertexArray, count);
    let mut done = 0;
    for_runs(surfaces, |firstvertex, vertices, _, _| {
        for a in arrays {
            copy_bytes(a.from.offset(firstvertex as isize * a.size as isize), a.to.add(done * a.size), vertices * a.size);
        }
        done += vertices;
    });
    copy_elements(rs, surfaces, true);

    // since we've copied everything, the batch now starts at 0
    rs.batchfirstvertex = 0;
    rs.batchnumvertices = counts.vertices;
    rs.batchfirsttriangle = 0;
    rs.batchnumtriangles = counts.triangles;

    // apply skeletal animation that would have been done in the vertex shader
    if skeletal {
        counts.add(env, stat::DYNAMICSKELETAL);
        let b = &rs.batch;
        skeletal::animate(transforms, b.skeletalindex4ub.data, b.skeletalweight4ub.data, vertices, b.vertex3f.data, b.normal3f.data, b.svector3f.data, b.tvector3f.data);
    }

    // q1bsp surfaces rendered in vertex color mode have to have colors
    // calculated based on lightstyles
    if lightstyles {
        // (the C first copies the model's colors, then puts these into another new array)
        light::lightmap_colors(env, rs.modellightmapoffsets, surfaces, rs.batch.lightmapcolor4f.data);
    }

    deform::apply(rs, env, batchneed, vertices, triangles);
    let pass = (*rs.texture).materialshaderpass;
    if !rs.batch.texcoordtexture2f.data.is_null() && !pass.is_null() {
        // generate texcoords based on the chosen texcoord source
        texcoord::generate(rs, pass, vertices);
    }
}

/// a vertex array of the model and its copy, `size` bytes per vertex
#[derive(Clone, Copy)]
struct VertexArray {
    from: *const u8,
    to: *mut u8,
    size: usize,
}

/// memcpy without a call for the few vertices that most surfaces have
#[inline(always)]
unsafe fn copy_bytes(from: *const u8, to: *mut u8, bytes: usize) {
    if !(16..=160).contains(&bytes) {
        copy_nonoverlapping(from, to, bytes);
        return;
    }
    let mut i = 0;
    while i + 16 <= bytes {
        (to.add(i) as *mut [u8; 16]).write((from.add(i) as *const [u8; 16]).read());
        i += 16;
    }
    // the rest, overlapping what was copied already
    i = bytes - 16;
    (to.add(i) as *mut [u8; 16]).write((from.add(i) as *const [u8; 16]).read());
}
