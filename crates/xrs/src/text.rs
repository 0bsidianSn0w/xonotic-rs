// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_draw.c and engine/common.c (COM_Wordwrap) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Text layout and drawing (replaces DrawQ_TextWidth_UntilWidth_TrackColors_Scale and DrawQ_String_Scale
//! in engine/gl_draw.c, behind every text width and every string the HUD, menu, console and
//! CSQC draw). Exact: the same float math in the same order (the shadow offset in double, as the C), the same
//! calls into the FreeType side (ft2.c) with the same arguments, the same mesh, and the C's quirks (the length
//! the width reports after an unrecognized color code, U+E000 not mapped to 0 there).
//!
//! Drawing differs from the C in one way that can't be seen: the C looks the font texture up in the UI mesh for
//! every glyph (a strcmp over all its textures, which are kilobytes apart). Here the string remembers its last
//! pictures, and draw2d/mesh.rs where each was in the list; a lookup that finds its texture changes nothing, and textures in that list are unique and never
//! removed, so the result is the same texture. The surface is batched as Mod_Mesh_AddSurface does.

use crate::draw2d::mesh::{self, Corner};
use crate::draw2d::pics::{Pic, TEXF_ALPHA, TEXF_CLAMP};
use crate::sys::{dp_font_t, ft2_font_s, model_t, msurface_t};
use crate::utf8::getnchar_macro;
use core::ffi::{c_char, c_int, c_void};
use core::ptr::null_mut;

/// glyph_slot_t of engine/ft2_fontdefs.h (gl_draw.c checks the layout)
#[repr(C)]
pub struct Glyph {
    pub image: bool,
    pub coords: [f32; 8],
    pub advance_x: f32,
    pub advance_y: f32,
}

/// the start of struct ft2_font_map_s of engine/ft2_fontdefs.h, up to the glyphs (gl_draw.c checks it)
#[repr(C)]
pub struct FontMap {
    pub start: u32,
    pub size: f32,
    pub int_size: f32,
    pub glyph_size: c_int,
    pub next: *mut FontMap,
    pub pic: *mut Pic,
    pub static_tex: bool,
    pub glyphs: [Glyph; 256],
}

const _: () = assert!(core::mem::size_of::<Glyph>() == 44 && core::mem::offset_of!(Glyph, advance_x) == 36);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::offset_of!(FontMap, glyphs) == 36);

/// ft2_oldstyle_map: the marker for "the last character came from the old-style width table"
const OLDSTYLE: *mut FontMap = usize::MAX as *mut FontMap;
const STRING_COLOR_DEFAULT: c_int = 7;

extern "C" {
    fn Font_IndexForSize(font: *mut ft2_font_s, size: f32, outw: *mut f32, outh: *mut f32) -> c_int;
    fn Font_MapForIndex(font: *mut ft2_font_s, index: c_int) -> *mut FontMap;
    fn Font_GetMapForChar(font: *mut ft2_font_s, map_index: c_int, ch: u32, outmap: *mut *mut FontMap, outmapch: *mut c_int) -> bool;
    static mut DrawQ_Color: [f32; 4];
    static string_colors: [[f32; 4]; 10];
    fn Font_GetKerningForMap(font: *mut ft2_font_s, map_index: c_int, w: f32, h: f32, left: u32, right: u32, outx: *mut f32, outy: *mut f32) -> bool;
}

/// RGBstring_to_colorindex: the three hex digits after ^x, as the color index 0x1RGBf, or 0 if one isn't hex
#[inline]
unsafe fn rgb_colorindex(mut s: *const u8) -> c_int {
    let mut ind: c_int = 1 << 4;
    loop {
        let c = *s;
        if c.is_ascii_digit() {
            ind |= (c - b'0') as c_int;
        } else {
            let l = c.to_ascii_lowercase();
            if (b'a'..=b'f').contains(&l) {
                ind |= l as c_int - 87;
            } else {
                return 0;
            }
        }
        s = s.add(1);
        ind <<= 4;
        if ind & 0x10000 != 0 {
            return ind | 0xf;
        }
    }
}

