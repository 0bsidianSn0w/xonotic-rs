// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/render.h and engine/r_stats.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Mirrors of the engine state used here. gl_rmain.c checks all layouts and numbers with static asserts.

use crate::matrix::Matrix4x4;
use crate::sys::{frameblend_t, msurface_t, r_meshbuffer_t, texture_t};
use core::ffi::{c_int, c_void};
use core::mem::{size_of, MaybeUninit};
use core::ptr::{null, null_mut};

/// one vertex or index array: in memory, in a GL buffer (if it has one), and where in that buffer
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Buf<T> {
    pub data: *mut T,
    pub buffer: *const r_meshbuffer_t,
    pub offset: c_int,
}

/// The arrays of a model or of a batch. The engine's `rsurface` has the same fields in the same order for both, so
/// "the batch uses the model's arrays" is one copy.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Arrays {
    pub vertex3f: Buf<f32>,
    pub svector3f: Buf<f32>,
    pub tvector3f: Buf<f32>,
    pub normal3f: Buf<f32>,
    pub lightmapcolor4f: Buf<f32>,
    pub texcoordtexture2f: Buf<f32>,
    pub texcoordlightmap2f: Buf<f32>,
    pub skeletalindex4ub: Buf<u8>,
    pub skeletalweight4ub: Buf<u8>,
    pub element3i: Buf<c_int>,
    pub element3s_data: *mut u16,
    pub element3s_buffer: *const r_meshbuffer_t,
    pub element3s_offset: c_int,
    /// batchskeletalnumtransforms in the batch, padding in the model
    pub skeletalnumtransforms: MaybeUninit<c_int>,
}

/// `rsurfacestate_t` up to and including `userwavefunc_param`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RSurface {
    pub forcecurrenttextureupdate: bool,
    pub modelgeneratedvertex: bool,
    pub entityskeletalnumtransforms: c_int,
    pub entityskeletaltransform3x4: *mut f32,
    pub entityskeletaltransform3x4buffer: *const r_meshbuffer_t,
    pub entityskeletaltransform3x4offset: c_int,
    pub entityskeletaltransform3x4size: c_int,
    pub model: Arrays,
    pub modellightmapoffsets: *const c_int,
    pub modelnumvertices: c_int,
    pub modelnumtriangles: c_int,
    pub modelsurfaces: *const msurface_t,
    pub batchgeneratedvertex: bool,
    pub batchmultidraw: bool,
    pub batchmultidrawnumsurfaces: c_int,
    pub batchmultidrawsurfacelist: *const *const msurface_t,
    pub batchfirstvertex: c_int,
    pub batchnumvertices: c_int,
    pub batchfirsttriangle: c_int,
    pub batchnumtriangles: c_int,
    pub batch: Arrays,
    pub batchskeletaltransform3x4: *mut f32,
    pub batchskeletaltransform3x4buffer: *const r_meshbuffer_t,
    pub batchskeletaltransform3x4offset: c_int,
    pub batchskeletaltransform3x4size: c_int,
    pub ent_skinnum: c_int,
    pub ent_qwskin: c_int,
    pub ent_flags: c_int,
    pub ent_alttextures: c_int,
    pub shadertime: f64,
    pub matrix: Matrix4x4,
    pub inversematrix: Matrix4x4,
    pub matrixscale: f32,
    pub inversematrixscale: f32,
    pub frameblend: [frameblend_t; 8],
    pub skeleton: *mut c_void,
    pub localvieworigin: [f32; 3],
    pub basepolygonfactor: f32,
    pub basepolygonoffset: f32,
    pub texture: *mut texture_t,
    pub lightmaptexture: *mut c_void,
    pub deluxemaptexture: *mut c_void,
    pub uselightmaptexture: bool,
    pub fograngerecip: f32,
    pub fogmasktabledistmultiplier: f32,
    pub fogplane: [f32; 4],
    pub fogheightfade: f32,
    pub fogplaneviewdist: f32,
    pub rtlight: *const c_void,
    pub entitylightorigin: [f32; 3],
    pub entitytolight: Matrix4x4,
    pub entitytoattenuationxyz: Matrix4x4,
    pub entitytoattenuationz: Matrix4x4,
    pub userwavefunc_param: [f32; 4],
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<Arrays>() == 264 && offset_of!(Arrays, skeletalnumtransforms) == 260);
    assert!(offset_of!(RSurface, model) == 32 && offset_of!(RSurface, modellightmapoffsets) == 296);
    assert!(offset_of!(RSurface, batch) == 352 && offset_of!(RSurface, batchskeletaltransform3x4) == 616);
    assert!(offset_of!(RSurface, shadertime) == 656 && offset_of!(RSurface, texture) == 896);
    assert!(offset_of!(RSurface, fogmasktabledistmultiplier) == 928 && offset_of!(RSurface, userwavefunc_param) == 1172);
};

