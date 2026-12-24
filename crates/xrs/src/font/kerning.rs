// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Rudolf Polzer (divVerent), Wolfgang Bumiller (Blub\0) and Ashley Rose Hale (LadyHavoc)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/ft2.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Kerning: how far two characters move together. Pairs of the first 256 characters are in a table made when a size is
//! loaded; others are asked from FreeType, and the answers remembered (the C asks again for every drawn letter).

use super::size::{index_for_size, set_size, snap};
use super::types::*;
use core::ffi::{c_int, c_uint, c_ulong};
use core::ptr::null;

/// FT_KERNING_DEFAULT: in 1/64 pixels, rounded to whole pixels
const KERNING_DEFAULT: c_uint = 0;

/// Pairs that FreeType was asked for and that have no kerning, which are practically all (see `ask`). An entry is the
/// number of the size and both characters in one word, 0 if unused, so the table stays small.
struct Unkerned {
    /// the first maps of the sizes; their number is the index here + 1
    maps: [*const Map; 32],
    pairs: [u64; SLOTS],
}

const SLOTS: usize = 4096;
/// characters need 21 bits
const CHAR_BITS: u32 = 21;
static UNKERNED: MainThread<Unkerned> = MainThread::new(Unkerned { maps: [null(); 32], pairs: [0; SLOTS] });

impl Unkerned {
    /// The entry for a pair; 0 if it can't be remembered.
    #[inline(always)]
    fn entry(&mut self, map: *const Map, left: c_int, right: c_int) -> u64 {
        // an unused place is null and is taken
        let Some(size) = self.maps.iter().position(|&m| m == map || m.is_null()) else { return 0 };
        if (left | right) >> CHAR_BITS != 0 {
            return 0;
        }
        self.maps[size] = map;
        ((size as u64 + 1) << CHAR_BITS | left as u64) << CHAR_BITS | right as u64
    }
}

#[inline(always)]
fn slot(entry: u64) -> usize {
    (entry.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 52) as usize % SLOTS
}

/// called by lookup::forget
///
/// # Safety
/// On the main thread.
pub unsafe fn forget() {
    let u = UNKERNED.get();
    u.maps.fill(null());
    u.pairs.fill(0);
}

/// The table for the first 256 characters. FreeType has to be set to the size.
///
/// Many of these characters have no glyph of their own (control characters, and others in small fonts): they all get
/// the "missing" glyph, whose pairs are asked only once.
///
/// # Safety
/// `font` has a face, `map` is the first map of a size and `table` is all zeros.
pub unsafe fn load_table(font: *const Font, map: *const Map, table: &mut Kerning) {
    let face = (*font).face;
    let size = (*map).size;
    let mut glyphs = [0; 256];
    // the first character with the same glyph
    let mut first = [0; 256];
    for c in 0..256 {
        glyphs[c] = (ft().get_char_index)(face, c as c_ulong);
        first[c] = glyphs[..c].iter().position(|&g| g == glyphs[c]).unwrap_or(c);
    }
    for l in 0..256 {
        if first[l] != l {
            table.kerning[l] = table.kerning[first[l]];
            table.nonzero[l] = table.nonzero[first[l]];
            continue;
        }
        for r in 0..256 {
            let offset = if first[r] != r {
                table.kerning[l][first[r]]
            } else {
                let mut v = Vector { x: 0, y: 0 };
                if (ft().get_kerning)(face, glyphs[l], glyphs[r], KERNING_DEFAULT, &mut v) != 0 {
                    [0.0; 2]
                } else {
                    [v.x, v.y].map(|v| snap((v as f64 / 64.0 / size as f64) as f32, 1.0 / size))
                }
            };
            table.kerning[l][r] = offset;
            table.nonzero[l][r >> 6] |= ((offset[0].to_bits() | offset[1].to_bits() != 0) as u64) << (r & 63);
        }
    }
}

