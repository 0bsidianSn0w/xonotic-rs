// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/clvm_cmds.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The drawing builtins, which the client's and the menu's programs share: pictures, text, filled rectangles, fonts.

use super::vm::*;
use crate::sys::dp_font_t;
use core::ffi::{c_char, c_int, c_uint, CStr};
use core::ptr::null_mut;

extern "C" {
    fn atoi(s: *const c_char) -> c_int;
    fn atof(s: *const c_char) -> f64;
    fn strcmp(a: *const c_char, b: *const c_char) -> c_int;
}

// CACHEPICFLAG_*
const NOTPERSISTENT: c_uint = 1;
const QUIET: c_uint = 2;
const MIPMAP: c_uint = 32;
const FAILONMISSING: c_uint = 256;
/// DRAWFLAG_NUMFLAGS
const NUMFLAGS: c_int = 5;
const MAX_QPATH: usize = 128;
const MAX_FONT_SIZES: usize = 16;
/// for a text of any width
const NO_LIMIT: f32 = 1000000000.0;

/// R_BeginPolygon without a third parameter has to guess: after one of these it is for the HUD, not for the scene
#[inline(always)]
unsafe fn drawing_2d(vm: Vm) {
    (*vm.0).polygonbegin_guess2d = true;
}

/// the DRAWFLAG_* in a parameter; None, with a warning and -2 as the result, if there is no such one
#[inline(always)]
unsafe fn drawflag(vm: Vm, ofs: usize, func: &CStr) -> Option<c_int> {
    checked(vm, vm.float_int(ofs), func)
}
/// drawflag for those that can go without: 0 if there are less than 6 parameters
#[inline(always)]
unsafe fn optional_drawflag(vm: Vm, func: &CStr) -> Option<c_int> {
    checked(vm, if vm.argc() >= 6 { vm.float_int(PARM5) } else { 0 }, func)
}
#[inline(always)]
unsafe fn checked(vm: Vm, flag: c_int, func: &CStr) -> Option<c_int> {
    if (0..NUMFLAGS).contains(&flag) {
        return Some(flag);
    }
    bad_flag(vm, flag, func);
    None
}
#[cold]
#[inline(never)]
unsafe fn bad_flag(vm: Vm, flag: c_int, func: &CStr) {
    vm.return_float(-2.0);
    warning!(vm, c"%s: wrong DRAWFLAG %i !\n", func.as_ptr(), flag);
}

/// warns if the position or the size (called `second`) has a z
#[inline(always)]
unsafe fn check_z(vm: Vm, pos: Vec3, size: Vec3, func: &CStr, both: &CStr, second: &CStr) {
    if pos[2] != 0.0 || size[2] != 0.0 {
        discarded(vm, pos[2] != 0.0, size[2] != 0.0, func, both, second);
    }
}
#[cold]
#[inline(never)]
unsafe fn discarded(vm: Vm, pos: bool, size: bool, func: &CStr, both: &CStr, second: &CStr) {
    let (s, what) = match (pos, size) {
        (true, true) => (c"s", both),
        (true, false) => (c" ", c"pos"),
        _ => (c" ", second),
    };
    warning!(vm, c"%s: z value%s from %s discarded\n", func.as_ptr(), s.as_ptr(), what.as_ptr());
}

/// false, with a warning and -3 as the result, for a text without size
#[inline(always)]
unsafe fn check_scale(vm: Vm, scale: Vec3, func: &CStr) -> bool {
    if scale[0] != 0.0 && scale[1] != 0.0 {
        return true;
    }
    no_scale(vm, scale, func);
    false
}
#[cold]
#[inline(never)]
unsafe fn no_scale(vm: Vm, scale: Vec3, func: &CStr) {
    let what = match (scale[0] == 0.0, scale[1] == 0.0) {
        (true, true) => c"x and y",
        (true, false) => c"x",
        _ => c"y",
    };
    vm.return_float(-3.0);
    warning!(vm, c"%s: scale %s is null !\n", func.as_ptr(), what.as_ptr());
}

