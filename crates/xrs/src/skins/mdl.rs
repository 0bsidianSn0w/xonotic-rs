// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The skins of Quake models, which are in the model or in files of their own.

use super::alias::{alloc_textures, from_skin_files, single_scenes};
use super::env::{Env, MAX_QPATH, SUPERCONTENTS_SOLID};
use crate::material::env::material as mf;
use crate::modload::file::File;
use crate::models::env::copy_text;
use crate::sys::{animscene_t, model_t, skinframe_s, texture_t};
use core::ffi::{c_char, c_int, c_void};

/// ALIAS_SKIN_SINGLE
const SINGLE: i32 = 0;

unsafe fn material(env: &Env, m: &model_t, skin: usize, name: &[c_char; MAX_QPATH], image: *mut skinframe_s) {
    let texture = m.data_textures.add(skin * m.num_surfaces as usize);
    (env.loadmaterial)(m.mempool, texture, name.as_ptr(), SUPERCONTENTS_SOLID, mf::WALL, image);
}

/// The skins in the file. A skin can be a group of images that alternate. `count` is the number of all images.
unsafe fn internal(env: &Env, m: &mut model_t, file: File, count: c_int, [width, height]: [c_int; 2]) -> Option<()> {
    m.skinscenes = env.array::<animscene_t>(m, m.numskins.max(0) as usize);
    alloc_textures(env, m, count);
    let (mut at, mut skin) = (0, 0);
    let size = (width as usize).checked_mul(height as usize)?;
    for i in 0..m.numskins {
        let single = file.record(at, 4)?.ne(0) == SINGLE;
        at += 4;
        let (mut images, mut interval) = (1, 0.1);
        if !single {
            images = file.record(at, 4)?.le(0);
            [interval] = file.record(at + 4, 4)?.le_floats(0);
            at += 4 + 4 * usize::try_from(images).ok()?;
            if interval < 0.01 {
                (env.printf)(c"%s has an invalid interval %f, changing to 0.1\n".as_ptr(), m.name.as_ptr(), interval as f64);
                interval = 0.1;
            }
        }
        let scene = &mut *m.skinscenes.offset(i as isize);
        (env.snprintf)(scene.name.as_mut_ptr(), scene.name.len(), c"skin %i".as_ptr(), i);
        scene.firstframe = skin;
        scene.framecount = images;
        scene.framerate = 1.0 / interval;
        scene.loop_ = 1;
        for j in 0..images {
            let mut name = [0 as c_char; MAX_QPATH];
            if images > 1 {
                (env.snprintf)(name.as_mut_ptr(), name.len(), c"%s_%i_%i".as_ptr(), m.name.as_ptr(), i, j);
            } else {
                (env.snprintf)(name.as_mut_ptr(), name.len(), c"%s_%i".as_ptr(), m.name.as_ptr(), i);
            }
            let pixels = file.records(at, 1, size)?.bytes();
            if skin >= count {
                return None;
            }
            let texture = m.data_textures.add(skin as usize * m.num_surfaces as usize);
            if !(env.loadtexture)(m.mempool, m.name.as_ptr(), texture, name.as_ptr(), false, false, env.skinflags(), mf::WALL) {
                let flags = env.skinflags() & (super::env::texf::MIPMAP | super::env::texf::PICMIP);
                let image = (env.loadquake)(name.as_ptr(), flags, 1, *env.r_fullbrights, pixels.as_ptr(), width, height);
                material(env, m, skin as usize, &name, image);
            }
            at += size;
            skin += 1;
        }
    }
    Some(())
}

/// an array with room for one more
unsafe fn grow<T>(env: &Env, m: &model_t, old: *mut T, used: usize, size: usize) -> *mut T {
    let new = env.array::<T>(m, size);
    if !old.is_null() {
        core::ptr::copy_nonoverlapping(old, new, used);
        (env.free)(old as *mut c_void);
    }
    new
}

/// Skins that don't exist in the model, but do exist as external images: they have the next numbers
/// TODO: support shaders here?
unsafe fn external(env: &Env, m: &mut model_t, mut count: usize) {
    loop {
        let mut name = [0 as c_char; MAX_QPATH];
        (env.snprintf)(name.as_mut_ptr(), name.len(), c"%s_%i".as_ptr(), m.name.as_ptr(), m.numskins);
        let image = (env.loadexternal)(name.as_ptr(), env.skinflags(), false, false);
        if image.is_null() {
            return;
        }
        let (skins, surfaces) = (m.numskins as usize, m.num_surfaces as usize);
        m.skinscenes = grow::<animscene_t>(env, m, m.skinscenes, skins, skins + 1);
        m.data_textures = grow::<texture_t>(env, m, m.data_textures, surfaces * count, surfaces * (count + 1));
        material(env, m, count, &name, image);
        let scene = &mut *m.skinscenes.add(skins);
        if !copy_text(scene.name.as_mut_ptr(), name.as_ptr(), scene.name.len()) {
            (env.truncated)(c"Mod_IDP0_Load".as_ptr(), scene.name.len(), scene.name.as_ptr());
        }
        scene.firstframe = count as c_int;
        scene.framecount = 1;
        scene.framerate = 10.0;
        scene.loop_ = 1;

        m.num_textures += 1;
        m.numskins += 1;
        count += 1;

        // fix up the pointers since they are pointing at the old textures array
        // FIXME: this is a hack!
        // (groups without skins can make more skins than textures)
        for j in 0..m.numskins.wrapping_mul(m.num_surfaces).min(m.num_textures).max(0) as usize {
            let texture = m.data_textures.add(j);
            (*texture).currentframe = texture;
        }
    }
}

/// The skins of a Quake model: `skins` is where they start in the file, `count` how many images there are, `size` how
/// large they are. False if the file is broken.
///
/// # Safety
/// `env` as the engine sets it up, the model that is being loaded with its geometry, the file up to `bufferend`.
#[no_mangle]
pub unsafe extern "C" fn xrs_skins_mdl(env: *const Env, model: *mut model_t, skins: *const u8, bufferend: *const u8, count: c_int, width: c_int, height: c_int) -> bool {
    let env = &*env;
    // this sets the number of skins if there are any
    let files = (env.loadskinfiles)();
    if !files.is_null() {
        let m = &mut *model;
        m.skinscenes = env.array::<animscene_t>(m, m.numskins.max(0) as usize);
        from_skin_files(env, m, files);
        single_scenes(m);
        return true;
    }
    let Some(file) = File::new(skins, bufferend) else { return false };
    if internal(env, &mut *model, file, count, [width, height]).is_none() {
        return false;
    }
    external(env, &mut *model, count as usize);
    true
}
