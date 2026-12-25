// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), David Knapp (Cloudwalk)
// and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_draw.c (LoadFont, LoadFont_f) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The table of fonts, and loading a font: its FreeType side (ft2.c), its picture for the classic characters with
//! their widths, and the loadfont command.

use super::font::{read_arguments, read_widths};
use super::pics::{env, xrs_draw2d_cachepic, xrs_draw2d_isloaded, FAILONMISSING, MAX_QPATH, NEAREST, NOCOMPRESSION, QUIET};
use crate::sys::{dp_font_t, ft2_font_s};
use crate::text::FontMap;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int, c_uint, c_void, CStr};
use core::ptr::null_mut;

const MAX_FONT_SIZES: usize = 16;

/// `dp_fonts_t`
#[repr(C)]
pub struct Fonts {
    f: *mut dp_font_t,
    maxsize: c_int,
}

/// `xrs_fontenv_t` of gl_draw.c: the fonts, and what loading them needs
#[repr(C)]
pub struct FontEnv {
    fonts: *mut Fonts,
    /// NULL while the renderer is not started
    texturepool: *const *mut c_void,
    /// for the wrapped lines the console remembers, and what makes it wrap them again
    generation: *mut c_uint,
    con_linewidth: *mut c_int,
    com_token: *mut c_char,
    com_token_len: *mut c_uint,
    // cvars
    nearest_conchars: *const c_int,
    always_reload: *const c_int,
    developer_font: *const c_int,
    antialias: *const c_int,
    hinting: *const c_int,
    outline: *const f32,
    blur: *const f32,
    /// x, y and z
    shadow: [*const f32; 3],
    /// Font_LoadFont, Font_MapForIndex, Font_SnapTo
    load: unsafe extern "C" fn(name: *const c_char, font: *mut dp_font_t) -> bool,
    map: unsafe extern "C" fn(font: *mut ft2_font_s, index: c_int) -> *mut FontMap,
    snap: unsafe extern "C" fn(value: f32, width: f32) -> f32,
    /// frees a font of FreeType
    unload: unsafe extern "C" fn(*mut ft2_font_s),
    /// FS_LoadFile into temporary memory
    load_file: unsafe extern "C" fn(*const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    /// makes room for more fonts, which moves them
    grow: unsafe extern "C" fn(),
}
unsafe impl Sync for FontEnv {}

extern "C" {
    static xrs_draw2d_fontenv: FontEnv;
}

fn fontenv() -> &'static FontEnv {
    // SAFETY: a constant of gl_draw.c
    unsafe { &*(&raw const xrs_draw2d_fontenv) }
}

unsafe fn copy<const N: usize>(to: &mut [c_char; N], from: *const c_char, who: &CStr) {
    (env().strlcpy)(to.as_mut_ptr(), from, N, who.as_ptr(), 0);
}

/// LoadFont. Without `over`, a font that has a file already keeps it and its settings.
///
/// # Safety
/// `font` is in the table; `name` a string.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_loadfont(over: bool, name: *const c_char, font: *mut dp_font_t, scale: f32, voffset: f32) {
    let e = fontenv();
    let f = &mut *font;
    *e.generation = (*e.generation).wrapping_add(1);
    if over || f.texpath[0] == 0 {
        copy(&mut f.texpath, name, c"LoadFont");
        // the settings are those of when the font is first loaded
        let s = &mut f.settings;
        (s.scale, s.voffset) = (scale, voffset);
        (s.antialias, s.hinting) = (*e.antialias, *e.hinting);
        (s.outline, s.blur) = (*e.outline, *e.blur);
        [s.shadowx, s.shadowy, s.shadowz] = e.shadow.map(|v| *v);
    }
    // fix bad scale
    if f.settings.scale <= 0.0 {
        f.settings.scale = 1.0;
    }
    if (*e.texturepool).is_null() {
        return; // before gl_draw_start, so will be loaded later
    }

    let ft2 = core::mem::replace(&mut f.ft2, null_mut());
    if !ft2.is_null() {
        (e.unload)(ft2);
    }
    if f.req_face != -1 && !(e.load)(f.texpath.as_ptr(), font) {
        (env().con_dprintf)(c"Failed to load font-file for '%s', it will not support as many characters.\n".as_ptr(), f.texpath.as_ptr());
    }

    let picture = load_picture(e, f);
    f.width_of = [1.0; 256];
    let mut widthfile = [0 as c_char; MAX_QPATH];
    width_file(&mut widthfile, picture);
    let text = (e.load_file)(widthfile.as_ptr());
    if !text.is_null() {
        let complete = read_widths(text, e.com_token, e.com_token_len, &mut f.width_of, &mut f.settings.scale);
        (e.free)(text as *mut c_void);
        if !complete {
            return;
        }
    }
    if !f.ft2.is_null() {
        for i in 0..MAX_FONT_SIZES {
            let map = (e.map)(f.ft2, i as c_int);
            if map.is_null() {
                break;
            }
            let snapwidth = 1.0 / (*map).size;
            for (to, &width) in f.width_of_ft2[i].iter_mut().zip(&f.width_of) {
                *to = (e.snap)(width, snapwidth);
            }
        }
    }
    // (a NaN gives way to the next)
    let widest = f.width_of[1..].iter().fold(f.width_of[0], |a, &b| if a > b { a } else { b });
    // fix up maxwidth for overlap
    f.maxwidth = widest * f.settings.scale;

    if font == (*e.fonts).f.add(1) {
        *e.con_linewidth = -1; // rewrap console in next frame
    }
}

