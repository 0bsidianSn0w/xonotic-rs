// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c, engine/r_stats.h and engine/render.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The engine variables and functions used here. engine/xrs_rmain.h has the same record and checks the numbers.

use crate::glstate::GlState;
use crate::material::env::{Env as MaterialEnv, RSurface};
use crate::matrix::Matrix4x4;
use crate::sys::{cvar_t, entity_render_t, memexpandablearray_t, r_meshbuffer_t, skinframe_s as skinframe_t};
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_int, c_uint, c_void};

/// `GLsync`
pub type Sync = *mut c_void;

/// `r_skinframe_t`: all textures of models and maps, by the hash of their name
#[repr(C)]
pub struct SkinFrames {
    /// incremented for each level
    pub loadsequence: c_uint,
    pub array: memexpandablearray_t,
    pub hash: [*mut skinframe_t; SKINFRAME_HASH],
}
pub const SKINFRAME_HASH: usize = 1024;

/// `xrs_rmain_env_t`
#[repr(C)]
pub struct Env {
    pub material: *const MaterialEnv,
    pub rsurface: *mut RSurface,
    /// r_refdef.stats
    pub stats: *mut c_int,
    // the scene
    pub entities: *const *mut *mut entity_render_t,
    pub numentities: *const c_int,
    pub entityvisible: *const *mut u8,
    pub worldentity: *const *mut entity_render_t,
    // matrices
    pub modelmatrixchanged: *mut bool,
    pub modelmatrix: *mut Matrix4x4,
    pub viewmatrix: *const Matrix4x4,
    pub projectionmatrix: *const Matrix4x4,
    pub modelviewmatrix: *mut Matrix4x4,
    pub modelviewprojectionmatrix: *mut Matrix4x4,
    pub modelview16f: *mut [f32; 16],
    pub modelviewprojection16f: *mut [f32; 16],
    // memory and buffers
    pub alloc: unsafe extern "C" fn(usize) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void),
    pub setcvar: unsafe extern "C" fn(*mut cvar_t, f32),
    pub error: unsafe extern "C" fn(*const c_char, ...),
    pub framedatasize: *mut cvar_t,
    /// one per kind of buffer
    pub buffermegs: *mut cvar_t,
    /// r_bufferdata_persistent
    pub persistent: *const c_int,
    pub bufferstorage: *const bool,
    pub uniformalignment: *const c_int,
    pub createbuffer: unsafe extern "C" fn(*const c_void, usize, *const c_char, bool, bool, bool, bool) -> *mut r_meshbuffer_t,
    pub createstream: unsafe extern "C" fn(usize, *const c_char, bool, bool, bool) -> *mut r_meshbuffer_t,
    pub updatebuffer: unsafe extern "C" fn(*mut r_meshbuffer_t, *const c_void, usize, bool, usize),
    pub destroybuffer: unsafe extern "C" fn(*mut r_meshbuffer_t),
    // OpenGL (addresses of the function pointers, which are looked up when the context is created)
    pub fencesync: *const unsafe extern "system" fn(c_uint, c_uint) -> Sync,
    pub clientwaitsync: *const unsafe extern "system" fn(Sync, c_uint, u64) -> c_uint,
    pub deletesync: *const unsafe extern "system" fn(Sync),
    // drawing
    pub glstate: *const *mut GlState,
    pub paranoid: *const c_int,
    pub vertexpointer: unsafe extern "C" fn(c_int, c_int, usize, *const c_void, *const r_meshbuffer_t, usize),
    pub draw: unsafe extern "C" fn(c_int, c_int, c_int, c_int, *const c_int, *const r_meshbuffer_t, c_int, *const u16, *const r_meshbuffer_t, c_int),
    // entities
    pub animcache: unsafe extern "C" fn(*mut entity_render_t, bool, bool) -> bool,
    /// R_DrawModelDecals_FadeEntity, R_DecalSystem_ApplySplatEntitiesQueue, R_DrawModelDecals_Entity
    pub decals_fade: unsafe extern "C" fn(*mut entity_render_t),
    pub decals_splat: unsafe extern "C" fn(),
    pub decals_draw: unsafe extern "C" fn(*mut entity_render_t),
    pub decals_queued: *const c_int,
    pub r_showsurfaces: *const c_int,
    pub r_drawdecals: *const c_int,
    // textures
    pub skinframes: *mut SkinFrames,
    pub allocrecord: unsafe extern "C" fn(*mut memexpandablearray_t) -> *mut c_void,
    pub purgeskinframe: unsafe extern "C" fn(*mut skinframe_t),
    /// Image_StripImageExtension
    pub stripextension: unsafe extern "C" fn(*const c_char, *mut c_char, usize),
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Env>() == 46 * 8);
    assert!(offset_of!(SkinFrames, array) == 8 && offset_of!(SkinFrames, hash) == 56);
};

/// indices into `r_refdef.stats`
pub mod stat {
    pub const TOTALDECALS: usize = 14;
    pub const FRAMEDATACURRENT: usize = 42;
    pub const FRAMEDATASIZE: usize = 43;
    /// the kind of buffer is added to these
    pub const BUFFERDATACURRENT: usize = 44;
    pub const BUFFERDATASIZE: usize = 48;
}

impl Env {
    /// raises a statistic to at least `value`
    #[inline(always)]
    pub(super) unsafe fn stat_max(&self, stat: usize, value: usize) {
        let s = self.stats.add(stat);
        *s = (*s).max(value as c_int);
    }

    /// r_refdef.scene.entities
    #[inline(always)]
    pub(super) unsafe fn scene(&self) -> &[*mut entity_render_t] {
        match (*self.numentities).max(0) as usize {
            0 => &[],
            n => core::slice::from_raw_parts(*self.entities, n),
        }
    }
}

/// State of the renderer, which only the main thread touches, one function at a time.
pub(super) struct Global<T>(UnsafeCell<T>);
// SAFETY: see above
unsafe impl<T> core::marker::Sync for Global<T> {}
impl<T> Global<T> {
    pub const fn new(v: T) -> Self {
        Global(UnsafeCell::new(v))
    }
    #[inline(always)]
    pub fn get(&self) -> *mut T {
        self.0.get()
    }
}

/// `(size_t)f` as x86-64 has it, also for what C leaves undefined: a negative size wraps around, and is then a large one
pub fn c_size(f: f32) -> usize {
    const HALF: f32 = 9_223_372_036_854_775_808.0;
    let signed = |f: f32| if (-HALF..HALF).contains(&f) { f as i64 } else { i64::MIN };
    if f >= HALF {
        (signed(f - HALF) ^ i64::MIN) as usize
    } else {
        signed(f) as usize
    }
}