/// the program's drawfontscale, 1 if it isn't set
#[inline(always)]
unsafe fn font_scale(vm: Vm) -> [f32; 2] {
    let v = get3(global!(vm, drawfontscale));
    if length2(v) > 0.0 {
        [v[0], v[1]]
    } else {
        [1.0; 2]
    }
}
/// the program's drawfont, the first one if there is no such font
#[inline(always)]
unsafe fn font(vm: Vm) -> *const dp_font_t {
    let fonts = &*env().fonts;
    let i = float_to_int(*global!(vm, drawfont));
    if (0..fonts.maxsize).contains(&i) {
        fonts.f.add(i as usize)
    } else {
        fonts.f
    }
}

/// what of a text the parameters say
struct Text {
    pos: Vec3,
    text: *const c_char,
    /// the most bytes of it, 0 for all
    maxlen: usize,
    size: Vec3,
    color: Vec3,
    alpha: f32,
    flag: c_int,
    colorcodes: bool,
}
/// DrawQ_String_Scale with the font of the program
#[inline(always)]
unsafe fn draw_text(vm: Vm, t: &Text) {
    let [sx, sy] = font_scale(vm);
    let [r, g, b] = t.color;
    (env().drawstring)(t.pos[0], t.pos[1], t.text, t.maxlen, t.size[0], t.size[1], sx, sy, r, g, b, t.alpha, t.flag, null_mut(), !t.colorcodes, font(vm));
}

/// #317 string(string pic, ...) precache_pic
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_precache_pic(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_precache_pic", 1, 2);
    let name = vm.string(PARM0);
    vm.return_int(vm.int(PARM0));
    vm.check_filename(name);
    let mut flags = FAILONMISSING | QUIET;
    if vm.argc() >= 2 {
        // PRECACHE_PIC_NOTPERSISTENT, PRECACHE_PIC_MIPMAP
        let f = vm.float_int(PARM1);
        if f & 2 != 0 {
            flags |= NOTPERSISTENT;
        }
        if f & 8 != 0 {
            flags |= MIPMAP;
        }
    }
    if !(env().pic_loaded)((env().cachepic)(name, flags)) {
        vm.return_int(0);
    }
}

/// #318 vector(string pic) getimagesize
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_getimagesize(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_getimagesize", 1);
    let pic = (env().cachepic)(vm.filename(PARM0), QUIET | NOTPERSISTENT);
    vm.return_vector(if (env().pic_loaded)(pic) { [(env().pic_width)(pic) as f32, (env().pic_height)(pic) as f32, 0.0] } else { [0.0; 3] });
}

/// #320 float(vector position, float character, vector scale, vector rgb, float alpha, float flag) drawcharacter
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_drawcharacter(prog: *mut Prog) {
    const FUNC: &CStr = c"VM_drawcharacter";
    let vm = Vm(prog);
    parms!(vm, "VM_drawcharacter", 6);
    drawing_2d(vm);
    let character = vm.float_int(PARM1) as c_char;
    if character == 0 {
        vm.return_float(-1.0);
        warning!(vm, c"VM_drawcharacter: null character passed!\n");
        return;
    }
    let Some(flag) = drawflag(vm, PARM5, FUNC) else { return };
    let (pos, size) = (vm.vector(PARM0), vm.vector(PARM2));
    match (pos[2] != 0.0, size[2] != 0.0) {
        (false, false) => {}
        (true, true) => warning!(vm, c"VM_drawcharacter: z values from pos and scale discarded\n"),
        // (the C prints a NUL here, which ends the message)
        _ => warning!(vm, c"VM_drawcharacter: z value"),
    }
    if !check_scale(vm, size, FUNC) {
        return;
    }
    draw_text(vm, &Text { pos, text: &character, maxlen: 1, size, color: vm.vector(PARM3), alpha: vm.float(PARM4), flag, colorcodes: false });
    vm.return_float(1.0);
}

