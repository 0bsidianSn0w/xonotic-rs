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
//! Loading fonts: the file, its fallbacks, the requested sizes, and freeing all of it.

use super::render::{load_map, padding, unload_chain};
use super::size::{search_size, sized_face, virtual_to_real_size};
use super::types::*;
use super::{files, kerning};
use crate::sys::{dp_font_t, ft2_settings_t};
use crate::v4::c_int as to_int;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int, c_long, CStr};
use core::mem::{size_of, zeroed};
use core::ptr::{copy_nonoverlapping, null_mut};

const FACE_FLAG_KERNING: c_long = 1 << 6;
/// FT_OPEN_MEMORY
const OPEN_MEMORY: u32 = 1;

/// Font_Alloc: a font without anything in it, or null if FreeType isn't there
///
/// # Safety
/// On the main thread.
#[cfg_attr(not(feature = "difftest"), export_name = "Font_Alloc")]
#[cfg_attr(feature = "difftest", export_name = "xrs_Font_Alloc")]
pub unsafe extern "C" fn font_alloc() -> *mut Font {
    if (env().available)() {
        alloc(size_of::<Font>()) as *mut Font
    } else {
        null_mut()
    }
}

/// Font_LoadFont: loads `name` with the fallbacks, faces, sizes and settings of `dpfnt`, and sets `dpfnt`'s ft2. If the
/// font itself doesn't load but a fallback does, `name` is taken for a picture with the first 128 characters.
///
/// # Safety
/// `name` is NUL-terminated and `dpfnt` stays where it is as long as the font lives (or its settings are relinked). A font
/// it had before is not freed.
#[cfg_attr(not(feature = "difftest"), export_name = "Font_LoadFont")]
#[cfg_attr(feature = "difftest", export_name = "xrs_Font_LoadFont")]
pub unsafe extern "C" fn load_font(name: *const c_char, dpfnt: *mut dp_font_t) -> bool {
    let e = env();
    let d = &mut *dpfnt;
    d.ft2 = null_mut();
    let font = font_alloc();
    if font.is_null() {
        return false;
    }
    if load_file(name, d.req_face, &mut d.settings, font) {
        (*font).image_font = false;
    } else {
        if d.fallbacks.iter().all(|f| f[0] == 0) {
            free(font);
            return false;
        }
        copy_name(&mut (*font).name, name, c"Font_LoadFont");
        (*font).image_font = true;
        (*font).has_kerning = false;
    }

    let sizes = d.req_sizes.iter().take_while(|&&s| s >= 0.0);
    let mut last = font;
    for (i, fallback) in d.fallbacks.iter().enumerate() {
        let file = fallback.as_ptr();
        if *file == 0 {
            break;
        }
        let fb = font_alloc();
        if fb.is_null() {
            (e.con_printf)(c"^1Failed to allocate font for fallback %i of font %s\n".as_ptr(), i as c_int, name);
            break;
        }
        if !load_file(file, d.fallback_faces[i], &mut d.settings, fb) {
            if !picture_exists(file) {
                (e.con_printf)(c"^1Failed to load font %s for fallback %i of font %s\n".as_ptr(), file, i as c_int, name);
            }
            free(fb);
            continue;
        }
        let mut usable = 0;
        for &s in sizes.clone() {
            usable += load_size(fb, virtual_to_real_size(s), true) as c_int;
        }
        if usable == 0 {
            (e.con_printf)(c"^1Failed to allocate font for fallback %i of font %s\n".as_ptr(), i as c_int, name);
            unload_font(fb);
            free(fb);
            break;
        }
        (*last).next = fb;
        last = fb;
    }
    if last == font && (*font).image_font {
        free(font);
        return false;
    }

    let mut loaded = 0;
    for &s in sizes {
        loaded += load_size(font, virtual_to_real_size(s), false) as c_int;
    }
    if loaded == 0 {
        unload_font(font);
        free(font);
        return false;
    }
    d.ft2 = font as *mut _;
    true
}

/// is there a picture called `name`, so that a fallback that isn't a FreeType font is no mistake?
unsafe fn picture_exists(name: *const c_char) -> bool {
    [c".tga", c".png", c".jpg", c".pcx"].iter().any(|ext| {
        let mut path = [0 as c_char; 1024];
        (env().print)(path.as_mut_ptr(), path.len(), c"%s%s".as_ptr(), name, ext.as_ptr());
        !(env().file_exists)(path.as_ptr()).is_null()
    })
}

