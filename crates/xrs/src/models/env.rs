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

//! The engine variables and functions used here. engine/xrs_models.h has the same record and checks the numbers.

use crate::sys::*;
use core::ffi::{c_char, c_int, c_uchar, c_void, CStr};

/// `modloader_t`
#[repr(C)]
pub struct Loader {
    pub extension: *const c_char,
    pub header: *const c_char,
    pub headersize: usize,
    pub load: Option<unsafe extern "C" fn(*mut model_t, *mut c_void, *mut c_void)>,
}

/// a function of a model that draws something of an entity
pub type Draw = Option<unsafe extern "C" fn(*mut entity_render_s)>;

/// `xrs_models_env_t`
#[repr(C)]
pub struct Env {
    pub models: *mut memexpandablearray_t,
    pub loadmodel: *mut *mut model_t,
    pub loaders: *const Loader,
    pub tempmempool: *const *mut mempool_t,
    pub q3shaders_mem: *const *mut mempool_t,
    /// cls.state
    pub clientstate: *const c_int,
    // cvars
    pub developer_loading: *const c_int,
    pub developer_extra: *const c_int,
    pub gl_paranoid: *const c_int,
    pub stainmaps_clearonload: *const c_int,
    pub default_offsetmapping: *const f32,
    // memory
    pub alloc: unsafe extern "C" fn(*mut mempool_t, usize) -> *mut c_void,
    pub realloc: unsafe extern "C" fn(*mut mempool_t, *mut c_void, usize) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void),
    pub memsize: unsafe extern "C" fn(*mut c_void) -> usize,
    pub allocpool: unsafe extern "C" fn(*const c_char) -> *mut mempool_t,
    pub freepool: unsafe extern "C" fn(*mut *mut mempool_t),
    pub freetexturepool: unsafe extern "C" fn(*mut *mut rtexturepool_t),
    pub allocrecord: unsafe extern "C" fn(*mut memexpandablearray_t) -> *mut c_void,
    pub freerecord: unsafe extern "C" fn(*mut memexpandablearray_t, *mut c_void),
    // text
    pub print: unsafe extern "C" fn(*const c_char),
    pub printf: unsafe extern "C" fn(*const c_char, ...),
    pub dprintf: unsafe extern "C" fn(*const c_char, ...),
    pub error: unsafe extern "C" fn(*const c_char, ...),
    pub snprintf: unsafe extern "C" fn(*mut c_char, usize, *const c_char, ...) -> c_int,
    /// the warning of dp_strlcpy: function, size, what was copied
    pub truncated: unsafe extern "C" fn(*const c_char, usize, *const c_char),
    pub pushloading: unsafe extern "C" fn(*const c_char, f32),
    pub poploading: unsafe extern "C" fn(bool),
    pub keepalive: unsafe extern "C" fn(bool),
    // files
    pub loadfile: unsafe extern "C" fn(*const c_char, *mut mempool_t, bool, *mut i64) -> *mut c_uchar,
    pub writefile: unsafe extern "C" fn(*const c_char, *const c_void, i64) -> bool,
    pub fileextension: unsafe extern "C" fn(*const c_char) -> *const c_char,
    pub stripextension: unsafe extern "C" fn(*const c_char, *mut c_char, usize),
    pub crc: unsafe extern "C" fn(*const c_uchar, usize) -> u16,
    // drawing
    pub createbuffer: unsafe extern "C" fn(*const c_void, usize, *const c_char, bool, bool, bool, bool) -> *mut r_meshbuffer_t,
    pub destroybuffer: unsafe extern "C" fn(*mut r_meshbuffer_t),
    pub skinframe_markused: unsafe extern "C" fn(*mut skinframe_s),
    pub skinframe_purge: unsafe extern "C" fn(*mut skinframe_s),
    pub drawnull: Draw,
    pub drawsky: Draw,
    pub drawwater: Draw,
    // functions of model_shared.c
    pub loadshaders: unsafe extern "C" fn(),
    pub framegroupify: unsafe extern "C" fn(*mut model_t, *const c_char),
    pub createpass: unsafe extern "C" fn(*mut mempool_t, *mut skinframe_s) -> *mut texture_shaderpass_t,
    pub loadtexture: unsafe extern "C" fn(*mut mempool_t, *const c_char, *mut texture_t, *const c_char, bool, bool, c_int, c_int) -> bool,
    pub shadowmesh_begin: unsafe extern "C" fn(*mut mempool_t, c_int, c_int) -> *mut shadowmesh_t,
    pub shadowmesh_finish: unsafe extern "C" fn(*mut shadowmesh_t, bool) -> *mut shadowmesh_t,
    pub decompile_obj: unsafe extern "C" fn(*mut model_t, *const c_char, *const c_char, *const c_char),
    pub decompile_smd: unsafe extern "C" fn(*mut model_t, *const c_char, c_int, c_int, bool),
    /// cl.model_name[1]
    pub mapname: *const c_char,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Env>() == 50 * 8 && core::mem::size_of::<Loader>() == 32);

/// MAX_QPATH
pub const MAX_QPATH: usize = 128;
/// ca_dedicated
pub const DEDICATED: c_int = 1;
/// SUPERCONTENTS_SOLID
pub const SOLID: c_int = 1;

/// `strcmp(a, b) == 0`
/// # Safety
/// two C strings
#[inline(always)]
pub unsafe fn same(a: *const c_char, b: *const c_char) -> bool {
    // most names differ in the first few characters
    let mut i = 0;
    loop {
        let (x, y) = (*a.add(i), *b.add(i));
        if x != y {
            return false;
        }
        if x == 0 {
            return true;
        }
        i += 1;
    }
}

/// Copies a C string with what fits into `size` bytes. Whether that is everything
/// # Safety
/// a C string, `out` has `size` bytes, not zero
pub unsafe fn copy_text(out: *mut c_char, name: *const c_char, size: usize) -> bool {
    let len = CStr::from_ptr(name).to_bytes().len();
    let n = len.min(size - 1);
    core::ptr::copy(name, out, n);
    *out.add(n) = 0;
    n == len
}

/// dp_strlcpy
/// # Safety
/// as [`copy_text`]
pub unsafe fn copy_name(env: &Env, func: &CStr, out: *mut c_char, name: *const c_char, size: usize) {
    if !copy_text(out, name, size) {
        (env.truncated)(func.as_ptr(), size, out);
    }
}
