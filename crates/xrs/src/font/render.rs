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
//! Font_LoadMap: renders a map of 256 characters, or of one for incremental maps, and makes its texture.

use super::glyph;
use super::lookup::forget;
use super::postprocess::{Padding, Postprocess};
use super::size::{search_size, set_size};
use super::types::*;
use crate::v4::c_int as to_int;
use core::ffi::{c_char, c_int, c_uint, c_ulong};
use core::mem::size_of;
use core::ptr::{addr_of_mut, null_mut};

static POSTPROCESS: MainThread<Postprocess> = MainThread::new(Postprocess::new());

/// Frees the postprocessing's memory.
///
/// # Safety
/// On the main thread.
pub unsafe fn reset() {
    *POSTPROCESS.get() = Postprocess::new();
}

/// The padding around the glyphs of a font at this size.
///
/// # Safety
/// `font` has settings.
pub unsafe fn padding(font: *const Font, size: f32) -> Padding {
    let pp = POSTPROCESS.get();
    let box_size = to_int(size * 2.0).max(0) as usize;
    pp.update(&*(*font).settings, box_size, box_size);
    pp.padding
}

/// Does the picture the font is made of have this character (of the first 256)? If so it isn't rendered (img_fontmap).
fn picture_has(ch: usize) -> bool {
    ch < 128
}

