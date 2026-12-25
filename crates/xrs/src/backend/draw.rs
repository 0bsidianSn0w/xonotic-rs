// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_backend.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The draw call.

use core::ffi::{c_int, c_void};

use super::gl::*;
use crate::glstate::{xrs_gl_badelement3i, xrs_gl_badelement3s, GlState};
use crate::sys::r_meshbuffer_t;

/// indices into `r_refdef.stats`: draws, vertices, elements
const STAT_DRAWS: usize = 15;
/// R_BUFFERDATA_INDEX16 and R_BUFFERDATA_INDEX32
const BUFFERDATA_INDEX16: c_int = 1;
const BUFFERDATA_INDEX32: c_int = 2;

/// a range of indices in memory, in a buffer, or both
struct Elements<T> {
    data: *const T,
    buffer: *const r_meshbuffer_t,
    offset: c_int,
}

impl<T> Elements<T> {
    /// skips the first `n`
    #[inline(always)]
    fn skip(&mut self, n: c_int) {
        if !self.data.is_null() {
            self.data = self.data.wrapping_offset(n as isize);
        }
        if !self.buffer.is_null() {
            self.offset = self.offset.wrapping_add(n.wrapping_mul(size_of::<T>() as c_int));
        }
    }

    /// puts them in a stream buffer if they are only in memory
    #[inline(always)]
    unsafe fn upload(&mut self, gl: *mut GlState, n: c_int, kind: c_int) {
        if self.buffer.is_null() {
            self.buffer = ((*gl).store)(n as u32 as usize * size_of::<T>(), self.data as *const c_void, kind, &mut self.offset);
        }
    }

    #[inline(always)]
    unsafe fn bufferobject(&self) -> c_int {
        if self.buffer.is_null() { 0 } else { (*self.buffer).bufferobject }
    }
}

/// R_Mesh_Draw: draws triangles with the vertices of the active arrays. There are 16 bit indices, 32 bit ones or
/// both (then the short ones are used), or none (the vertices are drawn in order). `visible` is false if
/// r_render says that only the statistics count.
///
/// # Safety
/// The backend is started, at least 1 triangle; the indices that are not NULL hold all triangles up to the last one
/// drawn, and buffers have them at the offsets.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_gl_draw(
    gl: *mut GlState, firstvertex: c_int, numvertices: c_int, firsttriangle: c_int, numtriangles: c_int, element3i: *const c_int, buffer3i: *const r_meshbuffer_t, offset3i: c_int,
    element3s: *const u16, buffer3s: *const r_meshbuffer_t, offset3s: c_int, visible: bool, paranoid: bool,
) {
    let mut long = Elements { data: element3i, buffer: buffer3i, offset: offset3i };
    let mut short = Elements { data: element3s, buffer: buffer3s, offset: offset3s };
    let numelements = numtriangles.wrapping_mul(3);
    let first = firsttriangle.wrapping_mul(3);
    long.skip(first);
    short.skip(first);
    // (storing changes the state, so there is no reference to it yet)
    if !short.data.is_null() {
        short.upload(gl, numelements, BUFFERDATA_INDEX16);
    } else if !long.data.is_null() {
        long.upload(gl, numelements, BUFFERDATA_INDEX32);
    }

    let gl = &mut *gl;
    let stats = &mut *(gl.stats.add(STAT_DRAWS) as *mut [c_int; 3]);
    stats[0] = stats[0].wrapping_add(1);
    stats[1] = stats[1].wrapping_add(numvertices);
    stats[2] = stats[2].wrapping_add(numelements);

    if paranoid && !valid(gl, &long, &short, numelements, firstvertex, numvertices) || !visible {
        return;
    }
    let (bufferobject, gltype, offset) = match short.bufferobject() {
        0 => (long.bufferobject(), GL_UNSIGNED_INT, long.offset),
        b => (b, GL_UNSIGNED_SHORT, short.offset),
    };
    if bufferobject != 0 {
        gl.bind_elements(bufferobject);
        (gl.draw_elements)(GL_TRIANGLES, numelements, gltype, offset as isize as *const c_void);
    } else {
        (gl.fns.draw_arrays)(GL_TRIANGLES, firstvertex, numvertices);
    }
}

/// gl_paranoid: whether all indices are of vertices of the mesh; says so if not
#[cold]
#[inline(never)]
unsafe fn valid(gl: &GlState, long: &Elements<c_int>, short: &Elements<u16>, numelements: c_int, firstvertex: c_int, numvertices: c_int) -> bool {
    let end = firstvertex.wrapping_add(numvertices);
    if !long.data.is_null() {
        let bad = xrs_gl_badelement3i(long.data, numelements, firstvertex, numvertices);
        if bad >= 0 {
            ((*gl.env).printf)(c"^3R_Mesh_Draw: invalid vertex index %i (outside range %i - %i) in element3i array\n".as_ptr(), *long.data.add(bad as usize), firstvertex, end);
            return false;
        }
    }
    if !short.data.is_null() {
        let bad = xrs_gl_badelement3s(short.data, numelements, firstvertex, numvertices);
        if bad >= 0 {
            ((*gl.env).printf)(c"^3R_Mesh_Draw: invalid vertex index %i (outside range %i - %i) in element3s array\n".as_ptr(), *short.data.add(bad as usize) as c_int, firstvertex, end);
            return false;
        }
    }
    true
}