/// DrawQ_GetTextColor: a color index (0-9, or 0x1RGBA with 4 bits each) times the base color, with r_textcontrast and
/// r_textbrightness; for a shadow, black with the alpha the text's brightness asks for. The C reads past its table for
/// other indices, here they are the default color.
unsafe fn textcolor(p: &DrawString, index: c_int, shadow: bool) -> [f32; 4] {
    let c = if index & 0x10000 != 0 {
        [12, 8, 4, 0].map(|shift| (((index >> shift) & 0xf) as f64 / 15.0) as f32)
    } else {
        let colors = &*core::ptr::addr_of!(string_colors);
        *colors.get(index as usize).unwrap_or(&colors[STRING_COLOR_DEFAULT as usize])
    };
    let channel = |c: f32, base: f32| c * base * p.contrast + p.brightness;
    let (r, g, b, a) = (channel(c[0], p.basered), channel(c[1], p.basegreen), channel(c[2], p.baseblue), c[3] * p.basealpha);
    if !shadow {
        return [r, g, b, a];
    }
    let shadowalpha = ((r + g + b) as f64 * 0.8) as f32;
    let shadowalpha = if shadowalpha >= 0.0 {
        if shadowalpha < 1.0 { shadowalpha } else { 1.0 }
    } else {
        0.0
    };
    [0.0, 0.0, 0.0, a * shadowalpha]
}

/// DrawQ_TextWidth_UntilWidth_TrackColors_Scale. Always counts at least one character if `maxwidth` <= 0.
///
/// # Safety
/// `text` NUL-terminated or `*maxlen` bytes long, `maxlen` and `fnt` valid, `outcolor` null or valid.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_draw_textwidth(text: *const c_char, maxlen: *mut usize, mut w: f32, mut h: f32, sw: f32, _sh: f32, outcolor: *mut c_int, ignorecolorcodes: bool, fnt: *const dp_font_t, mut maxwidth: f32) -> f32 {
    let start = text;
    let mut text = text;
    let mut x = 0.0f32;
    let mut prevch: u32 = 0;
    let mut kx = 0.0f32;
    let mut map_index: c_int = 0;
    let mut mapch: c_int = 0;
    let mut fontmap: *mut FontMap = null_mut();
    let mut map: *mut FontMap = null_mut();
    let ft2 = (*fnt).ft2;
    let mut snap = true;
    let mut least_one = false;

    if h == 0.0 {
        h = w;
    }
    if h == 0.0 {
        w = 1.0;
        h = 1.0;
        snap = false;
    }
    w *= (*fnt).settings.scale;
    h *= (*fnt).settings.scale;

    // the most fitting size
    if !ft2.is_null() {
        map_index = if snap { Font_IndexForSize(ft2, h, &mut w, &mut h) } else { Font_IndexForSize(ft2, h, null_mut(), null_mut()) };
        fontmap = Font_MapForIndex(ft2, map_index);
    }
    let dw = w * sw;
    if *maxlen < 1 {
        *maxlen = 1 << 30;
    }
    let mut colorindex = if outcolor.is_null() || *outcolor == -1 { STRING_COLOR_DEFAULT } else { *outcolor };
    if maxwidth <= 0.0 {
        least_one = true;
        maxwidth = -maxwidth;
    }
    // fontmap is only set for a map index in 0..MAX_FONT_SIZES
    let width_of: *const f32 = if fontmap.is_null() { (*fnt).width_of.as_ptr() } else { (*fnt).width_of_ft2.as_ptr().add(map_index as usize) as *const f32 };

    let mut i: usize = 0;
    loop {
        let bytes_left = (*maxlen).wrapping_sub(text.offset_from(start) as usize);
        if bytes_left == 0 || *text == 0 {
            break;
        }
        let i0 = i;
        let nextch = getnchar_macro(text, &mut text, bytes_left);
        let mut ch = nextch;
        i = text.offset_from(start) as usize;
        if ch == 0 {
            break;
        }
        if ch == b' ' as u32 && fontmap.is_null() {
            let sp = *width_of.add(b' ' as usize);
            // never skip the first character
            if (!least_one || i0 != 0) && x + sp * dw > maxwidth {
                i = i0;
                break; // can't draw this
            }
            x += sp * dw;
            continue;
        }
        if ch == b'^' as u32 && !ignorecolorcodes && i < *maxlen {
            // color codes are ASCII
            let c = *(text as *const u8);
            if c.is_ascii_digit() {
                colorindex = (c - b'0') as c_int;
                text = text.add(1);
                i += 1;
                continue;
            } else if c == b'x' && i.wrapping_add(3) < *maxlen {
                let t = rgb_colorindex((text as *const u8).add(1));
                if t != 0 {
                    colorindex = t;
                    i += 4;
                    text = text.add(4);
                    continue;
                }
            } else if c == b'^' {
                i += 1;
                text = text.add(1);
            }
            i = i.wrapping_sub(1);
        }
        ch = nextch;

        if fontmap.is_null() || (ch <= 0xff && (*fontmap).glyphs[ch as usize].image) || (0xe000..=0xe0ff).contains(&ch) {
            if ch > 0xe000 {
                ch -= 0xe000;
            }
            if ch > 0xff {
                continue;
            }
            if !fontmap.is_null() {
                map = OLDSTYLE;
            }
            prevch = 0;
            let cw = *width_of.add(ch as usize);
            if (!least_one || i0 != 0) && x + cw * dw > maxwidth {
                i = i0;
                break;
            }
            x += cw * dw;
        } else {
            if map.is_null() || map == OLDSTYLE || ch != prevch {
                Font_GetMapForChar(ft2, map_index, ch, &mut map, &mut mapch);
                if map.is_null() {
                    break;
                }
            }
            if prevch != 0 && Font_GetKerningForMap(ft2, map_index, w, h, prevch, ch, &mut kx, null_mut()) {
                x += kx * dw;
            }
            x += (*((*map).glyphs.as_ptr().add(mapch as u32 as usize))).advance_x * dw;
            prevch = ch;
        }
    }

    *maxlen = i;
    if !outcolor.is_null() {
        *outcolor = colorindex;
    }
    x
}

