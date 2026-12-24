// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c and engine/gl_backend.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The last step before a batch is drawn: its arrays go into buffers and become OpenGL's vertex arrays.

use super::buffers::xrs_rmain_bufferdata_store;
use super::env::Env;
use super::stream::kind;
use crate::glstate::{GlArray, GlState, COLOR, GL_FLOAT, POSITION, TEXCOORD0};
use crate::rsurf::state::Buf;
use crate::sys::{msurface_t, r_meshbuffer_t};
use core::ffi::{c_int, c_void};
use core::ptr::addr_of_mut;

const GL_UNSIGNED_BYTE: c_int = 0x1401;
/// the engine's flag in a type: whole numbers, not fractions of 255
const UNNORMALIZED: c_int = 1 << 31;

/// Puts an array in a buffer if it is only in memory.
#[inline(always)]
unsafe fn store<T>(env: &Env, a: *mut Buf<T>, count: c_int, size: usize, what: usize) {
    if !(*a).data.is_null() && (*a).buffer.is_null() {
        (*a).buffer = xrs_rmain_bufferdata_store(env, (count as usize).wrapping_mul(size), (*a).data as *const c_void, what as c_int, addr_of_mut!((*a).offset));
    }
}

/// what OpenGL gets for an array
#[inline(always)]
unsafe fn location<T>(a: *const Buf<T>, components: c_int, gltype: c_int) -> GlArray {
    let bufferobject = if (*a).buffer.is_null() { 0 } else { (*(*a).buffer).bufferobject };
    let pointer = if bufferobject != 0 { (*a).offset as isize as *const c_void } else { (*a).data as *const c_void };
    let stride = if gltype == GL_FLOAT { components * 4 } else { components };
    GlArray { pointer, bufferobject, gltype, stride, components }
}

/// `R_Mesh_ColorPointer` and `R_Mesh_TexCoordPointer`: array `I` is on if there is data for it.
#[inline(always)]
unsafe fn attach<T, const I: usize>(gl: &mut GlState, a: *const Buf<T>, components: c_int, gltype: c_int) {
    let bit = 1 << I;
    if !(*a).data.is_null() {
        if gl.arraysenabled & bit == 0 {
            gl.arraysenabled |= bit;
            (gl.enable_vertex_attrib_array)(I as u32);
        }
        gl.set_array(I, location(a, components, gltype));
    } else {
        detach::<I>(gl);
    }
}

#[inline(always)]
unsafe fn detach<const I: usize>(gl: &mut GlState) {
    if gl.arraysenabled & 1 << I != 0 {
        gl.arraysenabled &= !(1 << I);
        (gl.disable_vertex_attrib_array)(I as u32);
        if I == COLOR {
            // when color array is on the current color gets trashed, set it again
            let c = gl.color4f;
            (gl.vertex_attrib_4f)(I as u32, c[0], c[1], c[2], c[3]);
        }
    }
}

