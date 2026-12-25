// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), David Knapp (Cloudwalk)
// and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_draw.c (the picture cache) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Pictures by name: finding, loading, replacing and unloading them. The table and its hash chains belong to the C.
//!
//! A name is found in one of the C's 256 chains, by the CRC of the name. In front of that sits a small table of
//! pictures found lately, which needs neither the CRC nor the chain. It only ever holds what a chain search returned,
//! and is emptied when a picture is added: that is the only thing that can change what a search returns.

use crate::msg::crc::crc_block;
use crate::vmstr::{bytes, libc::strlen};
use crate::sys::{model_t, msurface_t, rtexture_s, skinframe_s, texture_t};
use core::ffi::{c_char, c_int, c_uchar, c_uint, CStr};
use core::ptr::{addr_of, null_mut};
use core::sync::atomic::{AtomicU16, Ordering::Relaxed};

pub const MAX_QPATH: usize = 128;
const HASH_SIZE: usize = 256;
const MAX_PICS: c_int = 2048;

pub const TEXF_ALPHA: c_int = 1;
const TEXF_MIPMAP: c_int = 2;
pub const TEXF_CLAMP: c_int = 0x20;
const TEXF_FORCENEAREST: c_int = 0x40;
const TEXF_FORCELINEAR: c_int = 0x80;
const TEXF_COMPRESS: c_int = 0x200;
const TEXF_FORCE_RELOAD: c_int = 0x8000_0000_u32 as c_int;

const NOTPERSISTENT: c_uint = 1;
pub(super) const QUIET: c_uint = 2;
pub(super) const NOCOMPRESSION: c_uint = 4;
const NOCLAMP: c_uint = 8;
const NEWPIC: c_uint = 16;
const MIPMAP: c_uint = 32;
pub(super) const NEAREST: c_uint = 64;
const LINEAR: c_uint = 128;
pub(super) const FAILONMISSING: c_uint = 256;

/// cachepic_s of gl_draw.c (which checks the layout)
#[repr(C)]
pub struct Pic {
    pub width: c_int,
    pub height: c_int,
    /// loaded and unloaded on demand
    pub autoload: c_int,
    pub texflags: c_int,
    pub lastusedframe: c_int,
    pub skinframe: *mut skinframe_s,
    pub chain: *mut Pic,
    pub flags: c_uint,
    /// where this picture was last found in the UI mesh's texture list, per drawflag; only a guess
    pub meshtexture: [c_int; 5],
    pub name: [c_char; MAX_QPATH],
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Pic>() == 192 && core::mem::offset_of!(Pic, name) == 64);

impl Pic {
    #[inline(always)]
    pub unsafe fn loaded(&self) -> bool {
        !self.skinframe.is_null() && !(*self.skinframe).base.is_null()
    }
}

/// xrs_draw2d_env_t of gl_draw.c: the C's state and functions this port uses
#[repr(C)]
pub struct Env {
    hash: *mut [*mut Pic; HASH_SIZE],
    pics: *mut Pic,
    numpics: *mut c_int,
    /// counts up while Draw_Frame has work
    pub frame: *mut c_int,
    texturecompression_2d: *const c_int,
    texturecompression: *const c_int,
    nearest_2d: *const c_int,
    pub con_printf: unsafe extern "C" fn(*const c_char, ...),
    pub con_dprintf: unsafe extern "C" fn(*const c_char, ...),
    /// dp__strlcpy: warns when it truncates
    pub strlcpy: unsafe extern "C" fn(dst: *mut c_char, src: *const c_char, size: usize, func: *const c_char, line: c_uint) -> usize,
    mark_used: unsafe extern "C" fn(*mut skinframe_s),
    purge: unsafe extern "C" fn(*mut skinframe_s),
    /// R_SkinFrame_LoadExternal, and the same for a skinframe that exists
    load: unsafe extern "C" fn(name: *const c_char, texflags: c_int, complain: bool, fallback: bool) -> *mut skinframe_s,
    reload: unsafe extern "C" fn(skinframe: *mut skinframe_s, name: *const c_char, texflags: c_int, complain: bool, fallback: bool) -> *mut skinframe_s,
    texture_width: unsafe extern "C" fn(*mut rtexture_s) -> c_int,
    texture_height: unsafe extern "C" fn(*mut rtexture_s) -> c_int,
    /// Image_GetStockPicSize: the size of the low quality version of a picture, if there is one
    stock_size: unsafe extern "C" fn(name: *const c_char, width: *mut c_int, height: *mut c_int) -> bool,
    /// new pixels for a picture whose size stays
    update: unsafe extern "C" fn(pic: *mut Pic, pixels: *mut c_uchar, width: c_int, height: c_int),
    /// R_SkinFrame_LoadInternalBGRA
    load_pixels: unsafe extern "C" fn(name: *const c_char, texflags: c_int, pixels: *mut c_uchar, width: c_int, height: c_int) -> *mut skinframe_s,
    pub get_texture: unsafe extern "C" fn(m: *mut model_t, name: *const c_char, drawflags: c_int, texflags: c_int, materialflags: c_int) -> *mut texture_t,
    pub add_surface: unsafe extern "C" fn(m: *mut model_t, tex: *mut texture_t, batch: bool) -> *mut msurface_t,
}
unsafe impl Sync for Env {}

