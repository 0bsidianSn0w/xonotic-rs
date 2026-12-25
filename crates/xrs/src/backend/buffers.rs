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

//! Buffer objects: vertices, indices and uniforms, uploaded once or streamed, and those that stay mapped.

use core::ffi::{c_char, c_int, c_uint, c_void};
use core::ptr::null_mut;

use super::gl::*;
use crate::glstate::{xrs_gl_forgetbuffer, GlState};
use crate::sys::r_meshbuffer_t;
use crate::vmstr::bytes;

/// indices into `r_refdef.stats`: number and bytes of uploads
const STAT_INDEXBUFFERUPLOAD: usize = 38;
const STAT_VERTEXBUFFERUPLOAD: usize = 40;

/// r_bufferdata_type_t
const KINDS: usize = 4;

impl GlState {
    #[inline(always)]
    pub(super) unsafe fn bind_elements(&mut self, bufferobject: c_int) {
        if self.elementbufferobject != bufferobject {
            self.elementbufferobject = bufferobject;
            (self.bind_buffer)(GL_ELEMENT_ARRAY_BUFFER, bufferobject as u32);
        }
    }

    unsafe fn bind_uniforms(&mut self, bufferobject: c_int) {
        if self.raster.uniformbufferobject != bufferobject {
            self.raster.uniformbufferobject = bufferobject;
            (self.bind_buffer)(GL_UNIFORM_BUFFER, bufferobject as u32);
        }
    }

    /// Binds a buffer to the target for its kind of data, which is returned.
    unsafe fn bind_for_upload(&mut self, b: &r_meshbuffer_t) -> u32 {
        if b.isuniformbuffer {
            self.bind_uniforms(b.bufferobject);
            GL_UNIFORM_BUFFER
        } else if b.isindexbuffer {
            self.bind_elements(b.bufferobject);
            GL_ELEMENT_ARRAY_BUFFER
        } else {
            self.bind_vertices(b.bufferobject);
            GL_ARRAY_BUFFER
        }
    }
}

/// what a buffer is for
#[derive(Clone, Copy)]
struct Usage {
    index: bool,
    uniform: bool,
    dynamic: bool,
    index16: bool,
}

unsafe fn new_record(gl: *mut GlState, size: usize, name: *const c_char, usage: Usage) -> *mut r_meshbuffer_t {
    let env = &*(*gl).env;
    let b = (env.alloc_buffer)();
    b.write_bytes(0, 1);
    (*b).size = size;
    (*b).isindexbuffer = usage.index;
    (*b).isuniformbuffer = usage.uniform;
    (*b).isdynamic = usage.dynamic;
    (*b).isindex16 = usage.index16;
    // (at the end there is a 0 already)
    let name = bytes(name);
    let len = name.len().min((*b).name.len() - 1);
    core::ptr::copy_nonoverlapping(name.as_ptr(), &raw mut (*b).name as *mut u8, len);
    b
}

/// R_Mesh_CreateMeshBuffer
///
/// # Safety
/// The backend is started; `data` is NULL or holds `size` bytes.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_gl_createbuffer(gl: *mut GlState, data: *const c_void, size: usize, name: *const c_char, index: bool, uniform: bool, dynamic: bool, index16: bool) -> *mut r_meshbuffer_t {
    let b = new_record(gl, size, name, Usage { index, uniform, dynamic, index16 });
    xrs_gl_updatebuffer(gl, b, data, size, false, 0);
    b
}

/// R_Mesh_CreateStreamBuffer: a buffer with immutable storage, mapped for writing once for its whole life
/// (GL_ARB_buffer_storage). Writes through `mapped` are seen by commands issued after them; the caller must not
/// overwrite data the GPU may still read (see rmain/stream.rs). NULL when the driver can't.
///
/// # Safety
/// The backend is started, and the driver has GL_ARB_buffer_storage.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_createstream(gl: *mut GlState, size: usize, name: *const c_char, index: bool, uniform: bool, index16: bool) -> *mut r_meshbuffer_t {
    const FLAGS: u32 = GL_MAP_WRITE_BIT | GL_MAP_PERSISTENT_BIT | GL_MAP_COHERENT_BIT;
    let (Some(storage), Some(map)) = ((*gl).fns.buffer_storage, (*gl).fns.map_buffer_range) else { return null_mut() };
    let b = new_record(gl, size, name, Usage { index, uniform, dynamic: true, index16 });
    let g = &mut *gl;
    (g.fns.gen_buffers)(1, &raw mut (*b).bufferobject as *mut c_uint);
    let target = g.bind_for_upload(&*b);
    storage(target, size as isize, core::ptr::null(), FLAGS);
    if (g.fns.get_error)() == 0 {
        (*b).mapped = map(target, 0, size as isize, FLAGS);
    }
    if uniform {
        g.bind_uniforms(0);
    }
    if (*b).mapped.is_null() {
        while (g.fns.get_error)() != 0 {}
        xrs_gl_destroybuffer(gl, b);
        return null_mut();
    }
    b
}

