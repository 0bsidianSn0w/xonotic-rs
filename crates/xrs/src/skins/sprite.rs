// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_sprite.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Sprites.

use super::env::{texf, Env, DEDICATED, MAX_QPATH, SUPERCONTENTS_OPAQUE, SUPERCONTENTS_SOLID};
use crate::material::env::material as mf;
use crate::modload::file::{File, Record};
use crate::sys::*;
use crate::v4::c_int as int;
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{addr_of_mut, null_mut};

/// SPRITE_VERSION, SPRITEHL_VERSION, SPRITE32_VERSION
const QUAKE: i32 = 1;
const HALFLIFE: i32 = 2;
const COLORS32: i32 = 32;
/// SPR_VP_PARALLEL
const PARALLEL: c_int = 2;
/// SPRHL_*: how a Half-Life sprite is drawn
const HL_OPAQUE: i32 = 0;
const HL_ADDITIVE: i32 = 1;
const HL_INDEXALPHA: i32 = 2;
const HL_ALPHATEST: i32 = 3;

type Palette = [[u8; 4]; 256];

/// where a sprite file is broken in a way that the C doesn't notice
unsafe fn broken(env: &Env, m: *const model_t) {
    (env.error)(c"model %s is broken (data out of bounds)".as_ptr(), (*m).name.as_ptr());
}

/// `Mod_SpriteSetupTexture`
unsafe fn setup_texture(env: &Env, m: &model_t, i: usize, image: *mut skinframe_s, fullbright: bool, additive: bool) {
    let image = if image.is_null() { (env.loadmissing)() } else { image };
    let t = &mut *m.data_textures.add(i);
    t.offsetmapping = dpoffsetmapping_technique_s::OFFSETMAPPING_OFF;
    t.offsetscale = 1.0;
    t.offsetbias = 0.0;
    t.specularscalemod = 1.0;
    t.specularpowermod = 1.0;
    t.basealpha = 1.0;
    let mut flags = mf::WALL;
    if fullbright {
        flags |= mf::FULLBRIGHT;
    }
    if additive {
        flags |= mf::ADD | mf::BLENDED | mf::NOSHADOW;
    } else if (*image).hasalpha {
        flags |= mf::ALPHA | mf::BLENDED | mf::NOSHADOW;
    }
    t.basematerialflags = flags;
    t.currentmaterialflags = flags;
    t.shaderpasses[0] = (env.createpass)(m.mempool, image);
    t.materialshaderpass = t.shaderpasses[0];
    t.currentskinframe = image;
    t.surfaceflags = 0;
    t.supercontents = SUPERCONTENTS_SOLID | if flags & mf::BLENDED == 0 { SUPERCONTENTS_OPAQUE } else { 0 };
    t.transparentsort = dptransparentsort_category_e::TRANSPARENTSORT_DISTANCE;
    // WHEN ADDING DEFAULTS HERE, REMEMBER TO PUT DEFAULTS IN ALL LOADERS
    // JUST GREP FOR "specularscalemod = 1".
}

/// what all sprites have in common
unsafe fn start(env: &Env, m: &mut model_t, name: &'static CStr) {
    m.modeldatatypestring = name.as_ptr();
    m.type_ = modtype_e::mod_sprite;
    m.Draw = env.drawsprite;
    m.DrawDepth = None;
    m.DrawLight = None;
}

/// numbers of frames, type and synctype
unsafe fn header(m: *mut model_t, frames: i32, kind: i32, sync: i32) {
    (*m).numframes = frames;
    (*m).sprite.sprnum_type = kind;
    // any number, as in the file
    *(addr_of_mut!((*m).synctype) as *mut i32) = sync;
}

/// LadyHavoc: hack to allow sprites to be non-fullbright
fn fullbright(m: &model_t) -> bool {
    !m.name.iter().take_while(|&&c| c != 0).any(|&c| c == b'!' as c_char)
}

/// The rectangle of a frame, and the square of the distance to its farthest corner
fn rectangle(left: i32, up: i32, width: i32, height: i32) -> (mspriteframe_t, i32) {
    let f = mspriteframe_t { left: left as f32, right: left.wrapping_add(width) as f32, up: up as f32, down: up.wrapping_sub(height) as f32 };
    let larger = |a: f32, b: f32| int(if a * a > b * b { a * a } else { b * b });
    (f, larger(f.left, f.right).wrapping_add(larger(f.up, f.down)))
}