/// DrawQ_String_Scale's state after its sizes and snapping
struct DrawString {
    mod_: *mut model_t,
    fnt: *const dp_font_t,
    fontmap: *mut FontMap,
    width_of: *const f32,
    text: *const c_char,
    maxlen: usize,
    outcolor: *mut c_int,
    startx: f32,
    starty: f32,
    w: f32,
    h: f32,
    dw: f32,
    dh: f32,
    ftbase_y: f32,
    pix_x: f32,
    pix_y: f32,
    textshadow: f32,
    contrast: f32,
    brightness: f32,
    basered: f32,
    basegreen: f32,
    baseblue: f32,
    basealpha: f32,
    map_index: c_int,
    flags: c_int,
    nearest_conchars: c_int,
    tw: c_int,
    th: c_int,
    ignorecolorcodes: bool,
}

/// `xrs_drawscreen_t` of gl_draw.c: the UI mesh, the size of the screen and of the 2D view, and cvars
#[repr(C)]
pub struct Screen {
    mesh: *mut model_t,
    width: c_int,
    height: c_int,
    conwidth: f32,
    conheight: f32,
    textshadow: f32,
    contrast: f32,
    brightness: f32,
    nearest_conchars: c_int,
    /// r_draw2d
    draw: bool,
}

/// snap_to_pixel_x and _y: moves a coordinate to a whole pixel; `up`: whether this part of one becomes the next
#[inline(always)]
fn snap_to_pixel(v: f32, screen: c_int, con: f32, up: impl Fn(f32) -> bool) -> f32 {
    let pixel = v * screen as f32 / con;
    let whole = crate::v4::c_int(pixel);
    let whole = if up(pixel - whole as f32) { whole.wrapping_add(1) } else { whole };
    whole as f32 * con / screen as f32
}