/// Finds the font's picture of the classic characters: that of its file, of a fallback, or conchars. Returns its name.
unsafe fn load_picture(e: &FontEnv, f: &mut dp_font_t) -> *const c_char {
    let nearest = if *e.nearest_conchars != 0 { NEAREST } else { 0 };
    let optional = QUIET | NOCOMPRESSION | FAILONMISSING;
    let mut load = |name: *const c_char, flags: c_uint| {
        let pic = xrs_draw2d_cachepic(name, flags | nearest);
        f.pic = pic as *mut _;
        pic
    };
    let name = f.texpath.as_ptr();
    let mut pic = load(name, optional);
    if xrs_draw2d_isloaded(pic) {
        return name;
    }
    let mut fallbacks = f.fallbacks.iter();
    let mut next = fallbacks.next();
    while let Some(fallback) = next.filter(|n| n[0] != 0) {
        pic = load(fallback.as_ptr(), optional);
        if xrs_draw2d_isloaded(pic) {
            return fallback.as_ptr();
        }
        next = fallbacks.next();
    }
    // As in the C, the last one gets another try, but has no name then.
    if xrs_draw2d_isloaded(pic) {
        return c"".as_ptr();
    }
    load(c"gfx/conchars".as_ptr(), NOCOMPRESSION);
    c"gfx/conchars".as_ptr()
}

/// name.width, cut off if it is too long
unsafe fn width_file(out: &mut [c_char; MAX_QPATH], name: *const c_char) {
    let all = bytes(name).iter().chain(b".width");
    for (o, &c) in out[..MAX_QPATH - 1].iter_mut().zip(all) {
        *o = c as c_char;
    }
}

/// FindFont: the font with this title, or one that has got it now, or NULL
///
/// # Safety
/// `title` is a string. The table may move if `new`.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_findfont(title: *const c_char, new: bool) -> *mut dp_font_t {
    let e = fontenv();
    let fonts = &*e.fonts;
    let find = |title: &[u8]| {
        let all = core::slice::from_raw_parts_mut(fonts.f, fonts.maxsize.max(0) as usize);
        all.iter_mut().find(|f| bytes(f.title.as_ptr()) == title).map(|f| f as *mut dp_font_t)
    };
    if let Some(f) = find(bytes(title)) {
        return f;
    }
    if !new {
        return null_mut();
    }
    let font = find(b"").unwrap_or_else(|| {
        let old = (*e.fonts).maxsize;
        if *e.developer_font != 0 {
            (env().con_printf)(c"FindFont: enlarging fonts buffer (%i -> %i)\n".as_ptr(), old, old + 8);
        }
        (e.grow)();
        (*e.fonts).f.add(old as usize)
    });
    copy(&mut (*font).title, title, c"FindFont");
    font
}

