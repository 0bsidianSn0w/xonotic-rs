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

//! Vertex arrays and texture bindings: what is set in GL, and the calls that change it.
//!
//! What is remembered of an array is what GL was given (buffer object and offset, or client pointer), not the
//! engine's buffer and pointer. So an array that differs only in ways GL never sees is not set again.

use core::ffi::{c_int, c_void};

use crate::backend::{GlEnv, GlFunctions, Raster};
use crate::sys::r_meshbuffer_s;

/// GLSLATTRIB_*: position, color, 8 texcoords
pub const NUM_ARRAYS: usize = 10;
pub(crate) const POSITION: usize = 0;
pub(crate) const COLOR: usize = 1;
pub(crate) const TEXCOORD0: usize = 2;
/// MAX_TEXTUREUNITS
pub const MAX_TEXTUREUNITS: usize = 32;

pub(crate) const GL_FLOAT: c_int = 0x1406;
const GL_ARRAY_BUFFER: u32 = 0x8892;
const GL_TEXTURE0: u32 = 0x84C0;
/// R_BUFFERDATA_VERTEX
const BUFFERDATA_VERTEX: c_int = 0;

/// `xrs_glarray_t`: the arguments of the last glVertexAttribPointer. All zero, which is not a valid array: unknown.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct GlArray {
    /// offset in the buffer object, or the client's pointer without one
    pub(crate) pointer: *const c_void,
    pub(crate) bufferobject: c_int,
    /// with the engine's flag 0x80000000 for unnormalized
    pub(crate) gltype: c_int,
    pub(crate) stride: c_int,
    pub(crate) components: c_int,
}

/// `xrs_gltexunit_t`: a unit has at most one texture bound, on the target of its type
#[repr(C)]
pub struct GlTexUnit {
    texture: *mut c_void,
    target: c_int,
    texnum: c_int,
}

/// The first part of `gl_state_t`: what every draw call looks at first, in cache lines from the start
#[repr(C)]
pub struct GlState {
    /// bit per enabled array
    pub(crate) arraysenabled: u32,
    pub(crate) vertexbufferobject: c_int,
    pub(crate) unit: u32,
    pub(crate) elementbufferobject: c_int,
    pub(crate) color4f: [f32; 4],
    // copies of the engine's qgl pointers, taken when the backend starts (after the context was made)
    pub(crate) bind_buffer: unsafe extern "system" fn(u32, u32),
    vertex_attrib_pointer: unsafe extern "system" fn(u32, c_int, u32, u8, c_int, *const c_void),
    pub(crate) enable_vertex_attrib_array: unsafe extern "system" fn(u32),
    pub(crate) disable_vertex_attrib_array: unsafe extern "system" fn(u32),
    pub(crate) vertex_attrib_4f: unsafe extern "system" fn(u32, f32, f32, f32, f32),
    active_texture: unsafe extern "system" fn(u32),
    pub(crate) bind_texture: unsafe extern "system" fn(u32, u32),
    /// R_BufferData_Store
    pub(crate) store: unsafe extern "C" fn(usize, *const c_void, c_int, *mut c_int) -> *mut r_meshbuffer_s,
    pub(crate) draw_elements: unsafe extern "system" fn(u32, c_int, u32, *const c_void),
    /// r_refdef.stats
    pub(crate) stats: *mut c_int,
    pub(crate) env: *const GlEnv,
    pad: usize,
    arrays: [GlArray; NUM_ARRAYS],
    pub(crate) units: [GlTexUnit; MAX_TEXTUREUNITS],
    pub(crate) raster: Raster,
    pub(crate) fns: GlFunctions,
}

const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(GlState, draw_elements) == 96 && offset_of!(GlState, arrays) == 128 && offset_of!(GlState, units) == 368);
    assert!(offset_of!(GlState, raster) == 880 && offset_of!(GlState, fns) == 1016);
};

impl GlState {
    #[inline(always)]
    pub(crate) unsafe fn bind_vertices(&mut self, bufferobject: c_int) {
        if self.vertexbufferobject != bufferobject {
            self.vertexbufferobject = bufferobject;
            (self.bind_buffer)(GL_ARRAY_BUFFER, bufferobject as u32);
        }
    }

    #[inline(always)]
    pub(crate) unsafe fn select_unit(&mut self, unit: u32) {
        if self.unit != unit {
            self.unit = unit;
            (self.active_texture)(GL_TEXTURE0.wrapping_add(unit));
        }
    }

    #[inline(always)]
    pub(crate) unsafe fn set_array(&mut self, i: usize, a: GlArray) {
        let old = &mut self.arrays[i];
        if *old == a {
            return;
        }
        *old = a;
        self.bind_vertices(a.bufferobject);
        let normalized = a.gltype >= 0;
        (self.vertex_attrib_pointer)(i as u32, a.components, a.gltype as u32 & 0x7fff_ffff, normalized as u8, a.stride, a.pointer);
    }