/// #321 float(vector position, string text, vector scale, vector rgb, float alpha[, float flag]) drawstring
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_drawstring(prog: *mut Prog) {
    const FUNC: &CStr = c"VM_drawstring";
    let vm = Vm(prog);
    parms!(vm, "VM_drawstring", 5, 6);
    drawing_2d(vm);
    let text = vm.string(PARM1);
    let Some(flag) = optional_drawflag(vm, FUNC) else { return };
    let (pos, size) = (vm.vector(PARM0), vm.vector(PARM2));
    if !check_scale(vm, size, FUNC) {
        return;
    }
    check_z(vm, pos, size, FUNC, c"pos and scale", c"scale");
    draw_text(vm, &Text { pos, text, maxlen: 0, size, color: vm.vector(PARM3), alpha: vm.float(PARM4), flag, colorcodes: false });
    vm.return_float(1.0);
}

/// #326 float(vector position, string text, vector scale, float alpha, float flag) drawcolorcodedstring
/// and vector(vector position, string text, vector scale, vector rgb, float alpha, float flag), which returns the last color
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_drawcolorcodedstring(prog: *mut Prog) {
    const FUNC: &CStr = c"VM_drawcolorcodedstring";
    let vm = Vm(prog);
    parms!(vm, "VM_drawcolorcodedstring", 5, 6);
    drawing_2d(vm);
    let full = vm.argc() == 6;
    let text = vm.string(PARM1);
    let (color, alpha, flag) = if full { (vm.vector(PARM3), PARM4, PARM5) } else { ([1.0; 3], PARM3, PARM4) };
    let alpha = vm.float(alpha);
    let Some(flag) = drawflag(vm, flag, FUNC) else { return };
    let (pos, size) = (vm.vector(PARM0), vm.vector(PARM2));
    if !check_scale(vm, size, FUNC) {
        return;
    }
    check_z(vm, pos, size, FUNC, c"pos and scale", c"scale");
    draw_text(vm, &Text { pos, text, maxlen: 0, size, color, alpha, flag, colorcodes: true });
    if full {
        vm.return_vector(*env().drawn_color);
    } else {
        vm.return_float(1.0);
    }
}

/// #327 float(string text, float allowColorCodes[, vector size]) stringwidth
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_stringwidth(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_stringwidth", 2, 3);
    let [mut sx, mut sy] = font_scale(vm);
    let (w, h, mut factor) = if vm.argc() == 3 {
        (vm.float(PARM2), vm.float(PARM2 + 1), 1.0f32)
    } else {
        // the width for a font of 8x8, divided by 8
        (8.0, 8.0, 0.125)
    };
    // to make sure snapping is turned off, always a scale that isn't 1
    if vm.argc() != 3 && sx as f64 >= 0.9 && sx as f64 <= 1.1 {
        factor *= 2.0;
        sx /= 2.0;
        sy /= 2.0;
    }
    let text = vm.string(PARM0);
    let colorcodes = vm.float_int(PARM1) != 0;
    let mut maxlen = 0;
    vm.return_float((env().textwidth)(text, &mut maxlen, w, h, sx, sy, null_mut(), !colorcodes, font(vm), NO_LIMIT) * factor);
}

/// #356 float(string s) findfont: its number, -1 if there is none
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_findfont(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_findfont", 1);
    let name = vm.string(PARM0);
    let fonts = &*env().fonts;
    let found = (0..fonts.maxsize).find(|&i| strcmp((&raw const (*fonts.f.add(i as usize)).title).cast(), name) == 0);
    vm.return_float(found.unwrap_or(-1) as f32);
}