unsafe fn finish(m: &mut model_t, radius2: f32) {
    let radius = (radius2 as f64).sqrt() as f32;
    m.normalmins = [-radius; 3];
    m.yawmins = [-radius; 3];
    m.rotatedmins = [-radius; 3];
    m.normalmaxs = [radius; 3];
    m.yawmaxs = [radius; 3];
    m.rotatedmaxs = [radius; 3];
    m.radius = radius;
    m.radius2 = radius * radius;
    // TODO: Note that isanimated only means whether vertices change due to the animation. This may happen due to
    // sprframe parameters changing. Mere texture chanegs OTOH shouldn't require isanimated to be 1.
    m.surfmesh.isanimated = m.numframes > 1 || (!m.animscenes.is_null() && (*m.animscenes).framecount > 1);
}

/// Reads one frame or group after the other
#[derive(Clone, Copy)]
struct Reader<'a> {
    file: File<'a>,
    at: usize,
    /// bytes per pixel
    bytes: i64,
}

struct Image<'a> {
    origin: [i32; 2],
    size: [i32; 2],
    pixels: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, size: usize) -> Option<Record<'a>> {
        let r = self.file.record(self.at, size)?;
        self.at += size;
        Some(r)
    }
    /// the number of images that alternate, and the time for each if there is a group
    fn group(&mut self) -> Option<(i32, Option<f32>)> {
        if self.take(4)?.le(0) == 0 {
            return Some((1, None));
        }
        let count = self.take(4)?.le(0);
        // only the first interval is used
        let [interval] = self.file.record(self.at, 4)?.le_floats(0);
        self.at = self.at.checked_add(usize::try_from(count).ok()?.checked_mul(4)?)?;
        Some((count, Some(interval)))
    }
    fn image(&mut self) -> Option<Image<'a>> {
        let h = self.take(16)?;
        let size = [h.le(8), h.le(12)];
        let bytes = usize::try_from((size[0] as i64 * size[1] as i64).checked_mul(self.bytes)?).ok()?;
        Some(Image { origin: [h.le(0), h.le(4)], size, pixels: self.take(bytes)?.0 })
    }
    /// the number of all images of a sprite with that many frames
    fn count(mut self, frames: i32) -> Option<i32> {
        let mut total = 0i32;
        for _ in 0..frames {
            let (images, _) = self.group()?;
            for _ in 0..images {
                self.image()?;
            }
            total = total.checked_add(images)?;
        }
        Some(total)
    }
}

/// the image of a frame: a file with that name replaces what the sprite has
unsafe fn load_image(env: &Env, m: &model_t, image: &Image, bytes: i64, name: &[c_char; MAX_QPATH], flags: c_int, palette: *const u32) -> *mut skinframe_s {
    let external = (env.loadexternal)(name.as_ptr(), flags | texf::COMPRESS, false, false);
    if !external.is_null() {
        return external;
    }
    let [width, height] = image.size;
    let count = width as usize * height as usize;
    let pixels = env.array::<[u8; 4]>(m, count);
    if bytes == 4 {
        for (out, p) in core::slice::from_raw_parts_mut(pixels, count).iter_mut().zip(image.pixels.chunks_exact(4)) {
            *out = [p[2], p[1], p[0], p[3]];
        }
    } else {
        (env.copy8bit)(image.pixels.as_ptr(), pixels as *mut u8, count as c_int, palette);
    }
    let skinframe = (env.loadbgra)(name.as_ptr(), flags, pixels as *const u8, width, height, 0, 0, 0, false);
    (env.free)(pixels as *mut c_void);
    skinframe
}