/// Renders the map with `ch` and adds it to the maps of `start` (for a new size, an empty map with only the size set).
/// Returns the map and, if wanted, the index of `ch` in it. If this fails `*outmap` isn't set.
///
/// # Safety
/// `font` is loaded, `start` is one of its sizes.
pub unsafe fn load_map(font: *mut Font, start: *mut Map, ch: c_int, outmap: &mut *mut Map, outmapch: Option<&mut c_int>, use_incmap: bool) -> bool {
    let e = env();
    let name = (*font).name.as_ptr();
    let incmap = (*start).incmap;
    // An incremental map has one character here, and is merged with others later.
    let chars = if use_incmap { 1 } else { CHARS_PER_LINE };
    let first = if !use_incmap {
        ch / CHARS_PER_MAP as c_int * CHARS_PER_MAP as c_int
    } else if incmap.is_null() {
        INCMAP_START
    } else {
        (*incmap).newmap_start
    };
    let flags = glyph::load_flags(&*(*font).settings);
    let size = (*start).size;

    if (*start).int_size < 0.0 {
        if (*font).image_font {
            (*start).int_size = size;
        } else {
            (*start).int_size = search_size(font, size);
            if (*start).int_size <= 0.0 {
                return false;
            }
            (e.con_dprintf)(c"Using size: %f for requested size %f\n".as_ptr(), (*start).int_size as f64, size as f64);
        }
    }
    let int_size = (*start).int_size;
    if !(*font).image_font && !set_size(font, int_size, int_size) {
        (e.con_printf)(c"^1ERROR: can't set sizes for font %s: %f\n".as_ptr(), name, size as f64);
        return false;
    }

    let cell = (*start).glyph_size.max(0) as usize;
    let width = cell * chars;
    let pitch = width * BYTES_PER_PIXEL;
    let datasize = width * pitch;
    // the C's int overflows for sizes above about 700
    if cell == 0 || datasize > c_int::MAX as usize {
        (e.con_printf)(c"^1ERROR: Failed to allocate memory for font %s size %g\n".as_ptr(), name, size as f64);
        return false;
    }

    forget();
    let map = alloc(size_of::<Map>()) as *mut Map;
    (*map).start = first;

    // The texture's name. The address of the first map makes it different from those of other fonts; for the first map
    // itself that is `start` on the stack of load_size, the same for all fonts, so equal fonts share that texture.
    let mut identifier = [0 as c_char; MAX_QPATH];
    (e.print)(identifier.as_mut_ptr(), MAX_QPATH, c"%s_%g_%p_%u".as_ptr(), name, int_size as f64, start, first as c_uint);
    let developer = *e.developer_font != 0;
    if developer {
        let megabytes = (*start).glyph_size as f64 * (256.0 * 4.0 / 1048576.0) * (*start).glyph_size as f64;
        (e.con_printf)(c"Generating font map %s (size: %.1f MB)\n".as_ptr(), identifier.as_ptr(), megabytes);
    }

    let pad = padding(font, size);
    (*map).size = size;
    (*map).int_size = int_size;
    (*map).glyph_size = (*start).glyph_size;
    (*map).sfx = (*start).sfx;
    (*map).sfy = (*start).sfy;

    let data = alloc(datasize) as *mut u8;
    if use_incmap {
        super::incmap::append(start, map);
    } else {
        // sorted by the first character
        let mut prev = start;
        while !(*prev).next.is_null() && (*(*prev).next).start < first {
            prev = (*prev).next;
        }
        (*map).next = (*prev).next;
        (*prev).next = map;
    }

    let image = core::slice::from_raw_parts_mut(data, datasize);
    // white, but transparent
    image.as_chunks_mut::<4>().0.fill([255, 255, 255, 0]);
    let from = if use_incmap { ch } else { first };
    for i in 0..chars * chars {
        let ch = from.wrapping_add(i as c_int);
        let (column, row) = (i % chars, i / chars);
        let base = (row * cell + pad.t) * pitch + (column * cell + pad.l) * BYTES_PER_PIXEL;
        if developer {
            (e.con_dprintf)(c"glyphinfo: ------------- GLYPH INFO -----------------\n".as_ptr());
        }
        (*map).glyphchars[i] = ch;
        // In the C these two cases never go on to the next character, and the game hangs.
        if (*font).image_font && ch == i as c_int && picture_has(i) {
            (*map).glyphs[i].image = true;
            continue;
        }
        let Some(glyph) = glyph::render(font, int_size, ch as c_ulong, flags) else {
            (e.con_dprintf)(c"failed to load glyph for char %lx from font %s\n".as_ptr(), ch as c_ulong, name);
            continue;
        };
        if !draw_glyph(font, &mut *map, &*glyph, image, base, pitch, ch, [column, row, chars], pad) {
            free(data);
            let mode = (*glyph).bitmap.pixel_mode as c_int;
            (e.con_printf)(c"^1ERROR: Unrecognized pixel mode for font %s size %f: %i\n".as_ptr(), name, size as f64, mode);
            return false;
        }
    }

    (*map).pic = (e.new_pic)(identifier.as_ptr(), width as c_int, width as c_int, data);
    if !(e.pic_loaded)((*map).pic) {
        // keep the map with its broken texture, or it would be rendered again every frame
        (e.con_printf)(c"^1ERROR: Failed to generate texture for font %s size %f map %lu\n".as_ptr(), name, size as f64, first as c_ulong);
        free(data);
        return false;
    }

    *outmap = map;
    if use_incmap {
        let mut index = 0;
        // this keeps the pixels until they are merged
        super::incmap::merge((*start).incmap, data, outmap, &mut index);
        if let Some(out) = outmapch {
            *out = index;
        }
    } else {
        free(data);
        if let Some(out) = outmapch {
            *out = ch.wrapping_sub(first);
        }
    }
    true
}