const USAGE: &CStr = c"A font can simply be gfx/tgafile, or alternatively you\n\
can specify multiple fonts and faces\n\
Like this: gfx/vera-sans:2,gfx/fallback:1\n\
to load face 2 of the font gfx/vera-sans and use face 1\n\
of gfx/fallback as fallback font.\n\
You can also specify a list of font sizes to load, like this:\n\
loadfont console gfx/conchars,gfx/fallback 8 12 16 24 32\n\
In many cases, 8 12 16 24 32 should be a good choice.\n\
custom switches:\n\
\x20scale x : scale all characters by this amount when rendering (doesnt change line height)\n\
\x20voffset x : offset all chars vertical when rendering, this is multiplied to character height\n";

/// LoadFont_f: "loadfont name [file...] [custom switches] [sizes...]"
///
/// # Safety
/// `argv` are the `argc` words of `cmdline`, all strings.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_loadfont_f(argc: c_int, argv: *const *const c_char, cmdline: *const c_char) {
    let e = fontenv();
    if argc < 2 {
        (env().con_printf)(c"Available font commands:\n".as_ptr());
        for f in core::slice::from_raw_parts((*e.fonts).f, (*e.fonts).maxsize.max(0) as usize) {
            if f.title[0] != 0 {
                (env().con_printf)(c"  loadfont %s gfx/tgafile[...] [custom switches] [sizes...]\n".as_ptr(), f.title.as_ptr());
            }
        }
        (env().con_printf)(USAGE.as_ptr());
        return;
    }
    let title = *argv.add(1);
    let font = xrs_draw2d_findfont(title, true);
    if bytes(cmdline) == bytes((*font).cmdline.as_ptr()) && *e.always_reload == 0 {
        (env().con_dprintf)(c"LoadFont: font %s is unchanged\n".as_ptr(), title);
        return;
    }
    copy(&mut (*font).cmdline, cmdline, c"LoadFont_f");
    let files = if argc < 3 { c"gfx/conchars".as_ptr() } else { *argv.add(2) };
    let (mut mainfont, mut scale, mut voffset) = ([0; MAX_QPATH], 1.0, 0.0);
    read_arguments(font, files, argc, argv, &mut mainfont, &mut scale, &mut voffset);
    xrs_draw2d_loadfont(true, mainfont.as_ptr(), font, scale, voffset);
}

/// The fonts at the start: their names, and the file of the first.
///
/// # Safety
/// The table has its first size and is full of zeroes.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_namefonts() {
    const NAMES: [&CStr; 8] = [c"default", c"console", c"sbar", c"notify", c"chat", c"centerprint", c"infobar", c"menu"];
    let fonts = &*fontenv().fonts;
    let fonts = core::slice::from_raw_parts_mut(fonts.f, fonts.maxsize.max(0) as usize);
    for (i, f) in fonts.iter_mut().enumerate() {
        match NAMES.get(i) {
            Some(name) => copy(&mut f.title, name.as_ptr(), c"GL_Draw_Init"),
            None => {
                // for the user
                let name = format!("user{}\0", i - NAMES.len());
                copy(&mut f.title, name.as_ptr() as *const c_char, c"GL_Draw_Init");
            }
        }
    }
    copy(&mut fonts[0].texpath, c"gfx/conchars".as_ptr(), c"GL_Draw_Init");
}

/// The fonts part of gl_draw_start: loads all that have a name.
///
/// # Safety
/// The renderer is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_draw2d_loadfonts() {
    let fonts = fontenv().fonts;
    let mut i = 0;
    while i < (*fonts).maxsize {
        let font = (*fonts).f.add(i as usize);
        if (*font).title[0] != 0 {
            const PREFIX: [c_char; 9] = {
                let (mut to, mut i) = ([0; 9], 0);
                while i < 9 {
                    to[i] = b"gfx/font_"[i] as c_char;
                    i += 1;
                }
                to
            };
            let mut full = [0 as c_char; PREFIX.len() + MAX_QPATH];
            full[..PREFIX.len()].copy_from_slice(&PREFIX);
            full[PREFIX.len()..].copy_from_slice(&(*font).title);
            xrs_draw2d_loadfont(false, full.as_ptr(), font, 1.0, 0.0);
        }
        i += 1;
    }
}