/// R_Mesh_UpdateMeshBuffer: all of a buffer, which may get another size, or with `subdata` a part of it.
///
/// # Safety
/// The backend is started; `buffer` is one of its buffers, `data` is NULL or holds `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_updatebuffer(gl: *mut GlState, buffer: *mut r_meshbuffer_t, data: *const c_void, size: usize, subdata: bool, offset: usize) {
    let (gl, b) = (&mut *gl, &mut *buffer);
    let stat = gl.stats.add(if b.isindexbuffer { STAT_INDEXBUFFERUPLOAD } else { STAT_VERTEXBUFFERUPLOAD });
    *stat = (*stat).wrapping_add(1);
    *stat.add(1) = (*stat.add(1)).wrapping_add(size as c_int);
    if b.bufferobject == 0 {
        (gl.fns.gen_buffers)(1, &raw mut b.bufferobject as *mut c_uint);
    }
    let target = gl.bind_for_upload(b);
    if subdata {
        (gl.fns.buffer_sub_data)(target, offset as isize, size as isize, data);
    } else {
        b.size = size;
        (gl.fns.buffer_data)(target, size as isize, data, if b.isdynamic { GL_STREAM_DRAW } else { GL_STATIC_DRAW });
    }
    if b.isuniformbuffer {
        gl.bind_uniforms(0);
    }
}

/// R_Mesh_DestroyMeshBuffer
///
/// # Safety
/// The backend is started; `buffer` is one of its buffers, and gone afterwards.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_destroybuffer(gl: *mut GlState, buffer: *mut r_meshbuffer_t) {
    let name = (*buffer).bufferobject;
    let g = &mut *gl;
    // GL clears the binding if we delete something bound
    for bound in [&mut g.vertexbufferobject, &mut g.elementbufferobject, &mut g.raster.uniformbufferobject] {
        if *bound == name {
            *bound = 0;
        }
    }
    // and the arrays in it (the C goes on as if they were still set if the next buffer gets the same name)
    xrs_gl_forgetbuffer(gl, name);
    ((*gl).fns.delete_buffers)(1, &raw const (*buffer).bufferobject as *const c_uint);
    ((*(*gl).env).free_buffer)(buffer);
}

/// GL_Mesh_ListVBOs
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_listbuffers(gl: *const GlState, printeach: bool) {
    let env = &*(*gl).env;
    let mut count = [0usize; KINDS];
    let mut bytes = [0usize; KINDS];
    for i in 0..(env.buffer_range)() {
        let Some(b) = (env.buffer_at)(i).as_ref() else { continue };
        let (kind, kindname) = match (b.isuniformbuffer, b.isindexbuffer, b.isindex16) {
            (true, ..) => (3, c"uniform"),
            (false, true, true) => (1, c"index16"),
            (false, true, false) => (2, c"index32"),
            _ => (0, c"vertex"),
        };
        count[kind] += 1;
        bytes[kind] += b.size;
        if printeach {
            let dynamic = if b.isdynamic { c"dynamic" } else { c"static" };
            (env.printf)(c"buffer #%i %s = %i bytes (%s %s)\n".as_ptr(), i as c_int, b.name.as_ptr(), b.size as c_int, dynamic.as_ptr(), kindname.as_ptr());
        }
    }
    // (that is no megabyte, but it's what the C prints)
    let mb = |b: c_int| b as f64 / 10248576.0;
    let (c, b) = (count.map(|c| c as c_int), bytes.map(|b| b as c_int));
    let sum = |v: [c_int; KINDS]| v.into_iter().fold(0, c_int::wrapping_add);
    let (allcount, allbytes) = (sum(c), sum(b));
    (env.printf)(
        c"%i 16bit indexbuffers totalling %i bytes (%.3f MB)\n%i 32bit indexbuffers totalling %i bytes (%.3f MB)\n%i vertexbuffers totalling %i bytes (%.3f MB)\n%i uniformbuffers totalling %i bytes (%.3f MB)\ncombined %i buffers totalling %i bytes (%.3fMB)\n".as_ptr(),
        c[1], b[1], mb(b[1]), c[2], b[2], mb(b[2]), c[0], b[0], mb(b[0]), c[3], b[3], mb(b[3]), allcount, allbytes, mb(allbytes),
    );
}