/// Copies the name of the first entry of a list "name[:face],name[:face]..." and returns its face, 0 if it has none.
unsafe fn font_file(list: *const c_char, name: &mut [c_char; MAX_QPATH]) -> c_int {
    let s = CStr::from_ptr(list).to_bytes();
    let comma = s.iter().position(|&c| c == b',');
    let colon = s[..comma.unwrap_or(s.len())].iter().position(|&c| c == b':');
    match colon.or(comma) {
        Some(len) if len < MAX_QPATH => {
            core::ptr::copy_nonoverlapping(list, name.as_mut_ptr(), len);
            name[len] = 0;
        }
        // the last one, or too long: this also cuts it off
        _ => {
            strlcpy(name.as_mut_ptr(), list, MAX_QPATH, c"VM_loadfont");
        }
    }
    colon.map_or(0, |i| atoi(list.add(i + 1)))
}

/// #357 float(string fontname, string fontmaps, string sizes, float slot[, float fix_scale, float fix_voffset]) loadfont
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_loadfont(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_loadfont", 3, 6);
    let or = |ofs: usize, default: &'static CStr| {
        let s = vm.string(ofs);
        if *s != 0 { s } else { default.as_ptr() }
    };
    let fontname = or(PARM0, c"default");
    let mut files = or(PARM1, c"gfx/conchars");
    let mut sizes = or(PARM2, c"10");

    // into a slot, or that of the name
    let mut f = null_mut();
    if vm.argc() >= 4 {
        let i = vm.float_int(PARM3);
        if (0..(*env().fonts).maxsize).contains(&i) {
            f = (*env().fonts).f.add(i as usize);
            strlcpy((&raw mut (*f).title).cast(), fontname, MAX_QPATH, c"VM_loadfont");
        }
    }
    if f.is_null() {
        f = (env().find_font)(fontname, true);
    }
    if f.is_null() {
        vm.return_float(-1.0);
        return;
    }
    let to = &mut *f;

    to.fallbacks = [[0; MAX_QPATH]; 3];
    to.fallback_faces = [0; 3];
    let mut mainfont = [0; MAX_QPATH];
    to.req_face = font_file(files, &mut mainfont);
    for (name, face) in to.fallbacks.iter_mut().zip(&mut to.fallback_faces) {
        let Some(comma) = CStr::from_ptr(files).to_bytes().iter().position(|&c| c == b',') else { break };
        files = files.add(comma + 1);
        if *files == 0 {
            break;
        }
        *face = font_file(files, name);
    }

    to.req_sizes = [-1.0; MAX_FONT_SIZES];
    let mut count = 0;
    while (env().parse_token)(&mut sizes, false) {
        let size = atof(env().com_token) as f32;
        if size < 0.001 || size > 1000.0 {
            warning!(vm, c"VM_loadfont: crap size %s", env().com_token);
            continue;
        }
        if count == MAX_FONT_SIZES {
            warning!(vm, c"VM_loadfont: MAX_FONT_SIZES = %i exceeded", MAX_FONT_SIZES as c_int);
            break;
        }
        to.req_sizes[count] = size;
        count += 1;
    }

    let mut scale = if vm.argc() >= 5 { vm.float(PARM4) } else { 1.0 };
    if scale <= 0.0 {
        scale = 1.0;
    }
    let voffset = if vm.argc() >= 6 { vm.float(PARM5) } else { 0.0 };
    (env().load_font)(true, mainfont.as_ptr(), f, scale, voffset);
    vm.return_float(f.offset_from((*env().fonts).f) as f32);
}

/// #322 float(vector position, string pic, vector size, vector rgb, float alpha[, float flag]) drawpic
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_drawpic(prog: *mut Prog) {
    const FUNC: &CStr = c"VM_drawpic";
    let vm = Vm(prog);
    parms!(vm, "VM_drawpic", 5, 6);
    drawing_2d(vm);
    let name = vm.filename(PARM1);
    let Some(flag) = optional_drawflag(vm, FUNC) else { return };
    let (pos, size) = (vm.vector(PARM0), vm.vector(PARM2));
    check_z(vm, pos, size, FUNC, c"pos and size", c"size");
    let [r, g, b] = vm.vector(PARM3);
    (env().drawpic)(pos[0], pos[1], (env().cachepic)(name, NOTPERSISTENT), size[0], size[1], r, g, b, vm.float(PARM4), flag);
    vm.return_float(1.0);
}

