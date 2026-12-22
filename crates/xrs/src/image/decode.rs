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

//! The paletted formats: PCX (LoadPCX_BGRA, LoadPCX_QWSkin, LoadPCX_PaletteOnly), Quake 2 WAL (LoadWAL_BGRA,
//! LoadWAL_GetMetadata), and Quake's LMP and conchars (LoadLMP_BGRA, LoadConChars_BGRA).

use super::{alloc_image, bgra, file, i32_at, print, size_ok, u16_at};
use core::ffi::{c_char, c_int};
use core::ptr::null_mut;

/// sizeof(pcx_t), sizeof(q2wal_t) (image.c checks them and the offsets used below)
const PCX_HEADER: usize = 128;
const WAL_HEADER: usize = 100;

/// width and height of a PCX file, and whether its header is one the loaders understand
fn pcx_header(f: &[u8]) -> (c_int, c_int, bool) {
    let size = |min, max| u16_at(f, max) as c_int + 1 - u16_at(f, min) as c_int;
    (size(4, 8), size(6, 10), f[..4] == [0x0a, 5, 1, 8])
}

/// LoadPCX_BGRA
fn load_pcx(f: &[u8], width: &mut c_int, height: &mut c_int) -> *mut u8 {
    if f.len() < PCX_HEADER + 768 {
        print("Bad pcx file\n");
        return null_mut();
    }
    let ok;
    (*width, *height, ok) = pcx_header(f);
    if !ok || !size_ok(*width, *height) {
        print("Bad pcx file\n");
        return null_mut();
    }
    let (data, rgb) = f[PCX_HEADER..].split_at(f.len() - PCX_HEADER - 768);
    let Some(out) = alloc_image("LoadPCX", *width, *height) else { return null_mut() };
    let mut palette = [0u32; 256];
    for (p, c) in palette.iter_mut().zip(rgb.chunks_exact(3)) {
        *p = bgra(c[2], c[1], c[0], 255);
    }

    // The C unpacks the indices first and colors them in a second pass; this writes the colors at once, and color
    // 0 where the file ends early.
    let mut src = data.iter();
    for row in out.chunks_exact_mut(*width as usize) {
        let mut x = 0;
        while x < row.len() {
            let Some(&code) = src.next() else { break };
            if code >= 0xc0 {
                let Some(&color) = src.next() else { break };
                // a run past the end of the row is an error, but accepted
                let end = (x + (code & 0x3f) as usize).min(row.len());
                row[x..end].fill(palette[color as usize]);
                x = end;
            } else {
                row[x] = palette[code as usize];
                x += 1;
            }
        }
        row[x..].fill(palette[0]);
    }
    out.as_mut_ptr() as *mut u8
}

/// LoadPCX_QWSkin: 8-bit indices cropped or padded to `outwidth` columns. If the data ends between two rows the
/// rows after it are left as they were.
fn load_qwskin(f: &[u8], pixels: &mut [u8], outwidth: usize) -> bool {
    let (w, h, ok) = pcx_header(f);
    if !ok || !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
        return false;
    }
    let (w, h) = (w as usize, h as usize);
    let mut src = &f[PCX_HEADER..f.len() - 768];
    for (y, row) in pixels.chunks_exact_mut(outwidth).enumerate() {
        if src.is_empty() {
            break;
        }
        if y >= h {
            row.fill(0);
            continue;
        }
        let mut x = 0;
        while x < w {
            let Some((&code, rest)) = src.split_first() else { return false };
            src = rest;
            if code >= 0xc0 {
                let end = x + (code & 0x3f) as usize;
                let Some((&color, rest)) = src.split_first() else { return false };
                if end > w {
                    return false;
                }
                src = rest;
                row[x.min(outwidth)..end.min(outwidth)].fill(color);
                x = end;
            } else {
                if let Some(p) = row.get_mut(x) {
                    *p = code;
                }
                x += 1;
            }
        }
        if x < outwidth {
            row[x..].fill(0);
        }
    }
    true
}

/// A w*h image of palette indices to BGRA; `src` holds at least that many.
fn paletted(loader: &str, src: &[u8], w: c_int, h: c_int, palette: &[u32; 256]) -> *mut u8 {
    let Some(out) = alloc_image(loader, w, h) else { return null_mut() };
    super::pixels::copy8bit(src, out, palette);
    out.as_mut_ptr() as *mut u8
}

/// LoadWAL_BGRA
fn load_wal(f: &[u8], width: &mut c_int, height: &mut c_int, palette: &[u32; 256]) -> *mut u8 {
    if f.len() < WAL_HEADER {
        print("LoadWAL: invalid WAL file\n");
        return null_mut();
    }
    *width = i32_at(f, 32);
    *height = i32_at(f, 36);
    if !size_ok(*width, *height) {
        print(&format!("LoadWAL: invalid size {width}x{height}\n"));
        return null_mut();
    }
    // The C adds offset and size as ints, so a negative offset or an overflow passes its check and reads outside
    // the file; both are invalid files here.
    let n = *width as usize * *height as usize;
    let Some(src) = usize::try_from(i32_at(f, 40)).ok().and_then(|o| f.get(o..)).filter(|s| s.len() >= n) else {
        print("LoadWAL: invalid WAL file\n");
        return null_mut();
    };
    paletted("LoadWAL", src, *width, *height, palette)
}

