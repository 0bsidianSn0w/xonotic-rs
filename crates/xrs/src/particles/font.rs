// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_particles.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The particle font: the pictures the engine makes itself when the game has none (R_InitParticleTexture), where
//! each picture is in the texture, and particlefont.txt, which can replace them one by one.

use super::random::Range;
use super::spawn::{TEX_BLOODDECAL, TEX_BLOODPARTICLE, TEX_BUBBLE, TEX_BULLETDECAL, TEX_PARTICLE, TEX_RAINDROP, TEX_RAINSPLASH, TEX_SMOKE};
use super::*;
use crate::msg::token::{parse, Syntax, Token, TOKEN_SIZE};
use core::ffi::c_char;

/// PARTICLETEXTURESIZE, PARTICLEFONTSIZE
const SIZE: usize = 64;
const FONT: usize = SIZE * 8;
/// MAX_PARTICLETEXTURES
const TEXTURES: usize = super::env::TEXTURES;
/// MAX_QPATH
const PATH: usize = 128;

/// fractalnoise: fills size * size bytes, using rand()
pub type Noise = unsafe extern "C" fn(*mut u8, c_int, c_int);

/// one picture, BGRA
type Picture = [[[u8; 4]; SIZE]; SIZE];
const WHITE: Picture = [[[255; 4]; SIZE]; SIZE];

/// (int) of a double, which here always fits
fn int(d: f64) -> c_int {
    d as c_int
}

/// distance of a pixel from the middle, 1 at the edge
fn from_middle(k: usize) -> f32 {
    (k as f32 - 32.0) / 31.0
}

/// a white picture with the given opacity at each x, y
fn shape(mut alpha: impl FnMut(usize, usize) -> u8) -> Picture {
    let mut p = WHITE;
    for (y, row) in p.iter_mut().enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            pixel[3] = alpha(x, y);
        }
    }
    p
}

/// setuptex: puts a picture in its place in the font
fn put(font: &mut [[[u8; 4]; FONT]; FONT], texnum: c_int, p: &Picture) {
    let (x, y) = (texnum as usize % 8 * SIZE, texnum as usize / 8 * SIZE);
    for (to, from) in font[y..].iter_mut().zip(p) {
        to[x..x + SIZE].copy_from_slice(from);
    }
}

/// a cloud of noise that is solid somewhere
unsafe fn smoke(noise: Noise) -> Picture {
    let mut noise1 = [[0u8; SIZE * 2]; SIZE * 2];
    let mut noise2 = [[0u8; SIZE * 2]; SIZE * 2];
    loop {
        noise(noise1.as_mut_ptr() as *mut u8, SIZE as c_int * 2, SIZE as c_int / 8);
        noise(noise2.as_mut_ptr() as *mut u8, SIZE as c_int * 2, SIZE as c_int / 4);
        let mut most = 0;
        let p = shape(|x, y| {
            let (dx, dy) = (from_middle(x), from_middle(y));
            let mut d = (noise2[y][x] as c_int - 128) * 3 + 192;
            if d > 0 {
                d = (d as f32 * (1.0 - (dx * dx + dy * dy))) as c_int;
            }
            let d = ((d * noise1[y][x] as c_int) >> 7).clamp(0, 255);
            most = most.max(d);
            d as u8
        });
        if most >= 224 {
            return p;
        }
    }
}

/// shadebubble: a glass sphere lit from (1, 1, 1)
fn bubble(dx: f32, dy: f32) -> u8 {
    let dz = 1.0 - (dx * dx + dy * dy);
    if !(dz > 0.0) {
        return 0; // beside the sphere
    }
    let normalize = |v: [f32; 3]| v4::normalize(v4::V4::new([v[0], v[1], v[2], 0.0]));
    let light = normalize([1.0; 3]);
    let mut f = 0.0f32;
    // back side, front side
    for z in [dz, -dz] {
        let dot = normalize([dx, dy, z]).dot(light);
        if dot > 0.5 {
            f += dot * 2.0 - 1.0; // interior reflection
        } else if dot < -0.5 {
            f += dot * -2.0 - 1.0; // exterior reflection
        }
    }
    // just a haze so you can see the outline
    (f * 128.0 + 16.0).clamp(0.0, 255.0) as u8
}