/// The engine variables these functions read, and the engine functions they call. gl_rmain.c has one constant record
/// of these addresses, so passing it costs nothing.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Env {
    /// r_refdef.stats from r_stat_batch_batches on
    pub stats: *mut c_int,
    // the .integer of the cvars
    pub debugdynamicvertexpath: *const c_int,
    pub multidraw: *const c_int,
    pub multidraw_mintriangles: *const c_int,
    pub deformvertexes: *const c_int,
    pub areaweighting: *const c_int,
    /// r_refdef.scene.lightstylevalue, 256 of them
    pub lightstylevalue: *const u16,
    pub view_forward: *const [f32; 3],
    pub view_right: *const [f32; 3],
    pub view_up: *const [f32; 3],
    pub fogplaneviewabove: *const bool,
    /// FOGMASKTABLEWIDTH floats
    pub fogmasktable: *const f32,
    /// R_FrameData_Alloc
    pub framedata_alloc: unsafe extern "C" fn(usize) -> *mut c_void,
    /// fills noise4f's tables (with the C library's rand)
    pub noise_tables: unsafe extern "C" fn(*mut f32, *mut c_int),
}

impl Arrays {
    /// `*to = *self`, as a few moves instead of a call (it happens for every batch)
    #[inline(always)]
    pub(super) unsafe fn copy_to(this: *const Arrays, to: *mut Arrays) {
        let (from, to) = (this as *const MaybeUninit<[u8; 88]>, to as *mut MaybeUninit<[u8; 88]>);
        const { assert!(size_of::<Arrays>() <= 3 * 88) };
        for i in 0..size_of::<Arrays>() / 88 {
            to.add(i).write(from.add(i).read());
        }
    }
    pub(crate) const EMPTY: Arrays = {
        const fn none<T>() -> Buf<T> {
            Buf { data: null_mut(), buffer: null(), offset: 0 }
        }
        Arrays {
            vertex3f: none(),
            svector3f: none(),
            tvector3f: none(),
            normal3f: none(),
            lightmapcolor4f: none(),
            texcoordtexture2f: none(),
            texcoordlightmap2f: none(),
            skeletalindex4ub: none(),
            skeletalweight4ub: none(),
            element3i: none(),
            element3s_data: null_mut(),
            element3s_buffer: null(),
            element3s_offset: 0,
            skeletalnumtransforms: MaybeUninit::new(0),
        }
    };
}

impl Env {
    #[inline(always)]
    pub(super) unsafe fn alloc<T>(&self, count: usize) -> *mut T {
        (self.framedata_alloc)(count * size_of::<T>()) as *mut T
    }
}

// batchneed
pub const NEED_VERTEX: c_int = 1 << 0;
pub const NEED_NORMAL: c_int = 1 << 1;
pub const NEED_VECTOR: c_int = 1 << 2;
pub const NEED_VERTEXCOLOR: c_int = 1 << 4;
pub const NEED_TEXCOORD: c_int = 1 << 5;
pub const NEED_LIGHTMAP: c_int = 1 << 6;
pub const NEED_SKELETAL: c_int = 1 << 7;
pub const NEED_NOGAPS: c_int = 1 << 8;
pub const NEED_ALWAYSCOPY: c_int = 1 << 9;
pub const NEED_ALLOWMULTIDRAW: c_int = 1 << 10;

/// Groups of four statistics (batches, surfaces, vertices, triangles), relative to r_stat_batch_batches. The first
/// five are r_stat_batch_batches, _withgaps, _surfaces, _vertices and _triangles.
pub mod stat {
    pub const FAST: usize = 5;
    pub const COPYTRIANGLES: usize = 9;
    pub const DYNAMIC: usize = 13;
    pub const DYNAMICSKELETAL: usize = 17;
    // why a batch is dynamic
    pub const CVAR: usize = 21;
    pub const LIGHTMAPVERTEX: usize = 25;
    pub const AUTOSPRITE: usize = 29;
    pub const AUTOSPRITE2: usize = 33;
    pub const NORMAL: usize = 37;
    pub const WAVE: usize = 41;
    pub const BULGE: usize = 45;
    pub const MOVE: usize = 49;
    pub const TCGEN_LIGHTMAP: usize = 53;
    pub const TCGEN_VECTOR: usize = 57;
    pub const TCGEN_ENVIRONMENT: usize = 61;
    pub const TURBULENT: usize = 65;
    pub const NOGAPS: usize = 69;
}
