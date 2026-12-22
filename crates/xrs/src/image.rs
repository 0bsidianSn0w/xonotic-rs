// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/image.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Image loading: the pixel routines and the TGA, PCX, WAL and LMP decoders of engine/image.c. Exact: the same
//! pixels, sizes, NULL returns and printed warnings. What stays in C is the file lookup (loadimagepixelsbgra),
//! the writers and the texture code, which call these through thin wrappers.
//!
//! The decoders read files a server can make a client download, so they work on bounds-checked slices. Where the C
//! would read or write outside its buffers they do something harmless instead; each such place says so.
//!
//! - `tga`, `decode`: the file formats
//! - `resample`: scaling to another size, and mipmaps
//! - `pixels`: everything that works on a whole image pixel by pixel

pub mod decode;
pub mod pixels;
pub mod resample;
pub mod tga;

use core::ffi::{c_char, c_int, c_void};

extern "C" {
    /// Mem_Alloc(tempmempool, size): zero-filled, and freed by the C with Mem_Free
    fn xrs_image_alloc(size: usize) -> *mut c_void;
    /// Con_Print
    fn xrs_image_print(msg: *const c_char);
}

/// Con_Print / Con_Printf of an already formatted message
fn print(msg: &str) {
    let mut s = String::with_capacity(msg.len() + 1);
    s.push_str(msg);
    s.push('\0');
    unsafe { xrs_image_print(s.as_ptr() as *const c_char) }
}

/// The size limits every decoder shares.
fn size_ok(w: c_int, h: c_int) -> bool {
    (1..=32768).contains(&w) && (1..=32768).contains(&h)
}

/// A zeroed w*h BGRA buffer from the engine's allocator, or None (with the C's message) if there is no memory.
/// `w` and `h` passed size_ok. The C computes the byte count in an int, which overflows from 2 GB on: to 0 (this
/// message) or to a negative number (Sys_Error, so a tiny file could quit the game). Here all of those are "not
/// enough memory".
fn alloc_image(loader: &str, w: c_int, h: c_int) -> Option<&'static mut [u32]> {
    let n = w as usize * h as usize;
    if n <= c_int::MAX as usize / 4 {
        // SAFETY: a fresh allocation of n*4 zeroed bytes, aligned to max_align_t
        unsafe {
            let p = xrs_image_alloc(n * 4) as *mut u32;
            if !p.is_null() {
                return Some(core::slice::from_raw_parts_mut(p, n));
            }
        }
    }
    print(&format!("{loader}: not enough memory for {w} by {h} image\n"));
    None
}

/// The bytes of a file the engine loaded.
///
/// # Safety
/// `f` valid for `filesize` bytes (if positive) for as long as the result is used.
unsafe fn file<'a>(f: *const u8, filesize: c_int) -> &'a [u8] {
    if f.is_null() || filesize <= 0 {
        return &[];
    }
    core::slice::from_raw_parts(f, filesize as usize)
}

/// A pixel in memory order (b, g, r, a) as the word the buffers hold.
#[inline(always)]
fn bgra(b: u8, g: u8, r: u8, a: u8) -> u32 {
    u32::from_ne_bytes([b, g, r, a])
}

fn u16_at(f: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([f[i], f[i + 1]])
}

fn i32_at(f: &[u8], i: usize) -> i32 {
    i32::from_le_bytes([f[i], f[i + 1], f[i + 2], f[i + 3]])
}