extern "C" {
    static xrs_draw2d_env: Env;
}

#[inline(always)]
pub fn env() -> &'static Env {
    // SAFETY: a constant of gl_draw.c
    unsafe { &*addr_of!(xrs_draw2d_env) }
}

/// pictures found lately, by `recent_slot` of their name: indices into the C's table
static RECENT: [AtomicU16; 256] = [const { AtomicU16::new(0) }; 256];

/// Names mostly differ at the end ("gfx/hud/luma/..."), so the last 8 bytes count as well as the first.
#[inline(always)]
unsafe fn recent_slot(name: *const u8, len: usize) -> usize {
    let (a, b) = if len >= 8 {
        ((name as *const u64).read_unaligned(), (name.add(len - 8) as *const u64).read_unaligned())
    } else {
        let mut v = 0;
        for i in 0..len {
            v = v << 8 | *name.add(i) as u64;
        }
        (v, 0)
    };
    ((a.rotate_left(23) ^ b ^ len as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 56) as usize
}

unsafe fn bucket(name: &[u8]) -> *mut *mut Pic {
    let crc = crc_block(name) as usize;
    (env().hash as *mut *mut Pic).add(((crc >> 8) ^ crc) % HASH_SIZE)
}

/// is `pic` the picture called `name` (`len` bytes and a terminator)?
#[inline(always)]
unsafe fn is_called(pic: *const Pic, name: *const c_char, len: usize) -> bool {
    let stored = addr_of!((*pic).name) as *const u8;
    if len >= MAX_QPATH {
        return false;
    }
    let a = core::slice::from_raw_parts(stored, len + 1);
    let b = core::slice::from_raw_parts(name as *const u8, len + 1);
    a == b
}

/// the first picture of this name in its chain, or null
#[inline(always)]
unsafe fn find(name: *const c_char) -> *mut Pic {
    let e = env();
    let len = strlen(name);
    let slot = &RECENT[recent_slot(name as *const u8, len)];
    let i = slot.load(Relaxed) as c_int;
    // a cut off name is in the chain of the full one, where a search for the short one doesn't find it
    if i < *e.numpics && len < MAX_QPATH - 1 {
        let pic = e.pics.add(i as usize);
        if is_called(pic, name, len) {
            return pic;
        }
    }
    find_in_chain(name, len, slot)
}

#[inline(never)]
unsafe fn find_in_chain(name: *const c_char, len: usize, slot: &AtomicU16) -> *mut Pic {
    let mut pic = *bucket(core::slice::from_raw_parts(name as *const u8, len));
    while !pic.is_null() {
        if is_called(pic, name, len) {
            slot.store(pic.offset_from(env().pics) as u16, Relaxed);
            return pic;
        }
        pic = (*pic).chain;
    }
    pic
}

/// a new empty picture at the front of its chain; the table must have room
unsafe fn add(name: *const c_char, func: *const c_char) -> *mut Pic {
    let e = env();
    let pic = e.pics.add(*e.numpics as usize);
    *e.numpics += 1;
    pic.write_bytes(0, 1);
    (e.strlcpy)(addr_of!((*pic).name) as *mut c_char, name, MAX_QPATH, func, 0);
    let chain = bucket(bytes(name));
    (*pic).chain = *chain;
    *chain = pic;
    for r in &RECENT {
        r.store(0, Relaxed);
    }
    pic
}

/// Draw_CachePic_Flags
///
/// # Safety
/// `path` is NUL-terminated. Main thread only, as everything here.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_cachepic(path: *const c_char, flags: c_uint) -> *mut Pic {
    let e = env();
    let mut texflags = TEXF_ALPHA;
    if flags & NOCLAMP == 0 {
        texflags |= TEXF_CLAMP;
    }
    if flags & MIPMAP != 0 {
        texflags |= TEXF_MIPMAP;
    }
    if flags & NOCOMPRESSION == 0 && *e.texturecompression_2d != 0 && *e.texturecompression != 0 {
        texflags |= TEXF_COMPRESS;
    }
    if flags & LINEAR != 0 {
        texflags |= TEXF_FORCELINEAR;
    } else if flags & NEAREST != 0 || *e.nearest_2d != 0 {
        texflags |= TEXF_FORCENEAREST;
    }

    let mut pic = find(path);
    if !pic.is_null() {
        let p = &mut *pic;
        let mut usable = true;
        // one made (or replaced) by Draw_NewPic is always good as it is
        if p.flags & NEWPIC == 0 {
            // compression: fallback pictures lose the flag; mipmaps: QuakeC asks for them
            if (p.texflags ^ texflags) & !(TEXF_COMPRESS | TEXF_MIPMAP) != 0 {
                (e.con_dprintf)(c"Draw_CachePic(\"%s\"): frame %i: reloading pic due to mismatch on flags\n".as_ptr(), path, *e.frame);
                usable = false;
            } else if !p.loaded() {
                if p.flags & FAILONMISSING != 0 {
                    return null_mut();
                }
                (e.con_dprintf)(c"Draw_CachePic(\"%s\"): frame %i: reloading pic\n".as_ptr(), path, *e.frame);
                usable = false;
            } else if flags & NOTPERSISTENT == 0 {
                p.autoload = 0; // the caller makes it persistent
            }
        }
        if usable {
            if !p.skinframe.is_null() {
                (e.mark_used)(p.skinframe);
            }
            p.lastusedframe = *e.frame;
            return pic;
        }
    } else {
        if *e.numpics >= MAX_PICS {
            (e.con_dprintf)(c"Draw_CachePic(\"%s\"): frame %i: numcachepics == MAX_CACHED_PICS\n".as_ptr(), path, *e.frame);
            return e.pics; // callers don't expect null
        }
        let kind = if flags & NOTPERSISTENT != 0 { c" notpersist" } else { c"" };
        (e.con_dprintf)(c"Draw_CachePic(\"%s\"): frame %i: loading pic%s\n".as_ptr(), path, *e.frame, kind.as_ptr());
        pic = add(path, c"Draw_CachePic_Flags".as_ptr());
    }
    load(e, &mut *pic, flags, texflags);
    pic
}

