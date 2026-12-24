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

//! The parts of texture loading for Quake and Half-Life maps that only need the file: the names and sizes in the
//! texture lump, the two layers of a Quake sky, and which textures are frames of an animation.

use super::{long_at, whole};
use crate::q3load::lump::*;
use crate::sys::texture_s;
use core::ffi::{c_char, c_int, c_uchar, c_uint, CStr};
use core::ptr::null_mut;
use std::collections::HashMap;

/// name, width, height and four offsets
const HEADER_SIZE: c_int = 40;

/// The name of the texture at `at` in the lump, up to 16 characters and with zeros after it. What is behind the
/// end of the lump reads as 255, as in the C. So does what is before it, which the C reads.
fn name(data: &[u8], at: c_int) -> [u8; 16] {
    let at = usize::try_from(at).unwrap_or(usize::MAX);
    let mut name: [u8; 16] = core::array::from_fn(|i| data.get(at.saturating_add(i)).copied().unwrap_or(255));
    let end = name.iter().position(|&c| c == 0).unwrap_or(16);
    name[end..].fill(0);
    name
}

/// where the texture with a number is in the lump, -1 if it has none
fn offset(data: &[u8], number: c_int) -> c_int {
    long_at(data, 4 + number as usize * 4)
}

/// The first pass of Mod_Q1BSP_LoadTextures: how many textures there are, and how many are skies. With `ignore`
/// (r_nosurftextures) none are looked at.
///
/// A number that is negative, or larger than the lump has offsets for, is an error here.
///
/// # Safety
/// `loader` valid, for the lump, which isn't empty.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_counttextures(loader: *const Loader, ignore: bool, num_textures: *mut c_int, num_skies: *mut c_int) {
    (*loader).run(|l| {
        let data = whole(l);
        let count = long_at(data, 0);
        if count < 0 || count as usize > data.len() / 4 - 1 {
            return number_error(c"Mod_Q1BSP_LoadTextures: invalid number of textures (%i)", [count]);
        }
        (*num_textures, *num_skies) = (count, 0);
        if ignore {
            return Ok(());
        }
        for i in 0..count {
            let at = offset(data, i);
            if at == -1 {
                (l.dprintf)(c"%s: miptex #%i missing\n".as_ptr(), l.name(), i);
            } else if name(data, at)[..3].eq_ignore_ascii_case(b"sky") {
                *num_skies += 1;
            }
        }
        Ok(())
    })
}

/// xrs_miptex_t of model_brush.c: a texture in the lump
#[repr(C)]
pub struct Miptex {
    /// in lower case
    pub name: [c_char; 32],
    pub width: c_int,
    pub height: c_int,
    /// where it starts in the lump
    pub offset: c_int,
    /// where its pixels start, from `offset`; 0 if it has none
    pub pixels: c_int,
}
const _: () = assert!(size_of::<Miptex>() == 48);

/// The part of the second pass of Mod_Q1BSP_LoadTextures that reads texture `i`. Returns false if there is none to
/// load.
///
/// The C computes the end of the pixels in an int, and doesn't mind a negative size; such textures are corrupt here.
///
/// # Safety
/// As xrs_q1bsp_counttextures, `i` is below the number it gave.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_miptex(loader: *const Loader, i: c_int, out: *mut Miptex) -> bool {
    let l = &*loader;
    let data = whole(l);
    let at = offset(data, i);
    if at == -1 {
        (l.dprintf)(c"%s: miptex #%i missing\n".as_ptr(), l.name(), i);
        return false;
    }
    let out = &mut *out;
    out.name = [0; 32];
    for (o, c) in out.name.iter_mut().zip(name(data, at)) {
        *o = c as c_char;
    }
    if out.name[0] == 0 {
        for (o, c) in out.name.iter_mut().zip(b"unnamed".iter().copied().chain(i.to_string().bytes())) {
            *o = c as c_char;
        }
        (l.dprintf)(c"%s: warning: renaming unnamed texture to %s\n".as_ptr(), l.name(), out.name.as_ptr());
    }
    let long = |field: usize| usize::try_from(at).map_or(-1, |at| long_at(data, at + field));
    (out.width, out.height, out.offset, out.pixels) = (long(16), long(20), at, long(24));
    if out.pixels != 0 {
        let end = out.pixels as i64 + out.width as i64 * out.height as i64;
        if out.pixels < HEADER_SIZE || end > data.len() as i64 - at as i64 || out.width < 0 || out.height < 0 {
            (l.printf)(c"%s: Texture \"%s\" is corrupt or incomplete\n".as_ptr(), l.name(), out.name.as_ptr());
            return false;
        }
    }
    if out.width & 15 != 0 || out.height & 15 != 0 {
        (l.dprintf)(c"%s: warning: texture \"%s\" is not 16 aligned\n".as_ptr(), l.name(), out.name.as_ptr());
    }
    for c in &mut out.name {
        *c = (*c as u8).to_ascii_lowercase() as c_char;
    }
    true
}

