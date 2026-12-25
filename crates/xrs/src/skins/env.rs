// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c and engine/model_sprite.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The engine variables and functions used here. engine/xrs_skins.h has the same record and checks the numbers.

pub use crate::q3shader::skinfile::SkinFile;
use crate::sys::{entity_render_s, mempool_t, model_t, skinframe_s, texture_shaderpass_t, texture_t};
use core::ffi::{c_char, c_int, c_uchar, c_uint, c_void};

/// MAX_QPATH
pub const MAX_QPATH: usize = 128;

/// `xrs_skins_env_t`
#[repr(C)]
pub struct Env {
    /// cls.state
    pub clientstate: *const c_int,
    // cvars
    pub developer_extra: *const c_int,
    pub r_mipskins: *const c_int,
    pub r_fullbrights: *const c_int,
    pub r_mipsprites: *const c_int,
    pub texturecompression: *const c_int,
    pub texturecompression_sprites: *const c_int,
    /// palette_bgra_transparent
    pub palette: *const c_uint,
    // memory and text
    pub alloc: unsafe extern "C" fn(*mut mempool_t, usize) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void),
    pub printf: unsafe extern "C" fn(*const c_char, ...),
    pub dprintf: unsafe extern "C" fn(*const c_char, ...),
    pub error: unsafe extern "C" fn(*const c_char, ...),
    pub snprintf: unsafe extern "C" fn(*mut c_char, usize, *const c_char, ...) -> c_int,
    /// the warning of dp_strlcpy: function, size, what was copied
    pub truncated: unsafe extern "C" fn(*const c_char, usize, *const c_char),
    pub stripextension: unsafe extern "C" fn(*const c_char, *mut c_char, usize),
    // materials
    pub loadskinfiles: unsafe extern "C" fn() -> *mut SkinFile,
    pub freeskinfiles: unsafe extern "C" fn(*mut SkinFile),
    pub loadtexture: unsafe extern "C" fn(*mut mempool_t, *const c_char, *mut texture_t, *const c_char, bool, bool, c_int, c_int) -> bool,
    pub loadmaterial: unsafe extern "C" fn(*mut mempool_t, *mut texture_t, *const c_char, c_int, c_int, *mut skinframe_s),
    pub createpass: unsafe extern "C" fn(*mut mempool_t, *mut skinframe_s) -> *mut texture_shaderpass_t,
    // images
    pub loadexternal: unsafe extern "C" fn(*const c_char, c_int, bool, bool) -> *mut skinframe_s,
    pub loadmissing: unsafe extern "C" fn() -> *mut skinframe_s,
    pub loadquake: unsafe extern "C" fn(*const c_char, c_int, c_int, c_int, *const c_uchar, c_int, c_int) -> *mut skinframe_s,
    pub loadbgra: unsafe extern "C" fn(*const c_char, c_int, *const c_uchar, c_int, c_int, c_int, c_int, c_int, bool) -> *mut skinframe_s,
    pub copy8bit: unsafe extern "C" fn(*const c_uchar, *mut c_uchar, c_int, *const c_uint),
    pub drawsprite: Option<unsafe extern "C" fn(*mut entity_render_s)>,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Env>() == 27 * 8);

/// `TEXF_*`
pub mod texf {
    use core::ffi::c_int;
    pub const ALPHA: c_int = 0x1;
    pub const MIPMAP: c_int = 0x2;
    pub const CLAMP: c_int = 0x20;
    pub const PICMIP: c_int = 0x100;
    pub const COMPRESS: c_int = 0x200;
    pub const ISSPRITE: c_int = 0x8000;
}

pub const SUPERCONTENTS_SOLID: c_int = 0x1;
pub const SUPERCONTENTS_OPAQUE: c_int = 0x1000;
/// ca_dedicated
pub const DEDICATED: c_int = 1;

impl Env {
    /// memory for `count` records, which is no more than what the file has
    pub unsafe fn array<T>(&self, model: &model_t, count: usize) -> *mut T {
        (self.alloc)(model.mempool, count * core::mem::size_of::<T>()) as *mut T
    }
    /// flags for the images of a model
    pub unsafe fn skinflags(&self) -> c_int {
        (if *self.r_mipskins != 0 { texf::MIPMAP } else { 0 }) | texf::ALPHA | texf::PICMIP | texf::COMPRESS
    }
}