/// particletextureblotch: a random spot of a gray or red (`red`, 0, 0) that fades to its edge
unsafe fn blotch(p: &mut Picture, radius: f32, red: f32, alpha: f32) {
    let place = Range::new(radius + 1.0, SIZE as f32 - 2.0 - radius);
    let cx = ((place.pick() + place.pick()) * 0.5) as f32;
    let cy = ((place.pick() + place.pick()) * 0.5) as f32;
    let iradius = 1.0 / radius;
    let alpha = alpha * (1.0 / 255.0);
    for (y, row) in p.iter_mut().enumerate() {
        let dy = y as f32 - cy;
        if dy.abs() > radius + 1.0 {
            continue;
        }
        for (x, pixel) in row.iter_mut().enumerate() {
            let dx = x as f32 - cx;
            let f = ((1.0 - ((dx * dx + dy * dy) as f64).sqrt() * iradius as f64) * alpha as f64) as f32;
            if f > 0.0 {
                let f = if f > 1.0 { 1.0 } else { f };
                for (c, to) in pixel.iter_mut().zip([0.0, 0.0, red]) {
                    *c = (*c as c_int + (f * (to - *c as f32)) as c_int) as u8;
                }
            }
        }
    }
}

/// what blotches leave of a white picture, inverted: decals darken what is behind them by the inverse of their color
unsafe fn blotches(draw: impl FnOnce(&mut Picture)) -> Picture {
    let mut p = WHITE;
    draw(&mut p);
    for pixel in p.iter_mut().flatten() {
        for c in &mut pixel[..3] {
            *c = 255 - *c;
        }
    }
    p
}

/// Draws the font.
///
/// # Safety
/// `pixels` has room for 512 * 512 BGRA pixels, `noise` is fractalnoise
#[no_mangle]
pub unsafe extern "C" fn xrs_particlefont_draw(pixels: *mut u8, noise: Noise) {
    let font = &mut *(pixels as *mut [[[u8; 4]; FONT]; FONT]);
    for row in font.iter_mut() {
        row.fill([255; 4]);
    }
    for i in 0..8 {
        put(font, TEX_SMOKE + i, &smoke(noise));
    }
    let splash = |x, y| {
        let (dx, dy) = (from_middle(x), from_middle(y));
        let f = (255.0 * (1.0 - 4.0 * (10.0 - ((dx * dx + dy * dy) as f64).sqrt()).abs())) as f32;
        f.clamp(0.0, 255.0) as u8
    };
    put(font, TEX_RAINSPLASH, &shape(splash));
    let disc = |x, y| {
        let (dx, dy) = (from_middle(x), from_middle(y));
        ((256.0 * (1.0 - (dx * dx + dy * dy))) as c_int).clamp(0, 255) as u8
    };
    put(font, TEX_PARTICLE, &shape(disc));
    // half as wide as a bubble, the upper half longer and the lower half shorter: a teardrop
    let drop = |x, y| {
        let dy = from_middle(y) - 0.5;
        bubble(from_middle(x) * 2.0, if from_middle(y) > 0.5 { dy * 2.0 } else { dy / 1.5 })
    };
    put(font, TEX_RAINDROP, &shape(drop));
    put(font, TEX_BUBBLE, &shape(|x, y| bubble(from_middle(x), from_middle(y))));

    for i in 0..8 {
        let p = blotches(|p| (0..24).for_each(|_| blotch(p, 4.0, 96.0, 160.0)));
        put(font, TEX_BLOODPARTICLE + i, &p);
    }
    for i in 0..8 {
        let p = blotches(|p| {
            for j in 1..10 {
                for _ in j.min(7)..8 {
                    blotch(p, j as f32, 96.0, (320 - j * 8) as f32);
                }
            }
        });
        put(font, TEX_BLOODDECAL + i, &p);
    }
    for i in 0..8 {
        let p = blotches(|p| {
            (0..12).for_each(|_| blotch(p, 4.0, 0.0, 128.0));
            (0..3).for_each(|_| blotch(p, 32.0, 0.0, 160.0));
        });
        put(font, TEX_BULLETDECAL + i, &p);
    }
}

/// Draws the beam ("nexbeam"): noise that is brightest along the middle.
///
/// # Safety
/// `pixels` has room for 16 * 64 BGRA pixels, `noise` is fractalnoise
#[no_mangle]
pub unsafe extern "C" fn xrs_particlefont_beam(pixels: *mut u8, noise: Noise) {
    let pixels = &mut *(pixels as *mut [[[u8; 4]; 16]; 64]);
    let mut n = [[0u8; 64]; 64];
    noise(n.as_mut_ptr() as *mut u8, 64, 4);
    for (row, n) in pixels.iter_mut().zip(&n) {
        for (x, pixel) in row.iter_mut().enumerate() {
            let dx = (x as f32 - 8.0) / 6.0;
            let d = int((1.0 - (dx as f64).abs().sqrt()) * n[x] as f64).clamp(0, 255) as u8;
            *pixel = [d, d, d, 255];
        }
    }
}

