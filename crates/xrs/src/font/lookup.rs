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

//! Which map has a character. This runs for almost every drawn letter.
//!
//! Characters below 256 are in the first map of a size. For others the C walks the list of maps, and for the scripts
//! with incremental maps compares the character with every glyph rendered so far. Here a small table remembers what
//! these searches found. It is emptied whenever a map is added, merged or freed, so it never knows more than a search
//! would find.

use super::render::load_map;
use super::types::*;
use core::ffi::{c_char, c_int};
use core::ptr::null_mut;

/// blocks with so many characters that rendering 256 around a used one would mostly be waste: they get incremental maps
const BIG_BLOCKS: [(c_int, c_int); 5] = [
    (0x3400, 0x4DBF),     // CJK Unified Ideographs Extension A
    (0x4E00, 0x9FFF),     // CJK Unified Ideographs
    (0xAC00, 0xD7AF),     // Hangul Syllables
    (0xE000, 0xF8FF),     // Private Use Area
    (0x10000, 0x10FFFF),  // everything above
];

/// where a character of a size was last found, or for normal maps a block of 256, which is always one map
#[derive(Clone, Copy)]
struct Found {
    /// the first map of the size; null for an unused entry
    start: *const Map,
    map: *mut Map,
    /// the character, or the first one of the block
    ch: c_int,
    /// index in the map; of the block's first character 0
    index: u16,
    /// searched in the incremental maps?
    incmap: bool,
}

const SLOTS: usize = 512;
const UNUSED: Found = Found { start: null_mut(), map: null_mut(), ch: 0, index: 0, incmap: false };
static FOUND: MainThread<[Found; SLOTS]> = MainThread::new([UNUSED; SLOTS]);

/// Must be called before a map is added, merged or freed.
///
/// # Safety
/// On the main thread.
pub unsafe fn forget() {
    FOUND.get().fill(UNUSED);
    super::kerning::forget();
}

/// neighbouring characters and blocks get different slots, and sizes (12 KB apart or more) are spread
#[inline(always)]
fn slot(start: *const Map, ch: c_int) -> usize {
    (ch as usize ^ ch as usize >> 8 ^ (start as usize >> 4).wrapping_mul(0x9e37_79b1) >> 7) % SLOTS
}

#[inline]
fn is_big_block(ch: c_int) -> bool {
    ch >= BIG_BLOCKS[0].0 && BIG_BLOCKS.iter().any(|b| (b.0..=b.1).contains(&ch))
}

/// the map of the list from `map` that `ch` is in
unsafe fn search(mut map: *mut Map, ch: c_int) -> *mut Map {
    while !map.is_null() && (*map).start.wrapping_add(CHARS_PER_MAP as c_int) <= ch {
        map = (*map).next;
    }
    if !map.is_null() && (*map).start <= ch {
        map
    } else {
        null_mut()
    }
}

/// get_char_from_incmap: the map and index of `ch` in the incremental maps
unsafe fn search_incmaps(start: *mut Map, ch: c_int) -> Option<(*mut Map, usize)> {
    let incmap = (*start).incmap;
    if incmap.is_null() {
        return None;
    }
    let mut map = (*incmap).fontmap;
    while !map.is_null() {
        for (i, &c) in (*map).glyphchars.iter().enumerate() {
            if c == ch {
                return Some((map, i));
            }
            if c == 0 {
                // a map of 1 or 16 ends here
                break;
            }
        }
        map = (*map).next;
    }
    None
}

/// Font_MapForIndex: the first map of a size
///
/// # Safety
/// `font` is loaded.
#[cfg_attr(not(feature = "difftest"), export_name = "Font_MapForIndex")]
#[cfg_attr(feature = "difftest", export_name = "xrs_Font_MapForIndex")]
pub unsafe extern "C" fn map_for_index(font: *const Font, index: c_int) -> *mut Map {
    if (0..MAX_FONT_SIZES as c_int).contains(&index) {
        (*font).font_maps[index as usize]
    } else {
        null_mut()
    }
}

