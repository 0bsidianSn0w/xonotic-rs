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

//! Font sizes: which loaded size a text gets, and setting the size of a FreeType face.
//! Incremental maps. Of a script with thousands of characters only the used ones are rendered, each into a texture of its
//! own first. 16 of them are merged into a line (tier 1) and 16 lines into a full map (tier 2), so the list of maps is:
//! full maps, up to 15 lines, up to 15 single glyphs.

use super::render::unload_chain;
use super::types::*;
use core::ffi::c_int;
use core::mem::size_of;
use core::ptr::{copy_nonoverlapping, null_mut};

/// characters per line, and lines per map
const N: usize = CHARS_PER_LINE;

/// Adds a new map at the end of the incremental maps of a size; the first one creates them.
///
/// # Safety
/// `start` is the first map of a size, `map` is new.
pub unsafe fn append(start: *mut Map, map: *mut Map) {
    if (*start).incmap.is_null() {
        let incmap = alloc(size_of::<IncMap>()) as *mut IncMap;
        (*incmap).fontmap = map;
        (*incmap).newmap_start = INCMAP_START;
        (*start).incmap = incmap;
        return;
    }
    let mut last = (*(*start).incmap).fontmap;
    while !(*last).next.is_null() {
        last = (*last).next;
    }
    (*last).next = map;
}

/// the map `n` after the first
unsafe fn nth(incmap: *const IncMap, n: usize) -> *mut Map {
    let mut map = (*incmap).fontmap;
    for _ in 0..n {
        map = (*map).next;
    }
    map
}

/// merge_single_map and transform_glyph_coords: moves a glyph to another map, whose texture has this one's as part
/// `part` of 16 next to (`down` false) or below (true) each other
unsafe fn move_glyph(to: *mut Map, to_index: usize, from: *const Map, from_index: usize, part: usize, down: bool) {
    // the maps can be the same
    let mut coords = (*from).glyphs[from_index].coords;
    let shift = part as f32 / N as f32;
    let scale = 1.0 / N as f32;
    // txmin txmax tymin tymax; the C also computes * 1 + 0 for the other two, which only changes -0
    let (moved, kept) = if down { (2..4, 0..2) } else { (0..2, 2..4) };
    for c in &mut coords[moved] {
        *c = *c * scale + shift;
    }
    for c in &mut coords[kept] {
        *c += 0.0;
    }
    let old = &(*from).glyphs[from_index];
    let (image, advance_x, advance_y) = (old.image, old.advance_x, old.advance_y);
    let new = &mut (*to).glyphs[to_index];
    new.image = image;
    new.coords = coords;
    new.advance_x = advance_x;
    new.advance_y = advance_y;
    let ch = (*from).glyphchars[from_index];
    (*to).glyphchars[to_index] = ch;
}

/// incmap_post_process: takes over the pixels of the new, last map and merges maps when there are 16 glyphs or lines. Then
/// `*outmap` and `*outmapch` are where the new glyph is now.
///
/// # Safety
/// `incmap` has the new map appended, `data` its pixels from `alloc`.
pub unsafe fn merge(incmap: *mut IncMap, data: *mut u8, outmap: &mut *mut Map, outmapch: &mut c_int) {
    let inc = &mut *incmap;
    let index = inc.charcount as usize;
    let cell = (*inc.fontmap).glyph_size as usize;
    let line = inc.tier1_merged as usize;
    inc.data_tier1[index % N] = data;

    if index % N == N - 1 {
        // glyphs next to each other: a row of the line is a row of each glyph
        let pitch = cell * BYTES_PER_PIXEL;
        let at = (inc.tier2_merged + inc.tier1_merged) as usize;
        let target = nth(incmap, at);
        let pixels = alloc(pitch * cell * N) as *mut u8;
        let mut map = target;
        for i in 0..N {
            let glyph = core::mem::replace(&mut inc.data_tier1[i], null_mut());
            if glyph.is_null() || map.is_null() {
                continue;
            }
            for y in 0..cell {
                copy_nonoverlapping(glyph.add(y * pitch), pixels.add((y * N + i) * pitch), pitch);
            }
            free(glyph);
            move_glyph(target, i, map, 0, i, false);
            map = (*map).next;
        }
        replace(target, cell * N, cell, pixels);
        inc.data_tier2[line] = pixels;
        inc.tier1_merged = (inc.tier1_merged + 1) % N as c_int;
        inc.newmap_start = INCMAP_START + at as c_int + 1;
        *outmap = target;
        *outmapch = N as c_int - 1;
    }
    if index % (N * N) == N * N - 1 {
        // lines below each other
        let size = cell * N * BYTES_PER_PIXEL * cell;
        let at = inc.tier2_merged as usize;
        let target = nth(incmap, at);
        let pixels = alloc(size * N) as *mut u8;
        let mut map = target;
        for i in 0..N {
            let line = core::mem::replace(&mut inc.data_tier2[i], null_mut());
            if line.is_null() || map.is_null() {
                continue;
            }
            copy_nonoverlapping(line, pixels.add(i * size), size);
            free(line);
            for j in 0..N {
                move_glyph(target, i * N + j, map, j, i, true);
            }
            map = (*map).next;
        }
        replace(target, cell * N, cell * N, pixels);
        free(pixels);
        inc.tier2_merged += 1;
        inc.newmap_start = INCMAP_START + at as c_int + 1;
        *outmap = target;
        *outmapch = CHARS_PER_MAP as c_int - 1;
    }
    inc.charcount += 1;
    inc.newmap_start += 1;
}

/// gives `target` the merged texture, under its old name, and removes the maps after it
unsafe fn replace(target: *mut Map, width: usize, height: usize, pixels: *mut u8) {
    let e = env();
    (*target).pic = (e.new_pic)((e.pic_name)((*target).pic), width as c_int, height as c_int, pixels);
    unload_chain((*target).next);
    (*target).next = null_mut();
}
