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

//! Targa files (LoadTGA_BGRA), the format of nearly all of the game's textures.

use super::{alloc_image, bgra, file, print, size_ok, u16_at};
use core::ffi::c_int;
use core::ptr::null_mut;

/// PrintTargaHeader
fn print_header(f: &[u8]) {
    print(&format!(
        "TargaHeader:\nuint8 id_length = {};\nuint8 colormap_type = {};\nuint8 image_type = {};\nuint16 colormap_index = {};\nuint16 colormap_length = {};\nuint8 colormap_size = {};\nuint16 x_origin = {};\nuint16 y_origin = {};\nuint16 width = {};\nuint16 height = {};\nuint8 pixel_size = {};\nuint8 attributes = {};\n",
        f[0], f[1], f[2], u16_at(f, 3), u16_at(f, 5), f[7], u16_at(f, 8), u16_at(f, 10), u16_at(f, 12), u16_at(f, 14), f[16], f[17]
    ));
}

/// 24-bit pixels to 32-bit with alpha 255; `src` is 3 bytes per pixel of `dst`.
fn expand24(src: &[u8], dst: &mut [u32]) {
    let src = &src[..dst.len() * 3];
    #[allow(unused_mut)]
    let mut i = 0;
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2 is part of x86_64; 16 bytes are read from i*3 and 4 pixels written at i, both checked
    unsafe {
        use core::arch::x86_64::*;
        let alpha = _mm_set1_epi32(0xff000000u32 as i32);
        while i * 3 + 16 <= src.len() {
            let v = _mm_loadu_si128(src.as_ptr().add(i * 3) as *const __m128i);
            let ab = _mm_unpacklo_epi32(v, _mm_srli_si128(v, 3));
            let cd = _mm_unpacklo_epi32(_mm_srli_si128(v, 6), _mm_srli_si128(v, 9));
            let px = _mm_or_si128(_mm_unpacklo_epi64(ab, cd), alpha);
            _mm_storeu_si128(dst.as_mut_ptr().add(i) as *mut __m128i, px);
            i += 4;
        }
    }
    for (d, s) in dst[i..].iter_mut().zip(src[i * 3..].chunks_exact(3)) {
        *d = bgra(s[0], s[1], s[2], 255);
    }
}

/// 32-bit pixels as they are
fn copy32(src: &[u8], dst: &mut [u32]) {
    let src = &src[..dst.len() * 4];
    // SAFETY: both are dst.len()*4 bytes long, and a file can't overlap a new buffer
    unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), dst.as_mut_ptr() as *mut u8, src.len()) }
}

/// 32-bit pixels whose alpha byte the header calls unused: alpha 255
fn opaque32(src: &[u8], dst: &mut [u32]) {
    for (d, s) in dst.iter_mut().zip(src.chunks_exact(4)) {
        *d = bgra(s[0], s[1], s[2], 255);
    }
}

/// Which image row the y-th row of the file is.
fn row_of(out: &mut [u32], w: usize, y: usize, top_down: bool) -> &mut [u32] {
    let row = if top_down { y } else { out.len() / w - 1 - y };
    &mut out[row * w..][..w]
}

/// Uncompressed rows. A file that is too short leaves the whole image blank, as the C does.
fn plain<const B: usize>(src: &[u8], out: &mut [u32], w: usize, top_down: bool, convert: impl Fn(&[u8], &mut [u32])) {
    if src.len() / B < out.len() {
        return;
    }
    for (y, s) in src[..out.len() * B].chunks_exact(w * B).enumerate() {
        convert(s, row_of(out, w, y, top_down));
    }
}

/// Run-length encoded rows; no run may cross the end of a row. Stops at the first error and keeps what it has.
fn rle<const B: usize>(mut src: &[u8], out: &mut [u32], w: usize, top_down: bool, convert: impl Fn(&[u8], &mut [u32])) {
    for y in 0..out.len() / w {
        let mut row = row_of(out, w, y, top_down);
        while !row.is_empty() {
            let Some((&code, data)) = src.split_first() else { return print("LoadTGA: corrupt file\n") };
            let run = (code & 0x7f) as usize + 1;
            let bytes = if code & 0x80 != 0 { B } else { B * run };
            if data.len() < bytes || run > row.len() {
                return print("LoadTGA: corrupt file\n");
            }
            let (pixels, rest) = row.split_at_mut(run);
            if code & 0x80 != 0 {
                let mut one = [0u32];
                convert(&data[..B], &mut one);
                pixels.fill(one[0]);
            } else {
                convert(&data[..bytes], pixels);
            }
            row = rest;
            src = &data[bytes..];
        }
    }
}

