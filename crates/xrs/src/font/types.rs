// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Rudolf Polzer (divVerent), Wolfgang Bumiller (Blub\0) and Ashley Rose Hale (LadyHavoc)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/ft2.h, engine/ft2_fontdefs.h, engine/ft2_defs.h and engine/ft2.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The structs of ft2.h and ft2_fontdefs.h, the parts of FreeType's that are used, and what ft2.c hands over.
//! ft2.c checks all layouts with static asserts.

use crate::sys::ft2_settings_t;
use crate::text::Glyph;
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_int, c_long, c_short, c_uchar, c_uint, c_ulong, c_ushort, c_void};
use core::ptr::addr_of;

pub const MAX_FONT_SIZES: usize = 16;
pub const MAX_FONT_FALLBACKS: usize = 3;
pub const MAX_QPATH: usize = 128;
/// a map has 16 lines of 16 characters
pub const CHARS_PER_LINE: usize = 16;
pub const CHARS_PER_MAP: usize = 256;
/// `start` of the first incremental map, past all of Unicode
pub const INCMAP_START: c_int = 0x110000;
/// RGBA
pub const BYTES_PER_PIXEL: usize = 4;

/// ft2_kerning_t: the first 256 characters with each other
#[repr(C)]
pub struct Kerning {
    pub kerning: [[[f32; 2]; 256]; 256],
    /// bit r of nonzero[l]: kerning[l][r] isn't +0.0, +0.0
    pub nonzero: [[u64; 4]; 256],
}

/// ft2_font_map_t: a texture of 256 glyphs, or of 1 or 16 in incremental maps
#[repr(C)]
pub struct Map {
    /// the first character
    pub start: c_int,
    pub size: f32,
    /// the size given to FreeType, so that the font's height is `size`
    pub int_size: f32,
    /// width and height of a glyph's cell in the texture
    pub glyph_size: c_int,
    pub next: *mut Map,
    pub pic: *mut c_void,
    pub static_tex: bool,
    pub glyphs: [Glyph; CHARS_PER_MAP],
    pub glyphchars: [c_int; CHARS_PER_MAP],
    pub sfx: f64,
    pub sfy: f64,
    /// only in the first map of a size
    pub kerning: *mut Kerning,
    pub incmap: *mut IncMap,
}

/// font_incmap_t: the incremental maps of a size
#[repr(C)]
pub struct IncMap {
    pub fontmap: *mut Map,
    pub charcount: c_int,
    pub newmap_start: c_int,
    /// pixels of the maps that wait for being merged: single glyphs, then lines
    pub data_tier1: [*mut u8; 16],
    pub data_tier2: [*mut u8; 16],
    pub tier1_merged: c_int,
    pub tier2_merged: c_int,
}

/// ft2_attachment_t
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Attachment {
    pub data: *const u8,
    pub size: i64,
}

/// ft2_font_t
#[repr(C)]
pub struct Font {
    pub name: [c_char; 64],
    pub has_kerning: bool,
    /// the size FreeType was last set to
    pub currentw: f32,
    pub currenth: f32,
    pub ascend: f32,
    pub descend: f32,
    /// the font itself is a picture, only the fallbacks are FreeType fonts
    pub image_font: bool,
    pub data: *const u8,
    pub face: *mut Face,
    /// per size a list of maps, sorted by their first character
    pub font_maps: [*mut Map; MAX_FONT_SIZES],
    pub num_sizes: c_int,
    pub attachmentcount: usize,
    pub attachments: *mut Attachment,
    pub settings: *mut ft2_settings_t,
    /// the next fallback font
    pub next: *mut Font,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Kerning>() == 532480);
    assert!(size_of::<Map>() == 12360 && offset_of!(Map, glyphs) == 36 && offset_of!(Map, glyphchars) == 11300);
    assert!(offset_of!(Map, sfx) == 12328 && offset_of!(Map, incmap) == 12352);
    assert!(size_of::<IncMap>() == 280 && offset_of!(IncMap, data_tier1) == 16 && offset_of!(IncMap, tier1_merged) == 272);
    assert!(size_of::<Font>() == 272 && offset_of!(Font, image_font) == 84 && offset_of!(Font, data) == 88);
    assert!(offset_of!(Font, font_maps) == 104 && offset_of!(Font, attachmentcount) == 240 && offset_of!(Font, next) == 264);
};

pub type Library = *mut c_void;

/// FT_Vector
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vector {
    pub x: c_long,
    pub y: c_long,
}

/// FT_Generic
#[repr(C)]
pub struct Generic {
    data: *mut c_void,
    finalizer: *mut c_void,
}

