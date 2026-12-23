// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_brush.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Lightmaps: many small images in the file (or in image files next to it), merged into a few large textures. With
//! deluxemapping, every second one holds the directions light comes from instead of colors.

use super::faces::FACE;
use super::lump::*;
use core::ffi::{c_int, c_uchar};

/// width and height of the lightmaps in the file
const SIZE: usize = 128;
/// an RGB image
const LIGHTMAP: usize = SIZE * SIZE * 3;

/// xrs_q3externallightmaps_t of model_brush.c: BGRA images loaded from files. The first is `size` * `firstheight`, all
/// others `size` * `size`.
#[repr(C)]
pub struct ExternalLightmaps {
    pub pixels: *const *const c_uchar,
    pub count: c_int,
    pub size: c_int,
    pub firstheight: c_int,
}

/// where the images come from
enum Images<'a> {
    Internal(&'a [[u8; LIGHTMAP]]),
    /// (no Vec of slices: the upload may leave through Host_Error)
    External(&'a ExternalLightmaps),
}

impl ExternalLightmaps {
    /// the pixels of image `i`, which must exist
    unsafe fn image(&self, i: usize) -> &[[u8; 4]] {
        let height = if i == 0 { self.firstheight } else { self.size };
        core::slice::from_raw_parts(*self.pixels.add(i) as *const [u8; 4], self.size.max(0) as usize * height.max(0) as usize)
    }
}

impl Images<'_> {
    /// does an image have no light at all
    unsafe fn is_black(&self, i: usize) -> bool {
        match self {
            Images::Internal(images) => images[i].iter().all(|&c| c == 0),
            Images::External(images) => images.image(i).iter().all(|p| p[..3] == [0; 3]),
        }
    }

    /// Copies the start of a row of an image, as opaque BGRA.
    unsafe fn copy_row(&self, i: usize, row: usize, size: usize, out: &mut [[u8; 4]]) {
        match self {
            Images::Internal(images) => rgb_to_bgra(&images[i][row * SIZE * 3..], out),
            Images::External(images) => {
                let row = images.image(i).get(row * size..).unwrap_or(&[]);
                // (rows that a first image of another shape doesn't have are black)
                for (n, o) in out.iter_mut().enumerate() {
                    let p = row.get(n).copied().unwrap_or([0; 4]);
                    *o = [p[0], p[1], p[2], 255];
                }
            }
        }
    }
}

/// Copies pixels, turning RGB into BGRA with alpha 255. `inp` has at least as many pixels as `out`.
fn rgb_to_bgra(inp: &[u8], out: &mut [[u8; 4]]) {
    // four pixels (12 bytes) in three words at a time; each is r, g, b in the low bytes of a word, with b and r swapped
    // by reversing the bytes
    let pixel = |v: u32| (v.swap_bytes() >> 8 | 0xff00_0000).to_le_bytes();
    let n = out.len();
    let (out4, out1) = out.as_chunks_mut::<4>();
    let (inp12, _) = inp[..n * 3].as_chunks::<12>();
    for (o, i) in out4.iter_mut().zip(inp12) {
        let a = u64::from_le_bytes([i[0], i[1], i[2], i[3], i[4], i[5], i[6], i[7]]);
        let b = u32::from_le_bytes([i[8], i[9], i[10], i[11]]);
        *o = [pixel(a as u32), pixel((a >> 24) as u32), pixel((a >> 48) as u32 | b << 16), pixel(b >> 8)];
    }
    for (o, i) in out1.iter_mut().zip(inp[n / 4 * 12..].as_chunks::<3>().0) {
        *o = [i[2], i[1], i[0], 255];
    }
}

/// Is the map deluxemapped? Finds out from which lightmaps the faces use: colors are at even numbers. Returns also one
/// more than the last lightmap seen.
///
/// q3map2 sometimes (always?) makes an unused lightmap at the end, so this looks at what is actually used.
fn uses_even_only(faces: &[[u8; FACE]], count: c_int) -> (bool, c_int) {
    let mut end = 0;
    for f in faces {
        let j = int(f, 28);
        if j >= 0 {
            end = end.max(j.saturating_add(1));
            if j & 1 != 0 || j.saturating_add(1) >= count {
                return (false, end);
            }
        }
    }
    (true, end)
}

/// The rest of Mod_Q3BSP_LoadLightmaps after the C decided that there are lightmaps and loaded those in image files
/// (`external`, NULL if the lightmaps are in the file).
///
/// With an odd number of lightmaps in a map that says it is deluxemapped, the C writes past the end of its list of
/// textures for the last one; here it is left out. Images whose size isn't a power of two can run out of the merged
/// texture: what is outside is left out.
///
/// # Safety
/// `loader`, `lump` and `faceslump` valid, xrs_q3load_header was called; `external` NULL or valid, as its description
/// says.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_lightmaps(loader: *const Loader, lump: *const Lump, faceslump: *const Lump, external: *const ExternalLightmaps) {
    (*loader).run(|l| load_lightmaps(l, &*lump, &*faceslump, external.as_ref()))
}