/// Where each picture is in a font of 8 * 8 of them, a pixel off the edges.
///
/// # Safety
/// `textures` is particletexture
#[no_mangle]
pub unsafe extern "C" fn xrs_particlefont_texcoords(textures: *mut ParticleTexture, texture: *mut c_void, width: c_int, height: c_int) {
    let (w, h) = (width / 8, height / 8);
    for (i, t) in core::slice::from_raw_parts_mut(textures, TEXTURES).iter_mut().enumerate() {
        let (x, y) = (i as c_int % 8 * w, i as c_int / 8 % 8 * h);
        let (fw, fh) = (width as f32, height as f32);
        *t = ParticleTexture { texture, st: [(x + 1) as f32 / fw, (y + 1) as f32 / fh, (x + w - 1) as f32 / fw, (y + h - 1) as f32 / fh] };
    }
}

extern "C" {
    fn atof(s: *const c_char) -> f64;
    fn atoi(s: *const c_char) -> c_int;
}

/// Reads particlefont.txt: lines of "texnum s1 t1 s2 t2 [texturename]" or "texnum texturename". `load` gives the
/// texture of an image file.
///
/// # Safety
/// `textures` is particletexture, `data` is NUL-terminated
#[no_mangle]
pub unsafe extern "C" fn xrs_particlefont_parse(textures: *mut ParticleTexture, data: *const c_char, load: unsafe extern "C" fn(*const c_char) -> *mut c_void, printf: super::env::Printf) {
    const SYNTAX: Syntax = Syntax { newlines: true, backslash: false, comments: true, quakec: false };
    let mut p = data as *const u8;
    let mut buf = [0u8; TOKEN_SIZE];
    let word = buf.as_mut_ptr();
    // the next word, terminated; None at the end of the line or text
    let mut end = false;
    let mut next = |end: &mut bool| -> Option<usize> {
        if p.is_null() {
            *end = true;
            return None;
        }
        let mut t = Token { text: word, len: 0 };
        p = parse(p, SYNTAX, &mut t);
        *word.add(t.len) = 0;
        *end = p.is_null();
        (!*end && !(t.len == 1 && *word == b'\n')).then_some(t.len)
    };
    let number = || atof(word as *const c_char) as f32;
    let mut name = [0u8; PATH];
    let set_name = |name: &mut [u8; PATH], len: usize| {
        let n = len.min(PATH - 1);
        core::ptr::copy_nonoverlapping(word, name.as_mut_ptr(), n);
        name[n] = 0;
        if len > n {
            printf(c"^3%s:%u: src string unterminated or truncated to %lu bytes: \"%s\"\n".as_ptr(), c"R_InitParticleTexture".as_ptr(), line!(), n as core::ffi::c_ulong, name.as_ptr());
        }
    };
    loop {
        if next(&mut end).is_none() {
            if end {
                return;
            }
            continue; // empty line
        }
        let i = atoi(word as *const c_char);
        let mut st = [0.0, 0.0, 1.0, 1.0];
        name[0] = 0;
        // a name, or the first number of at least four
        if let Some(len) = next(&mut end) {
            set_name(&mut name, len);
            st[0] = number();
            if next(&mut end).is_some() {
                name[0] = 0;
                st[1] = number();
                if next(&mut end).is_some() {
                    st[2] = number();
                    if next(&mut end).is_some() {
                        st[3] = number();
                        let default = b"particles/particlefont.tga\0";
                        name[..default.len()].copy_from_slice(default);
                        if let Some(len) = next(&mut end) {
                            set_name(&mut name, len);
                        }
                    }
                }
            } else {
                st[0] = 0.0;
            }
        }
        if name[0] == 0 {
            printf(c"particles/particlefont.txt: syntax should be texnum x1 y1 x2 y2 texturename or texnum x1 y1 x2 y2 or texnum texturename\n".as_ptr());
            continue;
        }
        if i < 0 || i >= TEXTURES as c_int {
            printf(c"particles/particlefont.txt: texnum %i outside valid range (0 to %i)\n".as_ptr(), i, TEXTURES as c_int);
            continue;
        }
        *textures.add(i as usize) = ParticleTexture { texture: load(name.as_ptr() as *const c_char), st };
    }
}