    /// Enables exactly the arrays in the mask.
    #[inline]
    unsafe fn enable_arrays(&mut self, wanted: u32) {
        let mut changed = self.arraysenabled ^ wanted;
        self.arraysenabled = wanted;
        while changed != 0 {
            let i = changed.trailing_zeros();
            changed &= changed - 1;
            if wanted >> i & 1 != 0 {
                (self.enable_vertex_attrib_array)(i);
            } else {
                (self.disable_vertex_attrib_array)(i);
                if i == COLOR as u32 {
                    // the array trashed the current color
                    let c = self.color4f;
                    (self.vertex_attrib_4f)(i, c[0], c[1], c[2], c[3]);
                }
            }
        }
    }
}

/// Puts a float array in a stream buffer.
#[inline(always)]
unsafe fn store(gl: *mut GlState, numvertices: c_int, components: c_int, data: *const f32) -> (*const c_void, c_int) {
    if data.is_null() {
        return (core::ptr::null(), 0);
    }
    let mut offset = 0;
    let size = (numvertices as usize).wrapping_mul(components as usize * 4);
    let buffer = ((*gl).store)(size, data as *const c_void, BUFFERDATA_VERTEX, &mut offset);
    location(data, buffer, offset)
}

/// Streams the float arrays that are not NULL, in this order, and makes them the enabled ones (with the position,
/// which always is). A macro, as LLVM doesn't unroll the loops this would need.
macro_rules! stream_arrays {
    ($gl:ident, $numvertices:ident, $($data:ident: $i:expr, $components:literal;)*) => {
        // storing may bind buffers, so do all of that before looking at the arrays (and before there is a reference
        // to the state, which it changes)
        let ($($data,)*) = ($(($data.is_null(), store($gl, $numvertices, $components, $data)),)*);
        let gl = &mut *$gl;
        let mut enabled = 1 << POSITION;
        $(
            let (absent, (pointer, bufferobject)) = $data;
            if !absent || $i == POSITION {
                enabled |= 1 << $i;
                gl.set_array($i, GlArray { pointer, bufferobject, gltype: GL_FLOAT, stride: $components * 4, components: $components });
            }
        )*
        if gl.arraysenabled != enabled {
            gl.enable_arrays(enabled);
        }
    };
}

/// The pointer and buffer object that GL gets for data that was put in a buffer (if there is one).
#[inline(always)]
unsafe fn location(data: *const f32, buffer: *const r_meshbuffer_s, offset: c_int) -> (*const c_void, c_int) {
    let bufferobject = if buffer.is_null() { 0 } else { (*buffer).bufferobject };
    (if bufferobject != 0 { offset as isize as *const c_void } else { data as *const c_void }, bufferobject)
}

/// The part of R_Mesh_VertexPointer, R_Mesh_ColorPointer and R_Mesh_TexCoordPointer behind the C's early return:
/// sets the array, which is known to have changed.
///
/// # Safety
/// The backend is started; `i` is below NUM_ARRAYS.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_setarray(gl: *mut GlState, i: u32, components: c_int, gltype: c_int, stride: c_int, bufferobject: c_int, pointer: *const c_void) {
    (*gl).set_array(i as usize, GlArray { pointer, bufferobject, gltype, stride, components });
}

/// R_Mesh_PrepareVertices_Vertex3f
///
/// # Safety
/// The backend is started; the arrays hold `numvertices` vertices.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_preparevertices_vertex3f(gl: *mut GlState, numvertices: c_int, vertex3f: *const f32, buffer: *const r_meshbuffer_s, bufferoffset: c_int) {
    let (mut buffer, mut offset) = (buffer, bufferoffset);
    if buffer.is_null() {
        buffer = ((*gl).store)((numvertices as usize).wrapping_mul(12), vertex3f as *const c_void, BUFFERDATA_VERTEX, &mut offset);
    }
    let gl = &mut *gl;
    let (pointer, bufferobject) = location(vertex3f, buffer, offset);
    gl.set_array(POSITION, GlArray { pointer, bufferobject, gltype: GL_FLOAT, stride: 12, components: 3 });
    gl.enable_arrays(1 << POSITION);
}

/// R_Mesh_PrepareVertices_Generic_Arrays
///
/// # Safety
/// The backend is started; the arrays that are not NULL hold `numvertices` vertices.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_preparevertices_generic(gl: *mut GlState, numvertices: c_int, vertex3f: *const f32, color4f: *const f32, texcoord2f: *const f32) {
    stream_arrays! { gl, numvertices,
        color4f: COLOR, 4;
        vertex3f: POSITION, 3;
        texcoord2f: TEXCOORD0, 2;
    }
}