/// LoadLMP_BGRA: width, height, then palette indices
fn load_lmp(f: &[u8], width: &mut c_int, height: &mut c_int, palette: &[u32; 256]) -> *mut u8 {
    if f.len() >= 9 {
        *width = i32_at(f, 0);
        *height = i32_at(f, 4);
        if size_ok(*width, *height) && *width as usize * *height as usize <= f.len() - 8 {
            return paletted("LoadLMP", &f[8..], *width, *height, palette);
        }
    }
    print("Bad lmp file\n");
    null_mut()
}

/// LoadPCX_BGRA. The result comes from the engine's allocator (the caller frees it), or is null.
///
/// # Safety
/// `f` valid for `filesize` bytes, `width` and `height` (image_width, image_height) valid and distinct.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_loadpcx(f: *const u8, filesize: c_int, width: *mut c_int, height: *mut c_int) -> *mut u8 {
    load_pcx(file(f, filesize), &mut *width, &mut *height)
}

/// LoadPCX_QWSkin
///
/// # Safety
/// `f` valid for `filesize` bytes, `pixels` for `outwidth * outheight`, `width` and `height` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_loadpcx_qwskin(f: *const u8, filesize: c_int, pixels: *mut u8, outwidth: c_int, outheight: c_int, width: *mut c_int, height: *mut c_int) -> bool {
    let f = file(f, filesize);
    if f.len() < PCX_HEADER + 768 {
        return false;
    }
    *width = outwidth;
    *height = outheight;
    if outwidth <= 0 || outheight <= 0 {
        return false; // no such caller
    }
    load_qwskin(f, core::slice::from_raw_parts_mut(pixels, outwidth as usize * outheight as usize), outwidth as usize)
}

/// LoadPCX_PaletteOnly: the last 768 bytes
///
/// # Safety
/// `f` valid for `filesize` bytes, `palette768b` for 768.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_loadpcx_palette(f: *const u8, filesize: c_int, palette768b: *mut u8) -> bool {
    let Some(palette) = file(f, filesize).last_chunk::<768>() else { return false };
    core::ptr::copy_nonoverlapping(palette.as_ptr(), palette768b, 768);
    true
}

/// LoadWAL_BGRA. The result comes from the engine's allocator (the caller frees it), or is null.
///
/// # Safety
/// `f` valid for `filesize` bytes, `width` and `height` valid and distinct, `palette` 256 colors.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_loadwal(f: *const u8, filesize: c_int, width: *mut c_int, height: *mut c_int, palette: *const u32) -> *mut u8 {
    load_wal(file(f, filesize), &mut *width, &mut *height, &*(palette as *const [u32; 256]))
}

/// LoadWAL_GetMetadata: writes what the caller asks for (non-null pointers), defaults if the file is too short.
///
/// # Safety
/// `f` valid for `filesize` bytes, the other pointers null or valid, `retanimname32c` for 32 bytes.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_image_wal_metadata(f: *const u8, filesize: c_int, retwidth: *mut c_int, retheight: *mut c_int, retflags: *mut c_int, retvalue: *mut c_int, retcontents: *mut c_int, retanimname32c: *mut c_char) -> bool {
    let f = file(f, filesize);
    let ok = f.len() >= WAL_HEADER;
    if !ok {
        print("LoadWAL: invalid WAL file\n");
    }
    for (p, offset, default) in [(retwidth, 32, 16), (retheight, 36, 16), (retflags, 88, 0), (retvalue, 96, 0), (retcontents, 92, 0)] {
        if !p.is_null() {
            *p = if ok { i32_at(f, offset) } else { default };
        }
    }
    if !retanimname32c.is_null() {
        let mut name = [0u8; 32];
        if ok {
            name[..31].copy_from_slice(&f[56..87]);
        }
        core::ptr::copy_nonoverlapping(name.as_ptr(), retanimname32c as *mut u8, 32);
    }
    ok
}

/// LoadLMP_BGRA. The result comes from the engine's allocator (the caller frees it), or is null.
///
/// # Safety
/// `f` valid for `filesize` bytes, `width` and `height` valid and distinct, `palette` 256 colors.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_loadlmp(f: *const u8, filesize: c_int, width: *mut c_int, height: *mut c_int, palette: *const u32) -> *mut u8 {
    load_lmp(file(f, filesize), &mut *width, &mut *height, &*(palette as *const [u32; 256]))
}

/// LoadConChars_BGRA: a raw 128x128 image. The result comes from the engine's allocator, or is null.
///
/// # Safety
/// `f` valid for `filesize` bytes, `width` and `height` valid, `palette` 256 colors.
#[no_mangle]
pub unsafe extern "C" fn xrs_image_loadconchars(f: *const u8, filesize: c_int, width: *mut c_int, height: *mut c_int, palette: *const u32) -> *mut u8 {
    *width = 128;
    *height = 128;
    let f = file(f, filesize);
    if f.len() < 128 * 128 {
        print("Bad lmp file\n");
        return null_mut();
    }
    paletted("LoadConChars", f, 128, 128, &*(palette as *const [u32; 256]))
}