/// `Mod_Sprite_SharedSetup`: all frames, which start at `at` in the file
unsafe fn load_frames(env: &Env, model: *mut model_t, file: File, at: usize, bytes: i64, palette: *const u32, additive: bool) -> Option<()> {
    let m = &mut *model;
    if m.numframes < 1 {
        (env.error)(c"Mod_Sprite_SharedSetup: Invalid # of frames: %d".as_ptr(), m.numframes);
    }
    let on = |cvar: *const c_int, flag: c_int| if *cvar != 0 { flag } else { 0 };
    let compress = if *env.texturecompression != 0 { on(env.texturecompression_sprites, texf::COMPRESS) } else { 0 };
    let flags = on(env.r_mipsprites, texf::MIPMAP) | compress | texf::ISSPRITE | texf::PICMIP | texf::ALPHA | texf::CLAMP;
    let fullbright = fullbright(m);

    let mut r = Reader { file, at, bytes };
    let total = r.count(m.numframes)?;
    m.animscenes = env.array(m, m.numframes as usize);
    m.sprite.sprdata_frames = env.array(m, total as usize);
    m.num_textures = total;
    m.num_texturesperskin = 1;
    m.data_textures = env.array(m, total as usize);

    let (mut n, mut radius2) = (0, 0.0f32);
    for i in 0..m.numframes {
        let (images, interval) = r.group()?;
        let interval = interval.unwrap_or(0.1);
        if interval < 0.01 {
            (env.error)(c"Mod_Sprite_SharedSetup: invalid interval".as_ptr());
        }
        let scene = &mut *m.animscenes.offset(i as isize);
        (env.snprintf)(scene.name.as_mut_ptr(), scene.name.len(), c"frame %i".as_ptr(), i);
        scene.firstframe = n as c_int;
        scene.framecount = images;
        scene.framerate = 1.0 / interval;
        scene.loop_ = 1;
        for j in 0..images {
            let image = r.image()?;
            let [width, height] = image.size;
            let (frame, distance) = rectangle(image.origin[0], image.origin[1], width, height);
            *m.sprite.sprdata_frames.add(n) = frame;
            if radius2 < distance as f32 {
                radius2 = distance as f32;
            }
            if *env.clientstate != DEDICATED {
                let mut skinframe = null_mut();
                // note: Nehahra's null.spr has width == 0 and height == 0
                if width > 0 && height > 0 {
                    let mut name = [0 as c_char; MAX_QPATH];
                    if images > 1 {
                        (env.snprintf)(name.as_mut_ptr(), name.len(), c"%s_%i_%i".as_ptr(), m.name.as_ptr(), i, j);
                    } else {
                        (env.snprintf)(name.as_mut_ptr(), name.len(), c"%s_%i".as_ptr(), m.name.as_ptr(), i);
                    }
                    skinframe = load_image(env, m, &image, bytes, &name, flags, palette);
                }
                setup_texture(env, m, n, skinframe, fullbright, additive);
            }
            n += 1;
        }
    }
    finish(m, radius2);
    Some(())
}

/// The palette of a Half-Life sprite as BGRA, from the 768 bytes at `at` of the file
fn halflife_palette(file: File, at: usize, rendermode: i32) -> Option<Palette> {
    let colors = file.records(at, 256usize, 3)?;
    let mut palette = [[0; 4]; 256];
    for (i, (out, c)) in palette.iter_mut().zip(colors.iter()).enumerate() {
        *out = [c.0[2], c.0[1], c.0[0], 255];
        if rendermode == HL_INDEXALPHA {
            // Only the last color should count here, but the C moves on, into the pixels of the first frame. That
            // stays, so sprites look the same.
            let byte = |k: usize| file.record(at + 765 + 3 * i + k, 1).map_or(0, |b| b.0[0]);
            *out = [byte(2), byte(1), byte(0), i as u8];
        }
    }
    if rendermode == HL_ALPHATEST {
        // should this use alpha test or alpha blend?  (currently blend)
        palette[255] = [0; 4];
    }
    Some(palette)
}

unsafe fn load_idsp(env: &Env, m: *mut model_t, file: File) -> Option<()> {
    let version = file.record(0, 8)?.le(4);
    match version {
        QUAKE | COLORS32 => {
            let h = file.record(0, 36)?;
            header(m, h.le(24), h.le(8), h.le(32));
            load_frames(env, m, file, 36, if version == COLORS32 { 4 } else { 1 }, env.palette, false)
        }
        HALFLIFE => {
            let h = file.record(0, 42)?;
            header(m, h.le(28), h.le(8), h.le(36));
            let rendermode = h.ne(12);
            let colors = h.le_short(40) as u16 as c_int;
            if colors != 256 {
                (env.error)(c"Mod_IDSP_Load: unexpected number of palette colors %i (should be 256)".as_ptr(), colors);
            }
            let palette = halflife_palette(file, 42, rendermode)?;
            if !(HL_OPAQUE..=HL_ALPHATEST).contains(&rendermode) {
                // the C prints the number of colors here
                (env.error)(c"Mod_IDSP_Load: unknown texFormat (%i, should be 0, 1, 2, or 3)".as_ptr(), colors);
            }
            load_frames(env, m, file, 42 + 768, 1, palette.as_ptr() as *const u32, rendermode == HL_ADDITIVE)
        }
        _ => {
            (env.error)(
                c"Mod_IDSP_Load: %s has wrong version number (%i). Only %i (quake), %i (HalfLife), and %i (sprite32) supported".as_ptr(),
                (*m).name.as_ptr(),
                version,
                QUAKE,
                HALFLIFE,
                COLORS32,
            );
            None
        }
    }
}

