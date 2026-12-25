// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Loading alias models (IQM, MD3, DPM, ZYM, PSK, MDL, MD2: one file per format), their tags and bones as game code
//! asks for them (`tags`), and traces against animated ones (`trace`).
//!
//! Exact: a file the C loads without leaving its buffer gives the same model, byte for byte, in the same
//! allocations. The C keeps what is not parsing: function pointers, skins and shaders, console output, the BIH.
//!
//! Model files come from servers, so every read is bounds-checked, every size is computed without overflow, and
//! every index that is used here is checked. Where the C would leave the file or its own arrays, loading stops with
//! an error instead: "invalid size or offset information" for IQM, which has that message, else [`BAD_FILE`].
//!
//! `Host_Error` leaves these functions through a longjmp. Functions that can get there hold nothing with a
//! destructor: temporary memory that lives that long comes from the engine, as in the C.

mod blend;
mod dpm;
pub(crate) mod file;
mod iqm;
mod matrix;
mod md2;
mod md3;
mod mdl;
mod mesh;
mod psk;
mod tags;
mod trace;
mod zym;

pub use dpm::xrs_modload_dpm;
pub use iqm::xrs_modload_iqm;
pub use md2::{xrs_modload_md2_header, xrs_modload_md2_mesh};
pub use md3::xrs_modload_md3;
pub use mdl::xrs_modload_mdl;
pub use psk::xrs_modload_psk;
pub use tags::{xrs_modload_extendedtaginfo, xrs_modload_tagindexforname, xrs_modload_tagmatrix};
pub use trace::xrs_modload_traceline;
pub use zym::xrs_modload_zym;

use crate::sys::{animscene_s, model_s, texture_s};
use core::ffi::{c_char, c_int, c_void, CStr};

// the engine's side (model_alias.c), all working on `loadmodel`
extern "C" {
    /// Host_Error
    fn xrs_modload_error(format: *const c_char, ...) -> !;
    /// Con_Printf
    fn xrs_modload_printf(format: *const c_char, ...);
    /// Con_DPrintf, only with developer_extra
    fn xrs_modload_dprintf(format: *const c_char, ...);
    /// zeroed memory from the model's pool or (`temporary`) the pool for temporary memory; null for size 0
    fn xrs_modload_alloc(temporary: bool, size: usize, alignment: usize) -> *mut c_void;
    /// the same block in another size: moved, or freed (null) for size 0
    fn xrs_modload_realloc(p: *mut c_void, size: usize, alignment: usize) -> *mut c_void;
    /// Mem_Free
    fn xrs_modload_free(p: *mut c_void);
    /// dp_strlcpy, which prints a warning with `function` in it if `src` doesn't fit
    fn xrs_modload_strlcpy(dst: *mut c_char, src: *const c_char, size: usize, function: *const c_char);
    /// sets the function pointers for drawing, tracing and animating (one of the ANIMATE_ constants)
    fn xrs_modload_setfunctions(animate: c_int);
    /// Mod_LoadSkinFiles: null if there are none, else sets the model's numskins
    fn xrs_modload_loadskinfiles() -> *mut c_void;
    /// Mod_BuildAliasSkinsFromSkinFiles
    fn xrs_modload_buildskins(skin: *mut texture_s, skinfiles: *mut c_void, meshname: *const c_char, shadername: *const c_char);
    /// Mod_FreeSkinFiles
    fn xrs_modload_freeskinfiles(skinfiles: *mut c_void);
    /// Mod_MakeSortedSurfaces
    fn xrs_modload_sortsurfaces();
    /// Mod_ValidateElements: points bad indices at `firstvertex` and says so
    fn xrs_modload_validateelements(element3i: *mut c_int, element3s: *mut u16, numtriangles: c_int, firstvertex: c_int, numvertices: c_int);
}

const ANIMATE_MDL: c_int = 0;
const ANIMATE_MD3: c_int = 1;
const ANIMATE_SKELETAL: c_int = 2;

/// what became of a file: true if it is loaded, false if the loader gave up with a message, None if the file is
/// too short for what it says it contains or has an index out of range (then [`finish`] raises [`BAD_FILE`])
type Loaded = Option<bool>;

/// in place of the memory errors of the C (the message of the MD2 loader, and why)
const BAD_FILE: &CStr = c"%s is not a valid model (data out of bounds)";