/// FT_Bitmap
#[repr(C)]
pub struct Bitmap {
    pub rows: c_int,
    pub width: c_int,
    pub pitch: c_int,
    pub buffer: *mut u8,
    num_grays: c_short,
    pub pixel_mode: c_char,
    palette_mode: c_char,
    palette: *mut c_void,
}

/// the start of FT_GlyphSlotRec
#[repr(C)]
pub struct GlyphSlot {
    library: Library,
    face: *mut Face,
    next: *mut GlyphSlot,
    reserved: c_uint,
    generic: Generic,
    /// FT_Glyph_Metrics: width, height, horiBearingX, ...
    pub metrics: [c_long; 8],
    linear_hori_advance: c_long,
    linear_vert_advance: c_long,
    pub advance: Vector,
    format: c_int,
    pub bitmap: Bitmap,
    pub bitmap_left: c_int,
    pub bitmap_top: c_int,
}

/// the start of FT_SizeRec
#[repr(C)]
pub struct Size {
    face: *mut Face,
    generic: Generic,
    x_ppem: c_ushort,
    y_ppem: c_ushort,
    x_scale: c_long,
    y_scale: c_long,
    ascender: c_long,
    descender: c_long,
    /// text height in 1/64 pixels
    pub height: c_long,
}

/// the start of FT_FaceRec
#[repr(C)]
pub struct Face {
    num_faces: c_long,
    face_index: c_long,
    pub face_flags: c_long,
    style_flags: c_long,
    num_glyphs: c_long,
    family_name: *mut c_char,
    style_name: *mut c_char,
    num_fixed_sizes: c_int,
    available_sizes: *mut c_void,
    num_charmaps: c_int,
    charmaps: *mut c_void,
    generic: Generic,
    bbox: [c_long; 4],
    units_per_em: c_ushort,
    ascender: c_short,
    descender: c_short,
    height: c_short,
    max_advance_width: c_short,
    max_advance_height: c_short,
    underline_position: c_short,
    underline_thickness: c_short,
    pub glyph: *mut GlyphSlot,
    pub size: *mut Size,
}

/// FT_Open_Args
#[repr(C)]
pub struct OpenArgs {
    pub flags: c_uint,
    pub memory_base: *const u8,
    pub memory_size: c_long,
    pub pathname: *mut c_char,
    pub stream: *mut c_void,
    pub driver: *mut c_void,
    pub num_params: c_int,
    pub params: *mut c_void,
}

#[cfg(all(target_pointer_width = "64", not(windows)))]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Bitmap>() == 40 && offset_of!(Bitmap, buffer) == 16 && offset_of!(Bitmap, pixel_mode) == 26);
    assert!(offset_of!(GlyphSlot, metrics) == 48 && offset_of!(GlyphSlot, advance) == 128);
    assert!(offset_of!(GlyphSlot, bitmap) == 152 && offset_of!(GlyphSlot, bitmap_left) == 192);
    assert!(offset_of!(Size, height) == 64);
    assert!(offset_of!(Face, face_flags) == 16 && offset_of!(Face, glyph) == 152 && offset_of!(Face, size) == 160);
    assert!(size_of::<OpenArgs>() == 64 && offset_of!(OpenArgs, memory_size) == 16);
};

/// xrs_freetype_t of ft2.c: the library's functions, only valid while env().available() says so
#[repr(C)]
pub struct FreeType {
    pub new_memory_face: unsafe extern "C" fn(Library, *const u8, c_long, c_long, *mut *mut Face) -> c_int,
    pub done_face: unsafe extern "C" fn(*mut Face) -> c_int,
    pub set_char_size: unsafe extern "C" fn(*mut Face, w: c_long, h: c_long, xres: c_uint, yres: c_uint) -> c_int,
    pub load_glyph: unsafe extern "C" fn(*mut Face, glyph: c_uint, flags: i32) -> c_int,
    pub get_char_index: unsafe extern "C" fn(*mut Face, ch: c_ulong) -> c_uint,
    pub get_kerning: unsafe extern "C" fn(*mut Face, left: c_uint, right: c_uint, mode: c_uint, *mut Vector) -> c_int,
    pub attach_stream: unsafe extern "C" fn(*mut Face, *mut OpenArgs) -> c_int,
}