/// `RSurf_UploadBuffersForBatch`: uploads generated vertices and indices and those of models that have no buffers, and
/// sets all vertex arrays.
///
/// # Safety
/// `env` as the engine sets it up, with a prepared batch.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_uploadbuffers(env: *const Env) {
    let env = &*env;
    let s = addr_of_mut!((*env.rsurface).s);
    let b = addr_of_mut!((*s).batch);
    let vertices = (*s).batchnumvertices;
    macro_rules! vertex_arrays {
        ($($name:ident: $size:literal;)*) => { $(store(env, addr_of_mut!((*b).$name), vertices, $size, kind::VERTEX);)* };
    }
    vertex_arrays! {
        vertex3f: 12;
        svector3f: 12;
        tvector3f: 12;
        normal3f: 12;
        lightmapcolor4f: 16;
        texcoordtexture2f: 8;
        texcoordlightmap2f: 8;
        skeletalindex4ub: 4;
        skeletalweight4ub: 4;
    }
    let triangles = (*s).batchnumtriangles as usize;
    if !(*b).element3s_data.is_null() && (*b).element3s_buffer.is_null() {
        (*b).element3s_buffer = xrs_rmain_bufferdata_store(env, triangles.wrapping_mul(6), (*b).element3s_data as *const c_void, kind::INDEX16 as c_int, addr_of_mut!((*b).element3s_offset));
    } else {
        store(env, addr_of_mut!((*b).element3i), (*s).batchnumtriangles, 12, kind::INDEX32);
    }

    // storing may bind buffers, so there is no reference to this before
    let gl = &mut **env.glstate;
    if *env.paranoid == 0 {
        gl.set_array(POSITION, location(&(*b).vertex3f, 3, GL_FLOAT));
    } else {
        // this one warns about arrays that are not in a buffer
        (env.vertexpointer)(3, GL_FLOAT, 12, (*b).vertex3f.data as *const c_void, (*b).vertex3f.buffer, (*b).vertex3f.offset as usize);
    }
    attach::<_, COLOR>(gl, &(*b).lightmapcolor4f, 4, GL_FLOAT);
    attach::<_, TEXCOORD0>(gl, &(*b).texcoordtexture2f, 2, GL_FLOAT);
    attach::<_, { TEXCOORD0 + 1 }>(gl, &(*b).svector3f, 3, GL_FLOAT);
    attach::<_, { TEXCOORD0 + 2 }>(gl, &(*b).tvector3f, 3, GL_FLOAT);
    attach::<_, { TEXCOORD0 + 3 }>(gl, &(*b).normal3f, 3, GL_FLOAT);
    attach::<_, { TEXCOORD0 + 4 }>(gl, &(*b).texcoordlightmap2f, 2, GL_FLOAT);
    detach::<{ TEXCOORD0 + 5 }>(gl);
    attach::<_, { TEXCOORD0 + 6 }>(gl, &(*b).skeletalindex4ub, 4, GL_UNSIGNED_BYTE | UNNORMALIZED);
    attach::<_, { TEXCOORD0 + 7 }>(gl, &(*b).skeletalweight4ub, 4, GL_UNSIGNED_BYTE);
}

/// `RSurf_DrawBatch`
///
/// # Safety
/// `env` as the engine sets it up, with a prepared batch.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_drawbatch(env: *const Env) {
    let env = &*env;
    // (R_Mesh_Draw doesn't touch the batch, but may be anything in the tests)
    let s = &(*env.rsurface).s;
    // sometimes a zero triangle surface (usually a degenerate patch) makes it
    // through the pipeline, killing it earlier in the pipeline would have
    // per-surface overhead rather than per-batch overhead, so it's best to
    // reject it here, before it hits glDraw.
    if s.batchnumtriangles == 0 {
        return;
    }
    let (e3i, e3s): (_, (*const u16, *const r_meshbuffer_t, c_int)) = (s.batch.element3i, (s.batch.element3s_data, s.batch.element3s_buffer, s.batch.element3s_offset));
    let draw = |firstvertex, numvertices, firsttriangle, numtriangles| (env.draw)(firstvertex, numvertices, firsttriangle, numtriangles, e3i.data, e3i.buffer, e3i.offset, e3s.0, e3s.1, e3s.2);
    if !s.batchmultidraw {
        // there is only one consecutive run of index data (may have been combined)
        draw(s.batchfirstvertex, s.batchnumvertices, s.batchfirsttriangle, s.batchnumtriangles);
        return;
    }
    // issue multiple draws rather than copying index data
    let mut rest: &[*const msurface_t] = match s.batchmultidrawnumsurfaces {
        ..=0 => &[],
        n => core::slice::from_raw_parts(s.batchmultidrawsurfacelist, n as usize),
    };
    while let [first, ..] = *rest {
        // combine consecutive surfaces as one draw
        let mut n = 1;
        while n < rest.len() && rest[n] == first.wrapping_add(n) {
            n += 1;
        }
        let (first, last) = (&*first, &*rest[n - 1]);
        let vertices = last.num_firstvertex.wrapping_add(last.num_vertices).wrapping_sub(first.num_firstvertex);
        let triangles = last.num_firsttriangle.wrapping_add(last.num_triangles).wrapping_sub(first.num_firsttriangle);
        draw(first.num_firstvertex, vertices, first.num_firsttriangle, triangles);
        rest = &rest[n..];
    }
}