/// `width` and `height` are written as soon as the header is read, also if the file is then rejected.
fn load(f: &[u8], width: &mut c_int, height: &mut c_int) -> *mut u8 {
    if f.len() < 19 {
        return null_mut();
    }
    let (id_length, colormap_type, image_type) = (f[0], f[1], f[2]);
    let (colormap_length, colormap_size) = (u16_at(f, 5) as usize, f[7]);
    let (pixel_size, attributes) = (f[16], f[17]);
    *width = u16_at(f, 12) as c_int;
    *height = u16_at(f, 14) as c_int;
    let reject = |msg: &str| {
        print(msg);
        print_header(f);
        null_mut()
    };
    if !size_ok(*width, *height) {
        return reject("LoadTGA: invalid size\n");
    }

    let mut palette = [0u32; 256];
    // the comment after the header, then the colormap (which truecolor images may have too, unused)
    let mut pos = 18 + id_length as usize;
    if colormap_type != 0 {
        if colormap_length > 256 {
            return reject("LoadTGA: only up to 256 colormap_length supported\n");
        }
        if u16_at(f, 3) != 0 {
            return reject("LoadTGA: colormap_index not supported\n");
        }
        let entry = match colormap_size {
            24 => 3,
            32 => 4,
            _ => return reject("LoadTGA: Only 32 and 24 bit colormap_size supported\n"),
        };
        // A colormap cut off by the end of the file: the C reads on past the end. The entries stay 0 here, which
        // can't be seen, as no pixel data can follow.
        for (d, s) in palette[..colormap_length].iter_mut().zip(f.get(pos..).unwrap_or(&[]).chunks_exact(entry)) {
            *d = bgra(s[0], s[1], s[2], if entry == 4 { s[3] } else { 255 });
        }
        pos += colormap_length * entry;
    }

    match image_type & !8 {
        2 => {
            if pixel_size != 24 && pixel_size != 32 {
                return reject("LoadTGA: only 24bit and 32bit pixel sizes supported for type 2 and type 10 images\n");
            }
        }
        kind @ (1 | 3) => {
            if kind == 3 {
                for (i, d) in palette.iter_mut().enumerate() {
                    *d = bgra(i as u8, i as u8, i as u8, 255);
                }
            }
            if pixel_size != 8 {
                return reject("LoadTGA: only 8bit pixel size for type 1, 3, 9, and 11 images supported\n");
            }
        }
        _ => return reject(&format!("LoadTGA: Only type 1, 2, 3, 9, 10, and 11 targa RGB images supported, image_type = {image_type}\n")),
    }
    if attributes & 0x10 != 0 {
        print("LoadTGA: origin must be in top left or bottom left, top right and bottom right are not supported\n");
        return null_mut();
    }
    let alphabits = attributes & 0x0f;
    if alphabits != 8 && alphabits != 0 {
        print("LoadTGA: only 0 or 8 attribute (alpha) bits supported\n");
        return null_mut();
    }

    let Some(out) = alloc_image("LoadTGA", *width, *height) else { return null_mut() };
    let w = *width as usize;
    let top_down = attributes & 0x20 != 0;
    let src = f.get(pos..).unwrap_or(&[]);
    let paletted = |s: &[u8], d: &mut [u32]| super::pixels::copy8bit(s, d, &palette);
    match (image_type & 8 != 0, image_type & !8 == 2, pixel_size == 32, alphabits != 0) {
        (false, false, ..) => plain::<1>(src, out, w, top_down, paletted),
        (false, true, false, _) => plain::<3>(src, out, w, top_down, expand24),
        (false, true, true, false) => plain::<4>(src, out, w, top_down, opaque32),
        (false, true, true, true) => plain::<4>(src, out, w, top_down, copy32),
        (true, false, ..) => rle::<1>(src, out, w, top_down, paletted),
        (true, true, false, _) => rle::<3>(src, out, w, top_down, expand24),
        (true, true, true, false) => rle::<4>(src, out, w, top_down, opaque32),
        (true, true, true, true) => rle::<4>(src, out, w, top_down, copy32),
    }
    out.as_mut_ptr() as *mut u8
}

/// LoadTGA_BGRA. The result comes from the engine's allocator (the caller frees it), or is null.
///
/// # Safety
/// `f` valid for `filesize` bytes, `width` and `height` (image_width, image_height) valid and distinct.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_loadtga(f: *const u8, filesize: c_int, width: *mut c_int, height: *mut c_int) -> *mut u8 {
    load(file(f, filesize), &mut *width, &mut *height)
}