/// xrs_font_env_t of ft2.c: the C's state and functions this port uses
#[repr(C)]
pub struct Env {
    pub ft: *const FreeType,
    pub library: *const Library,
    pool: *const *mut c_void,
    pub vid_width: *const c_int,
    pub vid_height: *const c_int,
    /// vid_height.value, for before there is a mode
    pub cvar_height: *const f32,
    pub conwidth: *const f32,
    pub conheight: *const f32,
    pub size_snapping: *const f32,
    pub kerning: *const c_int,
    pub disable_freetype: *const c_int,
    pub disable_incmaps: *const c_int,
    pub nonpoweroftwo: *const c_int,
    pub developer_font: *const c_int,
    /// is the FreeType library loaded (and not disabled, if it is linked statically)?
    pub available: unsafe extern "C" fn() -> bool,
    pub open_library: unsafe extern "C" fn() -> bool,
    pub con_printf: unsafe extern "C" fn(*const c_char, ...),
    pub con_dprintf: unsafe extern "C" fn(*const c_char, ...),
    /// dpsnprintf
    pub print: unsafe extern "C" fn(*mut c_char, usize, *const c_char, ...) -> c_int,
    strlcpy: unsafe extern "C" fn(dst: *mut c_char, src: *const c_char, size: usize, func: *const c_char, line: c_uint) -> usize,
    mem_alloc: unsafe extern "C" fn(pool: *mut c_void, old: *mut c_void, size: usize, align: usize, file: *const c_char, line: c_int) -> *mut c_void,
    mem_free: unsafe extern "C" fn(*mut c_void, file: *const c_char, line: c_int),
    load_file: unsafe extern "C" fn(path: *const c_char, pool: *mut c_void, quiet: bool, size: *mut i64) -> *mut c_uchar,
    pub file_exists: unsafe extern "C" fn(path: *const c_char) -> *const c_char,
    /// update_pic_for_fontmap: a texture from RGBA pixels
    pub new_pic: unsafe extern "C" fn(name: *const c_char, width: c_int, height: c_int, pixels: *mut c_uchar) -> *mut c_void,
    pub pic_loaded: unsafe extern "C" fn(*mut c_void) -> bool,
    pub pic_name: unsafe extern "C" fn(*mut c_void) -> *const c_char,
}
unsafe impl Sync for Env {}

extern "C" {
    static xrs_font_env: Env;
}

#[inline(always)]
pub fn env() -> &'static Env {
    // SAFETY: a constant of ft2.c
    unsafe { &*addr_of!(xrs_font_env) }
}

#[inline(always)]
pub fn ft() -> &'static FreeType {
    // SAFETY: a static of ft2.c. Fonts, and so calls from here, only exist while the library is loaded
    unsafe { &*env().ft }
}

/// Mem_Alloc from the fonts' pool: zeroed, never null (the engine quits when there is no memory)
///
/// # Safety
/// The pool exists: font_start ran.
pub unsafe fn alloc(size: usize) -> *mut c_void {
    (env().mem_alloc)(*env().pool, core::ptr::null_mut(), size, 16, c"ft2.c".as_ptr(), 0)
}

/// Mem_Free
///
/// # Safety
/// `p` came from `alloc` or `load_file` and isn't used anymore.
pub unsafe fn free<T>(p: *mut T) {
    (env().mem_free)(p as *mut c_void, c"ft2.c".as_ptr(), 0)
}

/// FS_LoadFile into the fonts' pool
///
/// # Safety
/// `path` is NUL-terminated.
pub unsafe fn load_file(path: *const c_char, size: &mut i64) -> *mut u8 {
    (env().load_file)(path, *env().pool, false, size)
}

/// dp_strlcpy
///
/// # Safety
/// `src` is NUL-terminated and doesn't overlap `dst`.
pub unsafe fn copy_name(dst: &mut [c_char], src: *const c_char, func: &core::ffi::CStr) {
    (env().strlcpy)(dst.as_mut_ptr(), src, dst.len(), func.as_ptr(), 0);
}

/// State of the port. The engine draws and loads fonts on the main thread only.
pub struct MainThread<T>(UnsafeCell<T>);
unsafe impl<T> Sync for MainThread<T> {}

impl<T> MainThread<T> {
    pub const fn new(v: T) -> Self {
        MainThread(UnsafeCell::new(v))
    }

    /// # Safety
    /// On the main thread, and no other reference to it is in use.
    #[allow(clippy::mut_from_ref)]
    #[inline(always)]
    pub unsafe fn get(&self) -> &mut T {
        &mut *self.0.get()
    }
}

/// C's (int) of a double as the engine's C compiles it on this CPU: on x86 i32::MIN when out of range
#[inline(always)]
pub fn c_int64(f: f64) -> i32 {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2 is part of x86-64
    unsafe {
        use core::arch::x86_64::*;
        _mm_cvttsd_si32(_mm_set_sd(f))
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        f as i32
    }
}