/// #329 float(vector position, string pic, vector size, vector org, float angle, vector rgb, float alpha, float flag) drawrotpic
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_drawrotpic(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_drawrotpic", 8);
    drawing_2d(vm);
    let name = vm.filename(PARM1);
    let Some(flag) = drawflag(vm, PARM7, c"VM_drawrotpic") else { return };
    let (pos, size, org) = (vm.vector(PARM0), vm.vector(PARM2), vm.vector(PARM3));
    if pos[2] != 0.0 || size[2] != 0.0 || org[2] != 0.0 {
        warning!(vm, c"VM_drawrotpic: z value from pos/size/org discarded\n");
    }
    let [r, g, b] = vm.vector(PARM5);
    (env().drawrotpic)(pos[0], pos[1], (env().cachepic)(name, NOTPERSISTENT), size[0], size[1], org[0], org[1], vm.float(PARM4), r, g, b, vm.float(PARM6), flag);
    vm.return_float(1.0);
}

/// #328 float(vector position, vector size, string pic, vector srcPos, vector srcSize, vector rgb, float alpha, float flag) drawsubpic
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_drawsubpic(prog: *mut Prog) {
    const FUNC: &CStr = c"VM_drawsubpic";
    let vm = Vm(prog);
    parms!(vm, "VM_drawsubpic", 8);
    drawing_2d(vm);
    let name = vm.filename(PARM2);
    let Some(flag) = drawflag(vm, PARM7, FUNC) else { return };
    let (pos, size) = (vm.vector(PARM0), vm.vector(PARM1));
    check_z(vm, pos, size, FUNC, c"pos and size", c"size");
    let (from, part) = (vm.vector(PARM3), vm.vector(PARM4));
    let [r, g, b] = vm.vector(PARM5);
    let a = vm.float(PARM6);
    let (s, t) = ([from[0], from[0] + part[0]], [from[1], from[1] + part[1]]);
    let corners = [[s[0], t[0], r, g, b, a], [s[1], t[0], r, g, b, a], [s[0], t[1], r, g, b, a], [s[1], t[1], r, g, b, a]];
    (env().drawsuperpic)(pos[0], pos[1], (env().cachepic)(name, NOTPERSISTENT), size[0], size[1], &corners, flag);
    vm.return_float(1.0);
}

/// #323 float(vector position, vector size, vector rgb, float alpha, float flag) drawfill
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_drawfill(prog: *mut Prog) {
    const FUNC: &CStr = c"VM_drawfill";
    let vm = Vm(prog);
    parms!(vm, "VM_drawfill", 5);
    drawing_2d(vm);
    let Some(flag) = drawflag(vm, PARM4, FUNC) else { return };
    let (pos, size) = (vm.vector(PARM0), vm.vector(PARM1));
    check_z(vm, pos, size, FUNC, c"pos and size", c"size");
    let [r, g, b] = vm.vector(PARM2);
    (env().drawfill)(pos[0], pos[1], size[0], size[1], r, g, b, vm.float(PARM3), flag);
    vm.return_float(1.0);
}

/// bound(0, v, max) of the C: 0 if it isn't a number
#[inline(always)]
fn bound(v: f32, max: f32) -> f32 {
    if v >= 0.0 {
        if v < max { v } else { max }
    } else {
        0.0
    }
}

/// #324 void(float x, float y, float width, float height) drawsetcliparea
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_drawsetcliparea(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_drawsetcliparea", 4);
    drawing_2d(vm);
    // from and size of one axis, within the screen
    let axis = |at: usize, size: usize, screen: c_int| {
        let from = bound(vm.float(at), screen as f32);
        (from, bound(vm.float(size) + vm.float(at) - from, screen as f32 - from))
    };
    let (x, w) = axis(PARM0, PARM2, (*env().conwidth).integer);
    let (y, h) = axis(PARM1, PARM3, (*env().conheight).integer);
    (env().setcliparea)(x, y, w, h);
}
