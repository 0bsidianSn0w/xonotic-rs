// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c and engine/image.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Skin frames: a texture with all its layers, found by name, flags and size.

use super::env::{Env, SKINFRAME_HASH};
use crate::fsys::path::xrs_fs_stripextension;
use crate::msg::crc::crc_block;
use crate::sys::skinframe_s as skinframe_t;
use core::ffi::{c_char, c_int, CStr};

/// `MAX_QPATH`
const NAME: usize = 128;
/// `TEXF_IMPORTANTBITS`
const IMPORTANTBITS: c_int = 0x119E7;
/// `TEXF_FORCE_RELOAD`
const FORCE_RELOAD: c_int = 0x80000000u32 as c_int;

/// `Image_StripImageExtension` into a buffer of `NAME` bytes; returns the length
unsafe fn strip_extension(name: *const c_char, out: &mut [u8; NAME]) -> usize {
    let s = CStr::from_ptr(name).to_bytes();
    // FS_FileExtension
    let dot = s.iter().rposition(|&c| matches!(c, b'.' | b'/' | b'\\' | b':')).filter(|&i| s[i] == b'.');
    match dot {
        Some(i) if matches!(&s[i + 1..], b"tga" | b"pcx" | b"lmp" | b"png" | b"jpg" | b"wal") => {
            if s.len() < NAME {
                out[..i].copy_from_slice(&s[..i]);
                return i;
            }
            // the C cuts the name first and then looks for a dot in what is left
            xrs_fs_stripextension(name, out.as_mut_ptr() as *mut c_char, NAME);
            let n = CStr::from_ptr(out.as_ptr() as *const c_char).to_bytes().len();
            out[n..].fill(0);
            n
        }
        _ => {
            let n = s.len().min(NAME - 1);
            out[..n].copy_from_slice(&s[..n]);
            n
        }
    }
}

/// `R_SkinFrame_Find`: the skin frame with this name, flags and size, or a new and empty one if `add`, or null.
///
/// # Safety
/// `env` as the engine sets it up, `name` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_skinframe_find(env: *const Env, name: *const c_char, textureflags: c_int, width: c_int, height: c_int, crc: c_int, add: bool) -> *mut skinframe_t {
    let env = &*env;
    let frames = env.skinframes;
    let flags = textureflags & IMPORTANTBITS;
    let mut basename = [0u8; NAME];
    let len = strip_extension(name, &mut basename);
    let bucket = &raw mut (*frames).hash[crc_block(&basename[..len]) as usize & (SKINFRAME_HASH - 1)];

    let mut item = *bucket;
    while let Some(i) = item.as_ref() {
        // up to and including the terminator
        let same = || (&*(&raw const i.basename as *const [u8; NAME]))[..=len] == basename[..=len];
        if i.textureflags == flags && i.comparewidth == width && i.compareheight == height && i.comparecrc == crc && same() {
            break;
        }
        item = i.next;
    }
    if item.is_null() {
        if !add {
            return item;
        }
        item = (env.allocrecord)(&raw mut (*frames).array) as *mut skinframe_t;
        item.write_bytes(0, 1);
        (*item).basename = basename.map(|c| c as c_char);
        (*item).textureflags = flags;
        (*item).comparewidth = width;
        (*item).compareheight = height;
        (*item).comparecrc = crc;
        (*item).next = *bucket;
        *bucket = item;
    } else if textureflags & FORCE_RELOAD != 0 {
        (env.purgeskinframe)(item);
    }
    // mark it as used for the purging code
    (*item).loadsequence = (*frames).loadsequence;
    item
}

/// `R_SKINFRAME_LOAD_AVERAGE_COLORS`: red, green, blue weighted by alpha, without perfectly black pixels because that is
/// better for model skins, and the average alpha of all pixels.
struct Average {
    /// blue, green, red times alpha
    color: [u64; 3],
    /// alpha of the pixels that aren't black
    weight: u64,
    alpha: u64,
}

impl Average {
    fn result(self, count: c_int) -> [f32; 4] {
        // no pixels seen? even worse
        let weight = 255.0 * self.weight.max(1) as f64;
        let [b, g, r] = self.color.map(|c| (c as f64 / weight) as f32);
        [r, g, b, (self.alpha as f64 / (255.0 * count as f64)) as f32]
    }

    /// `n` pixels of this color
    #[inline(always)]
    fn add(&mut self, pixel: [u8; 4], n: u64) {
        let [b, g, r, a] = pixel.map(u64::from);
        self.alpha += a * n;
        if b | g | r != 0 {
            self.weight += a * n;
            for (sum, c) in self.color.iter_mut().zip([b, g, r]) {
                *sum += c * a * n;
            }
        }
    }

    fn of_pixels(pixels: &[[u8; 4]]) -> Average {
        let mut total = Average { color: [0; 3], weight: 0, alpha: 0 };
        // 32 bits are enough for the sums of this many
        for chunk in pixels.chunks(1 << 15) {
            let (mut b, mut g, mut r, mut w, mut all) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for &p in chunk {
                let a = p[3] as u32;
                all += a;
                // black pixels have no color to add, only their weight must be left out
                w += if u32::from_le_bytes(p) & 0xff_ffff != 0 { a } else { 0 };
                b += p[0] as u32 * a;
                g += p[1] as u32 * a;
                r += p[2] as u32 * a;
            }
            for (sum, c) in total.color.iter_mut().zip([b, g, r]) {
                *sum += c as u64;
            }
            total.weight += w as u64;
            total.alpha += all as u64;
        }
        total
    }

    /// counts each color first, so the size of the image hardly matters
    fn of_indices(indices: &[u8], palette: &[[u8; 4]; 256]) -> Average {
        let mut counts = [0u32; 256];
        for &i in indices {
            counts[i as usize] += 1;
        }
        let mut total = Average { color: [0; 3], weight: 0, alpha: 0 };
        for (&n, &color) in counts.iter().zip(palette) {
            total.add(color, n as u64);
        }
        total
    }
}

/// The average color of `count` BGRA pixels, or, if there is a palette, of `count` indices into it.
///
/// # Safety
/// `data` has `count` pixels or indices, `palette` is null or 256 colors.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_averagecolor(data: *const u8, count: c_int, palette: *const [[u8; 4]; 256], out: *mut [f32; 4]) {
    let n = count.max(0) as usize;
    let average = match palette.as_ref() {
        _ if n == 0 => Average { color: [0; 3], weight: 0, alpha: 0 },
        Some(palette) => Average::of_indices(core::slice::from_raw_parts(data, n), palette),
        None => Average::of_pixels(core::slice::from_raw_parts(data as *const [u8; 4], n)),
    };
    *out = average.result(count);
}

/// The alpha of `count` BGRA pixels on white, for fog on transparent textures.
///
/// # Safety
/// `from` and `to` have `count` pixels and don't overlap.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_fogmask(from: *const [u8; 4], to: *mut [u8; 4], count: c_int) {
    for i in 0..count.max(0) as usize {
        *to.add(i) = (u32::from_le_bytes(*from.add(i)) | 0xff_ffff).to_le_bytes();
    }
}