/// Font_LoadFile: loads a file (as named, or with .ttf, .otf or .pfb added; the latter with its .afm) into `font`
unsafe fn load_file(name: *const c_char, mut face: c_int, settings: *mut ft2_settings_t, font: *mut Font) -> bool {
    let e = env();
    font.write(zeroed());
    if !(e.open_library)() {
        if *e.disable_freetype == 0 {
            (e.con_printf)(c"^3WARNING: can't open load font %s\nYou need the FreeType2 DLL to load font files\n".as_ptr(), name);
        }
        return false;
    }
    let f = &mut *font;
    f.settings = settings;

    let len = bytes(name).len();
    let mut path = [0 as c_char; MAX_QPATH];
    if len + 5 > MAX_QPATH {
        (e.con_printf)(c"^3WARNING: too long font name. Cannot load this.\n".as_ptr());
        return false;
    }
    copy_nonoverlapping(name, path.as_mut_ptr(), len);
    let mut load = |ext: &CStr, size: &mut i64| {
        copy_nonoverlapping(ext.as_ptr(), path.as_mut_ptr().add(len), ext.count_bytes() + 1);
        files::load(path.as_ptr(), size)
    };
    let mut size = 0;
    let mut data = core::ptr::null();
    for ext in [c"", c".ttf", c".otf", c".pfb"] {
        data = load(ext, &mut size);
        if !data.is_null() {
            if ext == c".pfb" {
                let mut afm = Attachment { data: core::ptr::null(), size: 0 };
                afm.data = load(c".afm", &mut afm.size);
                if !afm.data.is_null() {
                    f.attachments = alloc(size_of::<Attachment>()) as *mut Attachment;
                    f.attachments.write(afm);
                    f.attachmentcount = 1;
                }
            }
            break;
        }
    }
    if data.is_null() {
        return false;
    }
    (e.con_dprintf)(c"Loading font %s face %i...\n".as_ptr(), path.as_ptr(), face);

    let open = |face: c_int, out: &mut *mut Face| (ft().new_memory_face)(*e.library, data, size as c_long, face as c_long, out);
    let mut status = open(face, &mut f.face);
    if status != 0 && face != 0 {
        (e.con_printf)(c"^1Failed to load face %i of %s. Falling back to face 0\n".as_ptr(), face, name);
        face = 0;
        status = open(face, &mut f.face);
    }
    f.data = data;
    if status != 0 {
        (e.con_printf)(c"^1ERROR: can't create face for %s\nError %i\n".as_ptr(), name, status);
        unload_font(font);
        return false;
    }

    for i in 0..f.attachmentcount {
        let a = *f.attachments.add(i);
        let mut args: OpenArgs = zeroed();
        args.flags = OPEN_MEMORY;
        args.memory_base = a.data;
        args.memory_size = a.size as c_long;
        if (ft().attach_stream)(f.face, &mut args) != 0 {
            (e.con_printf)(c"^1Failed to add attachment %u to %s\n".as_ptr(), i as u32, f.name.as_ptr());
        }
    }
    copy_name(&mut f.name, name, c"Font_LoadFile");
    f.image_font = false;
    f.has_kerning = (*f.face).face_flags & FACE_FLAG_KERNING != 0;
    true
}

/// CeilPowerOf2
fn power_of_two(v: c_int) -> c_int {
    (v.max(1) as u32).checked_next_power_of_two().unwrap_or(0) as c_int
}

/// Font_LoadSize: renders the first map at `size` pixels, and loads its kerning. With `check_only` it only finds out if
/// the font has this size. If rendering fails the whole font is unloaded.
#[inline(never)]
unsafe fn load_size(font: *mut Font, size: f32, check_only: bool) -> bool {
    // anything odd, and 0, is the default size
    let size = if size > 0.001 && size < 1000.0 { size } else { 16.0 };
    if size < 2.0 {
        return false;
    }
    let maps = &mut (*font).font_maps;
    let Some(index) = maps.iter().position(|&m| m.is_null() || (*m).size == size) else { return false };
    if !maps[index].is_null() {
        return true;
    }
    if check_only {
        return !sized_face(font).is_null() && search_size(font, size) > 0.0;
    }

    let e = env();
    let pad = padding(font, size);
    // only the start of the list; its address is part of the texture's name, see load_map
    let mut start: Map = zeroed();
    start.size = size;
    start.glyph_size = to_int(size * 2.0 + (pad.l + pad.r).max(pad.t + pad.b) as f32);
    if *e.nonpoweroftwo == 0 {
        start.glyph_size = power_of_two(start.glyph_size);
    }
    start.sfx = (1.0 / 64.0) / size as f64;
    start.sfy = start.sfx;
    // load_map has to search
    start.int_size = -1.0;
    let mut map = null_mut();
    if !load_map(font, &mut start, 0, &mut map, None, false) {
        (e.con_printf)(c"^1ERROR: can't load the first character map for %s\nThis is fatal\n".as_ptr(), (*font).name.as_ptr());
        unload_font(font);
        return false;
    }
    (*font).font_maps[index] = start.next;
    if (*font).has_kerning {
        (*map).kerning = alloc(size_of::<Kerning>()) as *mut Kerning;
        kerning::load_table(font, map, &mut *(*map).kerning);
    }
    true
}

/// Font_UnloadFont: frees what a font and its fallbacks have, but not the font itself
///
/// # Safety
/// `font` came from `font_alloc`; its maps aren't used anymore.
#[cfg_attr(not(feature = "difftest"), export_name = "Font_UnloadFont")]
#[cfg_attr(feature = "difftest", export_name = "xrs_Font_UnloadFont")]
pub unsafe extern "C" fn unload_font(font: *mut Font) {
    let f = &mut *font;
    if !f.next.is_null() {
        unload_font(f.next);
    }
    if !f.attachments.is_null() {
        for i in 0..f.attachmentcount {
            files::free_file((*f.attachments.add(i)).data);
        }
        free(f.attachments);
        f.attachmentcount = 0;
        f.attachments = null_mut();
    }
    for map in &mut f.font_maps {
        unload_chain(core::mem::replace(map, null_mut()));
    }
    if (env().available)() && !f.face.is_null() {
        (ft().done_face)(f.face);
        f.face = null_mut();
    }
    if !f.data.is_null() {
        files::free_file(f.data);
        f.data = null_mut();
    }
}

/// The part of Font_CloseLibrary that concerns the port: forgets everything in the fonts' memory pool, which the C frees
/// next.
///
/// # Safety
/// All fonts are unloaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_font_close() {
    files::free_all();
    super::lookup::forget();
    super::render::reset();
}