/// The end of Draw_CachePic_Flags: (re)loads the picture and sets its fields.
unsafe fn load(e: &Env, p: &mut Pic, flags: c_uint, texflags: c_int) {
    if !p.skinframe.is_null() {
        (e.purge)(p.skinframe);
    }
    p.flags = flags;
    p.texflags = texflags;
    p.autoload = (flags & NOTPERSISTENT != 0) as c_int;
    p.lastusedframe = *e.frame;
    let (name, loadflags, complain, fallback) = (p.name.as_ptr(), texflags | TEXF_FORCE_RELOAD, flags & QUIET == 0, flags & FAILONMISSING == 0);
    if p.skinframe.is_null() {
        // a high quality image (this falls back to low quality too)
        p.skinframe = (e.load)(name, loadflags, complain, fallback);
    } else {
        (e.reload)(p.skinframe, name, loadflags, complain, fallback);
    }
    if p.loaded() {
        let base = (*p.skinframe).base;
        (p.width, p.height) = ((e.texture_width)(base), (e.texture_height)(base));
    }
    // use the size of a low quality version if there is one, to match the stock hud
    (e.stock_size)(name, &mut p.width, &mut p.height);
}

/// Loads a picture that is loaded on demand and isn't at the moment. `who` asks, for the message.
#[inline(always)]
unsafe fn demand(p: &mut Pic, who: &CStr) {
    if p.autoload != 0 && !p.loaded() {
        reload(p, who);
    }
}

#[cold]
unsafe fn reload(p: &mut Pic, who: &CStr) {
    (env().con_dprintf)(c"%s(\"%s\"): Loading external skin\n".as_ptr(), who.as_ptr(), p.name.as_ptr());
    p.skinframe = (env().load)(p.name.as_ptr(), p.texflags | TEXF_FORCE_RELOAD, false, true);
}

/// Makes sure that a picture can be drawn, and marks it as used (Draw_GetPicTexture).
#[inline(always)]
pub(super) unsafe fn ready(p: &mut Pic) {
    demand(p, c"Draw_GetPicTexture");
    p.lastusedframe = *env().frame;
}