#[inline(always)]
unsafe fn put(offset: [f32; 2], outx: *mut f32, outy: *mut f32) {
    if !outx.is_null() {
        *outx = offset[0];
    }
    if !outy.is_null() {
        *outy = offset[1];
    }
}

/// Font_GetKerningForMap: the kerning of a pair at a loaded size. Returns false if there is none.
///
/// # Safety
/// `font` is loaded; `outx` and `outy` are null or valid.
#[cfg_attr(not(feature = "difftest"), export_name = "Font_GetKerningForMap")]
#[cfg_attr(feature = "difftest", export_name = "xrs_Font_GetKerningForMap")]
pub unsafe extern "C" fn kerning_for_map(
    font: *mut Font, map_index: c_int, _w: f32, _h: f32, left: c_int, right: c_int, outx: *mut f32, outy: *mut f32,
) -> bool {
    if !(*font).has_kerning || *env().kerning == 0 || map_index as c_uint >= MAX_FONT_SIZES as c_uint {
        return false;
    }
    let map = (*font).font_maps[map_index as usize];
    if map.is_null() {
        return false;
    }
    if (left as c_uint | right as c_uint) < 256 {
        let table = (*map).kerning;
        if table.is_null() {
            return false;
        }
        let (l, r) = (left as usize, right as usize);
        // the mask answers for most pairs, which saves a cache miss in the 512 KB table
        let nonzero = (*table).nonzero[l][r >> 6] >> (r & 63) & 1 != 0;
        put(if nonzero { (*table).kerning[l][r] } else { [0.0; 2] }, outx, outy);
        return true;
    }
    if left < 0 || right < 0 {
        // the C reads before the table
        return false;
    }
    let known = UNKERNED.get();
    let entry = known.entry(map, left, right);
    if entry != 0 && known.pairs[slot(entry)] == entry {
        return false;
    }
    match ask(font, map, left, right) {
        Some((true, offset)) => {
            put(offset, outx, outy);
            true
        }
        Some(_) => {
            known.pairs[slot(entry)] = entry;
            false
        }
        None => false,
    }
}

/// Asks FreeType. None if its size can't be set.
///
/// The C has the result the wrong way around: it uses the kerning if FreeType reports an error (which sets it to 0), and
/// ignores it otherwise. So text outside the first 256 characters has no kerning, on this client as on every other.
#[cold]
#[inline(never)]
unsafe fn ask(font: *mut Font, map: *const Map, left: c_int, right: c_int) -> Option<(bool, [f32; 2])> {
    let m = &*map;
    if !set_size(font, m.int_size, m.int_size) {
        (env().con_printf)(c"^1Failed to get kerning for %s\n".as_ptr(), (*font).name.as_ptr());
        return None;
    }
    let face = (*font).face;
    let glyph = |c: c_int| (ft().get_char_index)(face, c as c_ulong);
    let (l, r) = (glyph(left), glyph(right));
    let mut v = Vector { x: 0, y: 0 };
    let kerned = (ft().get_kerning)(face, l, r, KERNING_DEFAULT, &mut v) != 0;
    let snapped = |v, scale| snap((v as f64 * scale) as f32, 1.0 / m.size);
    Some((kerned, [snapped(v.x, m.sfx), snapped(v.y, m.sfy)]))
}

/// Font_GetKerningForSize: the kerning of a pair at the size closest to `h`
///
/// # Safety
/// As `kerning_for_map`.
#[cfg_attr(not(feature = "difftest"), export_name = "Font_GetKerningForSize")]
#[cfg_attr(feature = "difftest", export_name = "xrs_Font_GetKerningForSize")]
pub unsafe extern "C" fn kerning_for_size(font: *mut Font, w: f32, h: f32, left: c_int, right: c_int, outx: *mut f32, outy: *mut f32) -> bool {
    let index = index_for_size(font, h, core::ptr::null_mut(), core::ptr::null_mut());
    kerning_for_map(font, index, w, h, left, right, outx, outy)
}