unsafe fn load_lightmaps(l: &Loader, lump: &Lump, faceslump: &Lump, external: Option<&ExternalLightmaps>) -> Result {
    let model = l.model;
    let q3 = &raw mut (*model).brushq3;
    let (images, count, size) = match external {
        None => {
            let images = l.records::<LIGHTMAP>(lump, c"Mod_Q3BSP_LoadLightmaps: funny lump size in %s")?;
            (Images::Internal(images), images.len(), SIZE)
        }
        Some(e) => (Images::External(e), e.count.max(0) as usize, e.size.max(0) as usize),
    };
    (*q3).lightmapsize = size as c_int;
    (*q3).num_originallightmaps = count as c_int;

    // now check the surfaces to see if any of them index an odd numbered lightmap, if so this is not a deluxemapped
    // bsp file (autodetect only if the entities didn't say so)
    if !(*q3).deluxemapping {
        (*q3).deluxemapping = count & 1 == 0;
        (*q3).deluxemapping_modelspace = true;
        let mut end = 0;
        if (*q3).deluxemapping {
            ((*q3).deluxemapping, end) = uses_even_only(l.lump(faceslump).as_chunks::<FACE>().0, count as c_int);
        }
        // q3map2 sometimes (or always?) makes a second blank lightmap for no reason when only one lightmap is used,
        // and sometimes a deluxemap and two blank ones. So if only one is used and the second is black, the map is not
        // deluxemapped.
        if end == 1 && count > 1 && images.is_black(1) {
            (*q3).deluxemapping = false;
        }
    }
    let deluxe = (*q3).deluxemapping;
    (l.printf)(c"%s is %sdeluxemapped\n".as_ptr(), l.name(), if deluxe { c"" } else { c"not " }.as_ptr());

    // find the appropriate NxN dimensions to merge to, to avoid wasted space
    let realcount = count >> deluxe as u32;
    let mut goal = 128usize << l.mergepower.clamp(0, 6);
    goal = if goal >= size { goal.min(l.maxtexturesize.max(0) as usize) } else { size };
    while goal > size && goal * goal / 4 >= size * size * realcount {
        goal /= 2;
    }
    // (images larger than the largest texture get their own size, not less)
    let width = goal.max(size);
    let mut height = width;
    // choose non-square size (2x1 aspect) if only half the space is used; this really only happens when the entire set
    // fits in one texture, if there are multiple textures, we don't worry about shrinking the last one to fit, because
    // the driver prefers the same texture size on consecutive draw calls...
    if width * height / 2 >= size * size * realcount {
        height /= 2;
    }
    if size == 0 || width * height * 4 > c_int::MAX as usize {
        return map_error(c"Mod_Q3BSP_LoadLightmaps: lightmaps of %s have an unusable size");
    }

    // columns and rows of images in a texture, as powers of two
    let power = |total: usize| (0..).find(|&p| total <= size << p).unwrap_or(0);
    let (powerx, powery): (u32, u32) = (power(width), power(height));
    let powerxy = powerx + powery;
    let powerdxy = powerxy + deluxe as u32;
    (*q3).num_lightmapmergedwidthpower = powerx as c_int;
    (*q3).num_lightmapmergedheightpower = powery as c_int;
    (*q3).num_lightmapmergedwidthheightdeluxepower = powerdxy as c_int;
    let pertexture = 1usize << powerxy;
    let num_merged = realcount.div_ceil(pertexture);
    (*q3).num_mergedlightmaps = num_merged as c_int;
    (*q3).data_lightmaps = l.alloc(num_merged);
    if deluxe {
        (*q3).data_deluxemaps = l.alloc(num_merged);
    }
    if num_merged == 0 {
        return Ok(());
    }

    merge_and_upload(l, &images, count, realcount, size, [width, height], [powerx, powery], deluxe);
    Ok(())
}

/// Copies the images into textures and uploads them. The buffers are the engine's memory, as the upload may leave
/// through Host_Error.
#[allow(clippy::too_many_arguments)]
unsafe fn merge_and_upload(l: &Loader, images: &Images, count: usize, realcount: usize, size: usize, [width, height]: [usize; 2], [powerx, powery]: [u32; 2], deluxe: bool) {
    let q3 = &raw mut (*l.model).brushq3;
    let pixels = width * height;
    let colors: *mut [u8; 4] = l.alloc_temporary(pixels);
    let directions: *mut [u8; 4] = if deluxe { l.alloc_temporary(pixels) } else { core::ptr::null_mut() };
    for i in 0..count {
        let real = i >> deluxe as u32;
        let texture = real >> (powerx + powery);
        let (column, row) = (real & ((1 << powerx) - 1), real >> powerx & ((1 << powery) - 1));
        let direction = deluxe && i & 1 != 0;
        if !direction {
            (l.dprintf)(
                c"copying original lightmap %i (%ix%i) to %i (at %i,%i)\n".as_ptr(),
                i as c_int, size as c_int, size as c_int, texture as c_int, (column * size) as c_int, (row * size) as c_int,
            );
        }
        if real >= realcount {
            continue;
        }
        let buffer = if direction { directions } else { colors };
        let merged = core::slice::from_raw_parts_mut(buffer, pixels);
        for y in 0..size {
            let start = (row * size + y) * width + column * size;
            let end = (start + size).min(pixels);
            if let Some(out) = merged.get_mut(start..end) {
                images.copy_row(i, y, size, out);
            }
        }

        // upload texture if this was the last tile being written to the texture
        if (real + 1) & ((1 << (powerx + powery)) - 1) == 0 || real + 1 == realcount {
            let handle = (l.uploadlightmap)(texture as c_int, direction, width as c_int, height as c_int, buffer as *mut c_uchar);
            *(if direction { (*q3).data_deluxemaps } else { (*q3).data_lightmaps }).add(texture) = handle;
        }
    }
    l.free(directions);
    l.free(colors);
}