/// DrawQ_String_Scale: draws a string and returns the x after it.
///
/// # Safety
/// `screen` and `fnt` are valid, `text` has `maxlen` bytes or ends with a NUL (always for 0), `outcolor` is NULL or
/// valid.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_draw_string(
    screen: &Screen, mut startx: f32, mut starty: f32, text: *const c_char, mut maxlen: usize, mut w: f32, mut h: f32, sw: f32, sh: f32, basered: f32, basegreen: f32, baseblue: f32, basealpha: f32,
    flags: c_int, outcolor: *mut c_int, ignorecolorcodes: bool, fnt: *const dp_font_t,
) -> f32 {
    let f = &*fnt;
    let mut snap = true;
    if h == 0.0 {
        h = w;
    }
    if h == 0.0 {
        (w, h) = (1.0, 1.0);
        snap = false;
    }
    let scale = f.settings.scale;
    // center & offset
    starty = (starty as f64 - (((scale - 1.0) * h) as f64 * 0.5 - (f.settings.voffset * h) as f64)) as f32;
    w *= scale;
    h *= scale;

    let (mut map_index, mut fontmap) = (0, null_mut());
    if !f.ft2.is_null() {
        map_index = if snap { Font_IndexForSize(f.ft2, h, &mut w, &mut h) } else { Font_IndexForSize(f.ft2, h, null_mut(), null_mut()) };
        fontmap = Font_MapForIndex(f.ft2, map_index);
    }
    let (dw, dh) = (w * sw, h * sh);
    if maxlen < 1 {
        maxlen = 1 << 30;
    }
    if !screen.draw {
        return startx + xrs_draw_textwidth(text, &mut maxlen, w, h, sw, sh, null_mut(), ignorecolorcodes, fnt, 1000000000.0);
    }
    // FreeType's glyphs are drawn at the baseline
    let mut ftbase_y = (dh as f64 * (4.5 / 6.0)) as f32;
    if snap {
        startx = snap_to_pixel(startx, screen.width, screen.conwidth, |part| part >= 0.4);
        starty = snap_to_pixel(starty, screen.height, screen.conheight, |part| part > 0.4);
        ftbase_y = snap_to_pixel(ftbase_y, screen.height, screen.conheight, |part| part > 0.3);
    }
    let (tw, th) = (f.pic as *const Pic).as_ref().map_or((0, 0), |p| (p.width, p.height));
    draw(&DrawString {
        mod_: screen.mesh,
        fnt,
        fontmap,
        width_of: if fontmap.is_null() { f.width_of.as_ptr() } else { f.width_of_ft2[map_index as usize].as_ptr() },
        text,
        maxlen,
        outcolor,
        startx,
        starty,
        w,
        h,
        dw,
        dh,
        ftbase_y,
        pix_x: screen.width as f32 / screen.conwidth,
        pix_y: screen.height as f32 / screen.conheight,
        textshadow: screen.textshadow,
        contrast: screen.contrast,
        brightness: screen.brightness,
        basered,
        basegreen,
        baseblue,
        basealpha,
        map_index,
        flags,
        nearest_conchars: screen.nearest_conchars,
        tw,
        th,
        ignorecolorcodes,
    })
}

/// The mesh textures of the pictures used by one string: picture -> index in mod->data_textures (indices stay
/// valid when the array grows; textures are only appended)
struct Textures {
    pic: [*mut Pic; 4],
    idx: [isize; 4],
    next: usize,
    /// what the last glyph was drawn with; nothing else adds surfaces while a string is drawn
    last: (*mut Pic, *mut msurface_t),
}

impl Textures {
    #[inline(always)]
    unsafe fn surface(&mut self, m: *mut model_t, pic: *mut Pic, flags: c_int) -> *mut msurface_t {
        if self.last.0 != pic {
            self.last = (pic, self.change(m, pic, flags));
        }
        self.last.1
    }

    unsafe fn change(&mut self, m: *mut model_t, pic: *mut Pic, flags: c_int) -> *mut msurface_t {
        if let Some(k) = self.pic.iter().position(|&p| p == pic) {
            return mesh::surface(m, (*m).data_textures.offset(self.idx[k]));
        }
        let surf = mesh::pic_surface(m, pic, flags, TEXF_ALPHA | TEXF_CLAMP);
        let k = self.next & 3;
        self.next += 1;
        self.pic[k] = pic;
        self.idx[k] = (*surf).texture.offset_from((*m).data_textures);
        surf
    }
}

/// one quad: corners (x0,y0) (x1,y0) (x1,y1) (x0,y1) with texture coordinates (s0,t0)..(s1,t1)
#[inline(always)]
unsafe fn quad(m: *mut model_t, surf: *mut msurface_t, color: &[f32; 4], [x0, y0, x1, y1]: [f32; 4], [s0, t0, s1, t1]: [f32; 4]) {
    mesh::quad(m, surf, 10.0, [
        Corner { x: x0, y: y0, s: s0, t: t0, color },
        Corner { x: x1, y: y0, s: s1, t: t0, color },
        Corner { x: x1, y: y1, s: s1, t: t1, color },
        Corner { x: x0, y: y1, s: s0, t: t1, color },
    ]);
}