/// `Mod_IDSP_Load`: sprites of Quake and Half-Life
///
/// # Safety
/// `env` as the engine sets it up, the model that is being loaded, the whole file.
#[no_mangle]
pub unsafe extern "C" fn xrs_skins_idsp(env: *const Env, model: *mut model_t, buffer: *const u8, bufferend: *const u8) {
    let env = &*env;
    start(env, &mut *model, c"SPR1");
    if File::new(buffer, bufferend).and_then(|file| load_idsp(env, model, file)).is_none() {
        broken(env, model);
    }
}

unsafe fn load_ids2(env: &Env, model: *mut model_t, file: File) -> Option<()> {
    let h = file.record(0, 12)?;
    let m = &mut *model;
    if h.le(4) != 2 {
        (env.error)(c"Mod_IDS2_Load: %s has wrong version number (%i should be 2 (quake 2)".as_ptr(), m.name.as_ptr(), h.le(4));
    }
    header(m, h.le(8), PARALLEL, synctype_e::ST_SYNC as i32);
    if m.numframes < 1 {
        (env.error)(c"Mod_IDS2_Load: Invalid # of frames: %d".as_ptr(), m.numframes);
    }
    let frames = file.records(12, m.numframes, 80)?;
    let count = m.numframes as usize;
    m.animscenes = env.array(m, count);
    m.sprite.sprdata_frames = env.array(m, count);
    m.num_textures = m.numframes;
    m.num_texturesperskin = 1;
    m.data_textures = env.array(m, count);
    let mut radius2 = 0.0f32;
    for (i, f) in frames.iter().enumerate() {
        let scene = &mut *m.animscenes.add(i);
        (env.snprintf)(scene.name.as_mut_ptr(), scene.name.len(), c"frame %i".as_ptr(), i as c_int);
        scene.firstframe = i as c_int;
        scene.framecount = 1;
        scene.framerate = 10.0;
        scene.loop_ = 1;
        // note that sp2 origin[0] is positive, where as it is negative in spr/spr32/hlspr
        let (frame, distance) = rectangle(f.le(8).wrapping_neg(), f.le(12), f.le(0), f.le(4));
        *m.sprite.sprdata_frames.add(i) = frame;
        if radius2 < distance as f32 {
            radius2 = distance as f32;
        }
    }
    if *env.clientstate != DEDICATED {
        let flags = (if *env.r_mipsprites != 0 { texf::MIPMAP } else { 0 }) | texf::ISSPRITE | texf::PICMIP | texf::COMPRESS | texf::ALPHA | texf::CLAMP;
        let fullbright = fullbright(m);
        for (i, f) in frames.iter().enumerate() {
            let name = f.ptr(16);
            let mut image = (env.loadexternal)(name, flags, false, false);
            if image.is_null() {
                (env.printf)(c"^1Mod_IDS2_Load: failed to load %s".as_ptr(), name);
                image = (env.loadmissing)();
            }
            setup_texture(env, m, i, image, fullbright, false);
        }
    }
    finish(m, radius2);
    Some(())
}

/// `Mod_IDS2_Load`: sprites of Quake 2, which name their images
///
/// # Safety
/// `env` as the engine sets it up, the model that is being loaded, the whole file and a 0 byte after it.
#[no_mangle]
pub unsafe extern "C" fn xrs_skins_ids2(env: *const Env, model: *mut model_t, buffer: *const u8, bufferend: *const u8) {
    let env = &*env;
    start(env, &mut *model, c"SPR2");
    if File::new(buffer, bufferend).and_then(|file| load_ids2(env, model, file)).is_none() {
        broken(env, model);
    }
}
