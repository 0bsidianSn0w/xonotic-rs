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

//! The engine variables and functions used here. engine/xrs_lightgen.h has the same record and checks the numbers.

use crate::surf::env::{SvbspAdd, SvbspInit};
use crate::sys::{mempool_t, model_t, r_meshbuffer_t, rtexture_t, rtexturepool_t};
use core::ffi::{c_char, c_int, c_uint, c_void};

/// `mod_alloclightmap_state_t`
#[repr(C)]
pub struct Rows {
    pub width: c_int,
    pub height: c_int,
    pub current_y: c_int,
    pub rows: *mut c_void,
}

/// `xrs_lightgen_env_t`
#[repr(C)]
pub struct Env {
    pub tempmempool: *const *mut mempool_t,
    /// cl.worldmodel
    pub worldmodel: *const *mut model_t,
    pub maxtexturesize: *const c_uint,
    // cvars
    /// samples per pixel of a lightmap, vertex, cell of the light grid
    pub samples: [*const c_int; 3],
    /// how far they are apart
    pub radius: [*const f32; 3],
    pub borderpixels: *const c_int,
    pub texturesize: *const c_int,
    pub nolightmaps: *const c_int,
    pub unitspersample: *const f32,
    pub attenuation_bias: *const f32,
    pub attenuation_scale: *const f32,
    // functions
    pub alloc: unsafe extern "C" fn(*mut mempool_t, usize) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void),
    pub snprintf: unsafe extern "C" fn(*mut c_char, usize, *const c_char, ...) -> c_int,
    /// index, origin, radius, color: 1, 0 if there is no light with this index, -1 at the end
    pub lightinfo: unsafe extern "C" fn(c_uint, *mut f32, *mut f32, *mut f32) -> c_int,
    pub svbsp_init: SvbspInit,
    pub svbsp_add: SvbspAdd,
    pub rows_init: unsafe extern "C" fn(*mut Rows, *mut mempool_t, c_int, c_int),
    pub rows_free: unsafe extern "C" fn(*mut Rows),
    pub rows_reset: unsafe extern "C" fn(*mut Rows),
    pub rows_block: unsafe extern "C" fn(*mut Rows, c_int, c_int, *mut c_int, *mut c_int) -> bool,
    pub alloctexturepool: unsafe extern "C" fn() -> *mut rtexturepool_t,
    /// R_LoadTexture2D of a linear BGRA texture: pool, name, width and height, pixels
    pub loadtexture: unsafe extern "C" fn(*mut rtexturepool_t, *const c_char, c_int, *const u8) -> *mut rtexture_t,
    pub freetexture: unsafe extern "C" fn(*mut rtexture_t),
    pub destroybuffer: unsafe extern "C" fn(*mut r_meshbuffer_t),
    /// Mod_GenerateLightmaps_LightPoint
    pub lightpoint: unsafe extern "C" fn(*mut model_t, *const f32, *mut f32, *mut f32, *mut f32),
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Env>() == 30 * 8 && core::mem::size_of::<Rows>() == 24);