/// The glyph loop of DrawQ_String_Scale: draws the string (and its shadow first, if any) into the UI mesh and
/// returns the x after it.
unsafe fn draw(p: &DrawString) -> f32 {
    let fnt = p.fnt;
    let ft2 = (*fnt).ft2;
    let m = p.mod_;
    let fontmap = p.fontmap;
    let width_of = p.width_of;
    let start = p.text;
    let (dw, dh) = (p.dw, p.dh);
    // the shadow offset, in double as the C (1.0/pix_x * r_textshadow.value)
    let (offx, offy) = (1.0 / p.pix_x as f64 * p.textshadow as f64, 1.0 / p.pix_y as f64 * p.textshadow as f64);
    let mut textures = Textures { pic: [null_mut(); 4], idx: [0; 4], next: 0, last: (null_mut(), null_mut()) };
    let mut color = [0.0; 4];
    let mut colorindex = STRING_COLOR_DEFAULT;
    let mut x = p.startx;
    let mut map: *mut FontMap = null_mut();
    let mut mapch: c_int = 0;
    let mut shadow: c_int = (p.textshadow != 0.0 && p.basealpha > 0.0) as c_int;

    'shadows: while shadow >= 0 {
        let mut prevch: u32 = 0;
        let mut text = start;
        colorindex = if p.outcolor.is_null() || *p.outcolor == -1 { STRING_COLOR_DEFAULT } else { *p.outcolor };
        color = textcolor(p, colorindex, shadow != 0);
        x = p.startx;
        let mut y = p.starty;
        loop {
            let bytes_left = p.maxlen.wrapping_sub(text.offset_from(start) as usize);
            if bytes_left == 0 || *text == 0 {
                break;
            }
            let nextch = getnchar_macro(text, &mut text, bytes_left);
            let mut ch = nextch;
            let i = text.offset_from(start) as usize;
            if ch == 0 {
                break;
            }
            if ch == b' ' as u32 && fontmap.is_null() {
                x += *width_of.add(b' ' as usize) * dw;
                continue;
            }
            if ch == b'^' as u32 && !p.ignorecolorcodes && i < p.maxlen {
                // color codes are ASCII
                let c = *(text as *const u8);
                if c.is_ascii_digit() {
                    colorindex = (c - b'0') as c_int;
                    color = textcolor(p, colorindex, shadow != 0);
                    text = text.add(1);
                    continue;
                } else if c == b'x' && i.wrapping_add(3) < p.maxlen {
                    let t = rgb_colorindex((text as *const u8).add(1));
                    if t != 0 {
                        colorindex = t;
                        color = textcolor(p, colorindex, shadow != 0);
                        text = text.add(4);
                        continue;
                    }
                } else if c == b'^' {
                    text = text.add(1);
                }
            }
            ch = nextch;
            if shadow != 0 {
                x = (x as f64 + offx) as f32;
                y = (y as f64 + offy) as f32;
            }
            if fontmap.is_null() || (ch <= 0xff && (*fontmap).glyphs[ch as usize].image) || (0xe000..=0xe0ff).contains(&ch) {
                if ch >= 0xe000 {
                    ch -= 0xe000;
                }
                if ch <= 0xff {
                    if !fontmap.is_null() {
                        map = OLDSTYLE;
                    }
                    prevch = 0;
                    let thisw = (*fnt).width_of[ch as usize];
                    let (s, t, u, v) = if p.nearest_conchars != 0 {
                        ((ch & 15) as f32 * 0.0625, (ch >> 4) as f32 * 0.0625, 0.0625 * thisw, 0.0625f32)
                    } else {
                        (
                            (ch & 15) as f32 * 0.0625 + 0.5 / p.tw as f32,
                            (ch >> 4) as f32 * 0.0625 + 0.5 / p.th as f32,
                            0.0625 * thisw - 1.0 / p.tw as f32,
                            0.0625 - 1.0 / p.th as f32,
                        )
                    };
                    let surf = textures.surface(m, (*fnt).pic as *mut Pic, p.flags);
                    quad(m, surf, &color, [x, y, x + dw * thisw, y + dh], [s, t, s + u, t + v]);
                    x += *width_of.add(ch as usize) * dw;
                }
            } else {
                if map.is_null() || map == OLDSTYLE || ch != prevch {
                    Font_GetMapForChar(ft2, p.map_index, ch, &mut map, &mut mapch);
                    if map.is_null() {
                        break 'shadows;
                    }
                }
                let g = &*(*map).glyphs.as_ptr().add(mapch as u32 as usize);
                let thisw = g.advance_x;
                y += p.ftbase_y;
                let (mut kx, mut ky) = (0.0f32, 0.0f32);
                if prevch != 0 && Font_GetKerningForMap(ft2, p.map_index, p.w, p.h, prevch, ch, &mut kx, &mut ky) {
                    x += kx * dw;
                    y += ky * dh;
                }
                let surf = textures.surface(m, (*map).pic, p.flags);
                // glyph_slot_t: txmin txmax tymin tymax vxmin vxmax vymin vymax
                let k = &g.coords;
                quad(m, surf, &color, [x + dw * k[4], y + dh * k[6], x + dw * k[5], y + dh * k[7]], [k[0], k[2], k[1], k[3]]);
                y -= p.ftbase_y;
                x += thisw * dw;
                prevch = ch;
            }
            if shadow != 0 {
                x = (x as f64 - offx) as f32;
                y = (y as f64 - offy) as f32;
            }
        }
        shadow -= 1;
    }

    DrawQ_Color = color;
    if !p.outcolor.is_null() {
        *p.outcolor = colorindex;
    }
    x
}