/// The pixels of Mod_Q1BSP_LoadSplitSky. A sky is twice as wide as high: the right half is the solid background, the
/// left one the clouds. In a texture from the map, clouds are transparent where they have color 0; that gets the
/// average color of the background, to avoid a fringe.
///
/// # Safety
/// `src` has `width` * `height` pixels of `bytesperpixel` (4, or 1 and then the palettes have 256 colors); `solid` and
/// `alpha` have room for half of them.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_splitsky(
    src: *const c_uchar, width: c_int, height: c_int, bytesperpixel: c_int, palette_rgb: *const [c_uchar; 3], palette_bgra: *const c_uint, solid: *mut c_uint, alpha: *mut c_uint,
) {
    let half = width / 2;
    let count = half.max(0) * height.max(0);
    if count == 0 {
        return;
    }
    let (solid, alpha) = (slice_mut(solid, count), slice_mut(alpha, count));
    let (half, width) = (half as usize, width as usize);
    let rows = solid.chunks_exact_mut(half).zip(alpha.chunks_exact_mut(half)).enumerate();
    if bytesperpixel == 4 {
        for (y, (solid, alpha)) in rows {
            let row = (src as *const c_uint).add(y * width);
            for x in 0..half {
                alpha[x] = row.add(x).read_unaligned();
                solid[x] = row.add(half + x).read_unaligned();
            }
        }
        return;
    }
    let (rgb, bgra) = (&*(palette_rgb as *const [[c_uchar; 3]; 256]), &*(palette_bgra as *const [c_uint; 256]));
    let row = |y: usize| core::slice::from_raw_parts(src.add(y * width), width);
    // (the C has x and y the wrong way round here, but as half the width is the height, it reads the same pixels)
    let mut sum = [0i32; 3];
    for y in 0..height as usize {
        for &p in &row(y)[half..half * 2] {
            for (s, c) in sum.iter_mut().zip(rgb[p as usize]) {
                *s = s.wrapping_add(c as i32);
            }
        }
    }
    let [r, g, b] = sum.map(|s| (s / count) as u8);
    let average = c_uint::from_ne_bytes([b, g, r, 0]);
    for (y, (solid, alpha)) in rows {
        let (left, right) = row(y).split_at(half);
        for x in 0..half {
            solid[x] = bgra[right[x] as usize];
            alpha[x] = if left[x] != 0 { bgra[left[x] as usize] } else { average };
        }
    }
}

/// a frame of an animation by the second character of its name: 0 to 9, or a to j (10 to 19) for the alternate one
fn frame(c: u8) -> Option<usize> {
    match c {
        b'0'..=b'9' => Some((c - b'0') as usize),
        b'a'..=b'j' => Some((c - b'a') as usize + 10),
        _ => None,
    }
}

/// The last part of Mod_Q1BSP_LoadTextures: textures with names like +0lamp, +1lamp and so on are an animation, and
/// +alamp, +blamp and so on what it becomes when a button is pressed. The C compares each with all others.
///
/// # Safety
/// `loader` valid, the first `count` textures of the model are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_animations(loader: *const Loader, count: c_int) {
    let l = &*loader;
    let textures = (*l.model).data_textures;
    let name = |i: usize| CStr::from_ptr((&raw const (*textures.add(i)).name) as *const c_char).to_bytes();

    // for each name without the first two characters, the last texture that is each frame
    let mut sets: HashMap<&[u8], [Option<usize>; 20]> = HashMap::new();
    for i in 0..count.max(0) as usize {
        if let [b'+', c, rest @ ..] = name(i) {
            if let Some(f) = frame(*c) {
                sets.entry(rest).or_default()[f] = Some(i);
            }
        }
    }
    for i in 0..count.max(0) as usize {
        let tx = textures.add(i);
        let text = (&raw const (*tx).name) as *const c_char;
        let [b'+', c, rest @ ..] = name(i) else { continue };
        if rest.is_empty() {
            continue;
        }
        if frame(*c).is_none() {
            (l.printf)(c"Bad animating texture %s\n".as_ptr(), text);
            continue;
        }
        if (*tx).anim_total != [0, 0] {
            continue; // already sequenced
        }
        // the frames from here on: those before were in a set that was incomplete
        let Some(set) = sets.get(rest) else { continue };
        let set = set.map(|j| j.filter(|&j| j >= i).map_or(null_mut(), |j| textures.add(j)));
        let mut anims: [*mut texture_s; 10] = core::array::from_fn(|k| set[k]);
        let mut altanims: [*mut texture_s; 10] = core::array::from_fn(|k| set[k + 10]);
        let frames = |a: &[*mut texture_s; 10]| a.iter().rposition(|t| !t.is_null()).map_or(0, |k| k + 1);
        let (mut max, mut altmax) = (frames(&anims), frames(&altanims));

        let mut incomplete = false;
        for (k, _) in anims[..max].iter().enumerate().filter(|(_, t)| t.is_null()) {
            (l.printf)(c"Missing frame %i of %s\n".as_ptr(), k as c_int, text);
            incomplete = true;
        }
        for (k, _) in altanims[..altmax].iter().enumerate().filter(|(_, t)| t.is_null()) {
            (l.printf)(c"Missing altframe %i of %s\n".as_ptr(), k as c_int, text);
            incomplete = true;
        }
        if incomplete {
            continue;
        }
        if max + altmax <= 1 {
            (l.printf)(c"Texture %s is animated (leading +) but has only one frame\n".as_ptr(), text);
        }
        // if there is only one of the animations, it is both
        if altmax < 1 {
            (altmax, altanims) = (max, anims);
        }
        if max < 1 {
            (l.printf)(c"Missing frame 0 of %s\n".as_ptr(), text);
            (max, anims) = (altmax, altanims);
        }

        let link = |frames: [*mut texture_s; 10], count: usize, others: [*mut texture_s; 10], othercount: usize| {
            for &t in &frames[..count] {
                (*t).animated = 1;
                (*t).anim_total = [count as c_int, othercount as c_int];
                (*t).anim_frames = [frames, others];
            }
        };
        link(anims, max, altanims, altmax);
        if anims[0] != altanims[0] {
            link(altanims, altmax, anims, max);
        }
    }
}