/// Draw_GetPicTexture
///
/// # Safety
/// `pic` is NULL or a picture.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_texture(pic: *mut Pic) -> *mut rtexture_s {
    let Some(p) = pic.as_mut() else { return null_mut() };
    ready(p);
    p.skinframe.as_ref().map_or(null_mut(), |s| s.base)
}

/// Draw_IsPicLoaded
///
/// # Safety
/// `pic` is NULL or a picture.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_isloaded(pic: *mut Pic) -> bool {
    let Some(p) = pic.as_mut() else { return false };
    demand(p, c"Draw_IsPicLoaded");
    // without a skinframe it was not found, and wanted with CACHEPICFLAG_FAILONMISSING
    p.loaded()
}

/// the whole table
unsafe fn all() -> &'static mut [Pic] {
    let e = env();
    core::slice::from_raw_parts_mut(e.pics, *e.numpics as usize)
}

/// Draw_Frame: unloads the pictures that are loaded on demand and were not used lately, 20 times a second.
///
/// # Safety
/// `next` is when it does that next.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_frame(next: &mut f64, realtime: f64) {
    if *next > realtime {
        return;
    }
    *next = realtime + 0.05;
    let e = env();
    let frame = *e.frame;
    for p in all() {
        if p.autoload != 0 && p.lastusedframe < frame - 3 && p.loaded() {
            (e.con_dprintf)(c"Draw_Frame(%i): Unloading \"%s\"\n".as_ptr(), frame, p.name.as_ptr());
            (e.purge)(p.skinframe);
        }
    }
    *e.frame += 1;
}

/// gl_draw_newmap: marks all persistent pictures, so that they are not purged.
///
/// # Safety
/// The table is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_newmap() {
    let e = env();
    for p in all() {
        if p.autoload == 0 && !p.skinframe.is_null() {
            (e.mark_used)(p.skinframe);
        }
    }
}

/// Forgets all pictures.
///
/// # Safety
/// The table is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_clear() {
    let e = env();
    *e.numpics = 0;
    *e.hash = [null_mut(); HASH_SIZE];
}

/// Draw_NewPic: creates or replaces the picture, or only its pixels if nothing else changes.
///
/// # Safety
/// `name` is NUL-terminated, `pixels` null or `width * height` BGRA pixels.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_newpic(name: *const c_char, width: c_int, height: c_int, pixels: *mut c_uchar, texflags: c_int) -> *mut Pic {
    let e = env();
    let mut pic = find(name);
    if !pic.is_null() {
        let p = &mut *pic;
        if p.flags & NEWPIC != 0 && p.loaded() && p.width == width && p.height == height {
            (e.con_dprintf)(c"Draw_NewPic(\"%s\"): frame %i: updating texture\n".as_ptr(), name, *e.frame);
            (e.update)(pic, pixels, width, height);
            (e.mark_used)(p.skinframe);
            p.lastusedframe = *e.frame;
            return pic;
        }
        (e.con_dprintf)(c"Draw_NewPic(\"%s\"): frame %i: reloading pic because flags/size changed\n".as_ptr(), name, *e.frame);
    } else {
        if *e.numpics >= MAX_PICS {
            (e.con_dprintf)(c"Draw_NewPic(\"%s\"): frame %i: numcachepics == MAX_CACHED_PICS\n".as_ptr(), name, *e.frame);
            return e.pics;
        }
        (e.con_dprintf)(c"Draw_NewPic(\"%s\"): frame %i: creating new cachepic\n".as_ptr(), name, *e.frame);
        pic = add(name, c"Draw_NewPic".as_ptr());
    }
    let p = &mut *pic;
    (e.purge)(p.skinframe);
    p.autoload = 0;
    p.flags = NEWPIC;
    if texflags & TEXF_CLAMP == 0 {
        p.flags |= NOCLAMP;
    }
    if texflags & TEXF_FORCENEAREST != 0 {
        p.flags |= NEAREST;
    }
    p.width = width;
    p.height = height;
    p.skinframe = (e.load_pixels)(name, texflags, pixels, width, height);
    p.lastusedframe = *e.frame;
    pic
}

/// Draw_FreePic: frees the picture's textures; the picture itself stays in the table.
///
/// # Safety
/// `name` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_freepic(name: *const c_char) {
    let e = env();
    let len = strlen(name);
    let mut pic = *bucket(bytes(name));
    while !pic.is_null() {
        if is_called(pic, name, len) && !(*pic).skinframe.is_null() {
            (e.con_dprintf)(c"Draw_FreePic(\"%s\"): frame %i: freeing pic\n".as_ptr(), name, *e.frame);
            (e.purge)((*pic).skinframe);
            return;
        }
        pic = (*pic).chain;
    }
}