/// COM_WordWidthFunc_t: the width of the word at `w` (`*length` bytes, which it may shorten to what fits in
/// `max_width`); called with `w` null to reset
pub type WordWidthFunc = unsafe extern "C" fn(pass: *mut c_void, w: *const c_char, length: *mut usize, max_width: f32) -> f32;
/// COM_LineProcessorFunc: handles one wrapped line, returns how many lines it counts as
pub type LineProcessorFunc = unsafe extern "C" fn(pass: *mut c_void, line: *const c_char, length: usize, width: f32, is_continuation: bool) -> c_int;

/// COM_Wordwrap (engine/common.c): splits `length` bytes of `string` into lines of at most `max_width`, words
/// that don't fit start a continuation line (indented by `continuation_width`), and hands each line to
/// `process_line`; returns the sum of what it returned. A newline ends a line; spaces always join the line.
///
/// # Safety
/// `string` holds `length` bytes; the callbacks are valid for their passthrough pointers. Pointer steps use
/// plain address arithmetic, so a width callback that reports more than it was given ends the loop as in the C.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_com_wordwrap(
    string: *const c_char, length: usize, continuation_width: f32, max_width: f32, word_width: WordWidthFunc, pass_cw: *mut c_void,
    process_line: LineProcessorFunc, pass_pl: *mut c_void,
) -> c_int {
    let mut is_continuation = false;
    let mut start_of_line = string;
    let mut cursor = string;
    let end = string.wrapping_add(length);
    let mut used: f32 = 0.0;
    let mut result: c_int = 0;

    let mut dummy: usize = 0;
    word_width(pass_cw, core::ptr::null(), &mut dummy, -1.0);
    dummy = 1;
    let space_width = word_width(pass_cw, c" ".as_ptr(), &mut dummy, -1.0);

    loop {
        let ch = if cursor < end { *cursor as u8 } else { 0 };
        match ch {
            0 => {
                // end of string
                result = result.wrapping_add(process_line(pass_pl, start_of_line, (cursor as usize).wrapping_sub(start_of_line as usize), used, is_continuation));
                return result;
            }
            b'\n' => {
                result = result.wrapping_add(process_line(pass_pl, start_of_line, (cursor as usize).wrapping_sub(start_of_line as usize), used, is_continuation));
                is_continuation = false;
                cursor = cursor.wrapping_add(1);
                start_of_line = cursor;
            }
            b' ' => {
                // a space always joins the line
                cursor = cursor.wrapping_add(1);
                used += space_width;
            }
            _ => {
                // a word: up to the next NUL, newline or space
                let mut word_len: usize = 1;
                while cursor.wrapping_add(word_len) < end {
                    match *cursor.add(word_len) as u8 {
                        0 | b'\n' | b' ' => break,
                        _ => word_len += 1,
                    }
                }
                // may shorten word_len to what fits
                let mut word_used = word_width(pass_cw, cursor, &mut word_len, max_width - continuation_width);
                if word_len < 1 {
                    word_len = 1;
                    word_used = max_width + 1.0; // forces it onto a line of its own
                }
                if used + word_used <= max_width || cursor == start_of_line {
                    cursor = cursor.wrapping_add(word_len);
                    used += word_used;
                } else {
                    // the line is full: output it, the word starts a continuation line
                    result = result.wrapping_add(process_line(pass_pl, start_of_line, (cursor as usize).wrapping_sub(start_of_line as usize), used, is_continuation));
                    is_continuation = true;
                    start_of_line = cursor;
                    cursor = cursor.wrapping_add(word_len);
                    used = continuation_width + word_used;
                }
            }
        }
    }
}