/// R_Mesh_PrepareVertices_Mesh_Arrays
///
/// # Safety
/// The backend is started; the arrays that are not NULL hold `numvertices` vertices.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_gl_preparevertices_mesh(gl: *mut GlState, numvertices: c_int, vertex3f: *const f32, svector3f: *const f32, tvector3f: *const f32, normal3f: *const f32, color4f: *const f32, texcoordtexture2f: *const f32, texcoordlightmap2f: *const f32) {
    stream_arrays! { gl, numvertices,
        color4f: COLOR, 4;
        vertex3f: POSITION, 3;
        svector3f: TEXCOORD0 + 1, 3;
        tvector3f: TEXCOORD0 + 2, 3;
        normal3f: TEXCOORD0 + 3, 3;
        texcoordtexture2f: TEXCOORD0, 2;
        texcoordlightmap2f: TEXCOORD0 + 4, 2;
    }
}

/// A buffer object is about to be deleted: GL detaches the arrays that use it, so they have to be set again even if
/// a later buffer gets the same name.
///
/// # Safety
/// `gl` is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_forgetbuffer(gl: *mut GlState, bufferobject: c_int) {
    if bufferobject != 0 {
        for a in (*gl).arrays.iter_mut().filter(|a| a.bufferobject == bufferobject) {
            *a = GlArray { pointer: core::ptr::null(), bufferobject: 0, gltype: 0, stride: 0, components: 0 };
        }
    }
}

impl GlState {
    /// what is bound to the target of unit 0
    #[inline(always)]
    pub(crate) fn bound(&self, target: c_int) -> c_int {
        if self.units[0].target == target { self.units[0].texnum } else { 0 }
    }
}

/// R_Mesh_ClearBindingsForTexture: unbinds a texture from all units. This prevents accidental reuse of certain
/// textures whose bindings can linger far too long otherwise (e.g. bouncegrid which is a 3D texture) and confuse the
/// driver later.
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_unbindtexture(gl: *mut GlState, texnum: c_int) {
    for unit in 0..MAX_TEXTUREUNITS {
        let u = &(*gl).units[unit];
        if u.texnum == texnum && !u.texture.is_null() {
            if texnum != 0 {
                xrs_gl_texbind(gl, unit as u32, u.target, 0);
            }
            (*gl).units[unit].texture = core::ptr::null_mut();
        }
    }
}

/// GL_ActiveTexture
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_activetexture(gl: *mut GlState, unit: u32) {
    (*gl).select_unit(unit);
}

/// R_Mesh_TexBind behind the C's early return: binds a texture (0: none) to a unit, and unbinds what was there on
/// another target.
///
/// # Safety
/// The backend is started; `unit` is below MAX_TEXTUREUNITS.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_texbind(gl: *mut GlState, unit: u32, target: c_int, texnum: c_int) {
    let gl = &mut *gl;
    let u = &mut gl.units[unit as usize];
    let (oldtarget, oldtexnum) = (u.target, u.texnum);
    (u.target, u.texnum) = (target, texnum);
    let rebind = oldtarget != target && oldtexnum != 0;
    let bind = if oldtarget == target { oldtexnum != texnum } else { texnum != 0 };
    if !rebind && !bind {
        return;
    }
    gl.select_unit(unit);
    if rebind {
        (gl.bind_texture)(oldtarget as u32, 0);
    }
    if bind {
        (gl.bind_texture)(target as u32, texnum as u32);
    }
}

/// index of the first element outside first..first + num (wrapping, compared as int), or -1
fn first_bad<T: Copy>(elements: &[T], first: c_int, num: c_int, int: impl Fn(T) -> c_int) -> c_int {
    let end = first.wrapping_add(num);
    let bad = |e: T| (int(e) < first) | (int(e) >= end);
    // no early out within a chunk, so that it vectorises
    for (n, chunk) in elements.chunks(64).enumerate() {
        if chunk.iter().fold(false, |b, &e| b | bad(e)) {
            return (n * 64 + chunk.iter().position(|&e| bad(e)).unwrap_or(0)) as c_int;
        }
    }
    -1
}

/// gl_paranoid's check of R_Mesh_Draw: the index of the first element that is not a vertex of the mesh, or -1
///
/// # Safety
/// `elements` holds `numelements` of them, at least 1.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_badelement3i(elements: *const c_int, numelements: c_int, firstvertex: c_int, numvertices: c_int) -> c_int {
    first_bad(core::slice::from_raw_parts(elements, numelements.max(0) as usize), firstvertex, numvertices, |e| e)
}

/// The same for 16 bit elements.
///
/// # Safety
/// `elements` holds `numelements` of them, at least 1.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_badelement3s(elements: *const u16, numelements: c_int, firstvertex: c_int, numvertices: c_int) -> c_int {
    first_bad(core::slice::from_raw_parts(elements, numelements.max(0) as usize), firstvertex, numvertices, |e| e as c_int)
}