unsafe fn finish(m: *mut model_s, loaded: Loaded) -> bool {
    match loaded {
        Some(loaded) => loaded,
        None => xrs_modload_error(BAD_FILE.as_ptr(), name(m)),
    }
}

/// `model->name`
unsafe fn name(m: *const model_s) -> *const c_char {
    &raw const (*m).name as *const c_char
}

/// A size in bytes: the sum of counts times sizes. None if a count is negative or the total is not an int, which no
/// file that holds its own data gets near.
fn total(parts: &[(i32, usize)]) -> Option<usize> {
    let mut sum = 0u64;
    for &(count, size) in parts {
        sum = sum.checked_add(u64::try_from(count).ok()?.checked_mul(size as u64)?)?;
    }
    (sum <= i32::MAX as u64).then_some(sum as usize)
}

/// `a * b`, both non-negative, as an int
fn product(a: i32, b: i32) -> Option<i32> {
    if a < 0 || b < 0 {
        return None;
    }
    a.checked_mul(b)
}

/// Mem_AllocType from the model's pool: `count` zeroed `T`
unsafe fn alloc_type<T>(count: i32) -> Option<*mut T> {
    Some(xrs_modload_alloc(false, total(&[(count, size_of::<T>())])?, align_of::<T>()) as *mut T)
}

/// Mem_Alloc from the model's pool: `size` zeroed bytes
unsafe fn alloc(size: usize) -> *mut u8 {
    xrs_modload_alloc(false, size, MAX_ALIGN) as *mut u8
}

/// alignof(max_align_t)
const MAX_ALIGN: usize = if cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) { 16 } else { 8 };

/// Hands out one block of memory piece by piece. A null block (size 0) gives null pointers.
struct Pieces(*mut u8);

impl Pieces {
    fn take<T>(&mut self, count: i32) -> *mut T {
        let p = self.0 as *mut T;
        self.0 = p.wrapping_add(count.max(0) as usize) as *mut u8;
        p
    }
}

/// `count` elements at `p`, which may be null if there are none
unsafe fn slice_mut<'a, T>(p: *mut T, count: i32) -> &'a mut [T] {
    if count <= 0 {
        &mut []
    } else {
        core::slice::from_raw_parts_mut(p, count as usize)
    }
}

/// a scene of one frame
unsafe fn single_scene(s: *mut animscene_s, frame: i32) {
    (*s).firstframe = frame;
    (*s).framecount = 1;
    (*s).loop_ = 1;
    (*s).framerate = 10.0;
}

/// scenes for the skins (no groups)
unsafe fn skin_scenes(m: *mut model_s) {
    for i in 0..(*m).numskins {
        single_scene((*m).skinscenes.add(i as usize), i);
    }
}

/// loads the .skin files; without any the model has one skin
unsafe fn load_skinfiles(m: *mut model_s) -> *mut c_void {
    let skinfiles = xrs_modload_loadskinfiles();
    if (*m).numskins < 1 {
        (*m).numskins = 1;
    }
    skinfiles
}

/// the surfaces and textures counted, from `num_surfaces` and `numskins`
unsafe fn count_surfaces(m: *mut model_s) -> Option<()> {
    (*m).submodelsurfaces_start = 0;
    (*m).submodelsurfaces_end = (*m).num_surfaces;
    (*m).num_textures = product((*m).num_surfaces, (*m).numskins)?;
    (*m).num_texturesperskin = (*m).num_surfaces;
    Some(())
}

/// None if a mesh has triangles but no vertices: Mod_ValidateElements points bad indices at the first vertex, which
/// then has to be another mesh's.
unsafe fn has_vertices(m: *const model_s, firstvertex: i32, vertices: i32, triangles: i32) -> Option<()> {
    (triangles == 0 || vertices > 0 || firstvertex < (*m).surfmesh.num_vertices).then_some(())
}

/// C's max(a, b): b if either is NaN
#[inline(always)]
fn cmax(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

/// C's (short) of a float on x86: the low half of the int, which is 0 when that is out of range
#[inline(always)]
fn c_short(f: f32) -> i16 {
    crate::v4::c_int(f) as i16
}

/// C's (unsigned char) of a float, likewise
#[inline(always)]
fn c_byte(f: f32) -> u8 {
    crate::v4::c_int(f) as u8
}