/// Pixels and metrics of glyph `ch`, in cell (column, row) of a map of `chars` * `chars`. False if FreeType's bitmap is of
/// an unknown kind.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_glyph(
    font: *mut Font, map: &mut Map, glyph: &GlyphSlot, image: &mut [u8], base: usize, pitch: usize, ch: c_int, [column, row, chars]: [usize; 3], pad: Padding,
) -> bool {
    let e = env();
    let bmp = &glyph.bitmap;
    let cell = map.glyph_size;
    let (padx, pady) = ((pad.l + pad.r) as c_int, (pad.t + pad.b) as c_int);
    let (mut w, mut h) = (bmp.width, bmp.rows);
    if w > cell - padx || h > cell - pady {
        (e.con_printf)(
            c"^3WARNING: Glyph %lu is too big in font %s, size %g: %i x %i\n".as_ptr(), ch as c_ulong, (*font).name.as_ptr(), map.size as f64, w, h,
        );
        if w > cell {
            w = cell - padx;
        }
        h = h.min(cell);
    }
    let (w, h) = (w.max(0) as usize, h.max(0) as usize);

    let developer = *e.developer_font != 0;
    if developer {
        match bmp.pixel_mode as c_int {
            1 => (e.con_dprintf)(c"glyphinfo:   Pixel Mode: MONO\n".as_ptr()),
            2 => (e.con_dprintf)(c"glyphinfo:   Pixel Mode: GRAY\n".as_ptr()),
            3 => (e.con_dprintf)(c"glyphinfo:   Pixel Mode: GRAY2\n".as_ptr()),
            4 => (e.con_dprintf)(c"glyphinfo:   Pixel Mode: GRAY4\n".as_ptr()),
            m => (e.con_dprintf)(c"glyphinfo:   Pixel Mode: Unknown: %i\n".as_ptr(), m),
        }
    }
    if !glyph::copy_bitmap(bmp, image, base, pitch, h) {
        return false;
    }
    POSTPROCESS.get().process(&*(*font).settings, image, base, pitch, w, h);

    let m = glyph::metrics(glyph, map, column, row, chars, pad);
    let slot = &mut map.glyphs[row * chars + column];
    slot.coords.copy_from_slice(&m[..8]);
    slot.advance_x = m[8];
    slot.advance_y = m[9];
    if developer {
        log_glyph(glyph, map.sfx, ch, column, row, &m.map(|v| v as f64), map.size);
    }
    true
}

/// the metrics, for developer_font
#[cold]
unsafe fn log_glyph(glyph: &GlyphSlot, sfx: f64, ch: c_int, column: usize, row: usize, m: &[f64; 10], size: f32) {
    let print = env().con_dprintf;
    let bearing = glyph.metrics[2] as f64 / 64.0 / size as f64;
    print(c"glyphinfo:   Glyph: %lu   at (%i, %i)\n".as_ptr(), ch as c_ulong, column as c_int, row as c_int);
    print(c"glyphinfo:   %f, %f, %lu\n".as_ptr(), bearing, sfx, glyph.metrics[2] as c_ulong);
    if (32..=128).contains(&ch) {
        print(c"glyphinfo:   Character: %c\n".as_ptr(), ch);
    }
    print(c"glyphinfo:   Vertex info:\n".as_ptr());
    print(c"glyphinfo:     X: ( %f  --  %f )\n".as_ptr(), m[4], m[5]);
    print(c"glyphinfo:     Y: ( %f  --  %f )\n".as_ptr(), m[6], m[7]);
    print(c"glyphinfo:   Texture info:\n".as_ptr());
    print(c"glyphinfo:     S: ( %f  --  %f )\n".as_ptr(), m[0], m[1]);
    print(c"glyphinfo:     T: ( %f  --  %f )\n".as_ptr(), m[2], m[3]);
    print(c"glyphinfo:   Advance: %f, %f\n".as_ptr(), m[8], m[9]);
}

/// UnloadMapChain: frees `map` and the maps after it. Maps before it can be kept.
///
/// # Safety
/// `map` is null or a map, and nothing points to these maps anymore.
pub unsafe fn unload_chain(mut map: *mut Map) {
    if map.is_null() {
        return;
    }
    forget();
    // only the first map of a size has these
    if !(*map).kerning.is_null() {
        free((*map).kerning);
    }
    let incmap = (*map).incmap;
    if !incmap.is_null() {
        let tiers = [addr_of_mut!((*incmap).data_tier1), addr_of_mut!((*incmap).data_tier2)];
        for data in tiers.iter().flat_map(|&t| *t).filter(|d| !d.is_null()) {
            free(data);
        }
        free(incmap);
    }
    while !map.is_null() {
        let next = core::mem::replace(&mut (*map).next, null_mut());
        free(map);
        map = next;
    }
}