/// Font_GetMapForChar: finds or renders the map with a character, and the character's index in it. Returns false if that
/// failed; `*outmap` can be null then, and for characters below 256 if the size isn't loaded.
///
/// # Safety
/// `font` is loaded, the other pointers are valid.
#[cfg_attr(not(feature = "difftest"), export_name = "Font_GetMapForChar")]
#[cfg_attr(feature = "difftest", export_name = "xrs_Font_GetMapForChar")]
pub unsafe extern "C" fn get_map_for_char(font: *mut Font, map_index: c_int, ch: c_int, outmap: *mut *mut Map, outmapch: *mut c_int) -> bool {
    let start = map_for_index(font, map_index);
    if ch < CHARS_PER_MAP as c_int {
        // the C passes on negative characters, for which its caller reads before the map
        *outmapch = ch.max(0);
        *outmap = start;
        return true;
    }
    let incmap = is_big_block(ch) && *env().disable_incmaps != 1;
    let offset = if incmap { 0 } else { ch % CHARS_PER_MAP as c_int };
    let key = ch - offset;
    let found = &FOUND.get()[slot(start, key)];
    if found.ch == key && found.start == start as *const Map && found.incmap == incmap && !start.is_null() {
        *outmap = found.map;
        *outmapch = found.index as c_int + offset;
        return true;
    }
    search_or_load(font, start, ch, incmap, &mut *outmap, &mut *outmapch)
}

#[cold]
#[inline(never)]
unsafe fn search_or_load(font: *mut Font, start: *mut Map, ch: c_int, incmap: bool, outmap: &mut *mut Map, outmapch: &mut c_int) -> bool {
    *outmapch = if incmap { 0 } else { ch % CHARS_PER_MAP as c_int };
    if !start.is_null() {
        let found = if incmap {
            search_incmaps(start, ch)
        } else {
            let map = search(start, ch);
            (!map.is_null()).then_some((map, ch as usize % CHARS_PER_MAP))
        };
        if let Some((map, index)) = found {
            let (key, first) = if incmap { (ch, index) } else { (ch - index as c_int, 0) };
            FOUND.get()[slot(start, key)] = Found { start, map, ch: key, index: first as u16, incmap };
            *outmap = map;
            *outmapch = index as c_int;
            return true;
        }
        if load_map(font, start, ch, outmap, Some(outmapch), incmap) {
            return true;
        }
    }
    // Text drawing starts with ft2_oldstyle_map, a marker that isn't a map, and only checks for null: the C crashes there
    // when the first glyph it needs can't be rendered.
    if *outmap as usize == usize::MAX {
        *outmap = null_mut();
    }
    false
}

static LEGACY_ALERTED: MainThread<bool> = MainThread::new(false);

unsafe fn alert_legacy_font_api(name: *const c_char) {
    if !core::mem::replace(LEGACY_ALERTED.get(), true) {
        (env().con_dprintf)(
            c"^3Warning: You are using an legacy API '%s', which have certain limitations; please use 'Font_GetMapForChar' instead\n".as_ptr(),
            name,
        );
    }
}

/// Font_LoadMapForIndex: renders a map without looking for an existing one
///
/// # Safety
/// `font` is loaded, `outmap` valid.
#[cfg_attr(not(feature = "difftest"), export_name = "Font_LoadMapForIndex")]
#[cfg_attr(feature = "difftest", export_name = "xrs_Font_LoadMapForIndex")]
pub unsafe extern "C" fn load_map_for_index(font: *mut Font, map_index: c_int, ch: c_int, outmap: *mut *mut Map) -> bool {
    let start = map_for_index(font, map_index);
    if start.is_null() {
        return false;
    }
    alert_legacy_font_api(c"Font_LoadMapForIndex".as_ptr());
    load_map(font, start, ch, &mut *outmap, None, false)
}

/// FontMap_FindForChar: the map with a character, without incremental maps, or null
///
/// # Safety
/// `start` is null or the first map of a size.
#[cfg_attr(not(feature = "difftest"), export_name = "FontMap_FindForChar")]
#[cfg_attr(feature = "difftest", export_name = "xrs_FontMap_FindForChar")]
pub unsafe extern "C" fn find_for_char(start: *mut Map, ch: c_int) -> *mut Map {
    let mut map = start;
    while !map.is_null() && (*map).start.wrapping_add(CHARS_PER_MAP as c_int) <= ch {
        map = (*map).next;
    }
    if !map.is_null() && (*map).start > ch {
        return null_mut();
    }
    alert_legacy_font_api(c"FontMap_FindForChar".as_ptr());
    map
}
