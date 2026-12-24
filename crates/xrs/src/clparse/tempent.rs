// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_parse.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! svc_temp_entity (CL_ParseTempEntity): one-off effects. QuakeWorld's numbers mean the same up to the teleport, except
//! that its explosion shows a sprite and its gunshots come with a count.

use super::engine::*;
use super::env::*;
use super::spawn::{beam, particle_effect, ZERO};
use crate::sys::{matrix4x4_s, sfx_s};
use core::ffi::c_int;
use core::ptr::null_mut;

// EFFECT_* of cl_particles.h (cl_parse.c asserts them)
const GUNSHOT: c_int = 1;
const GUNSHOTQUAD: c_int = 2;
const SPIKE: c_int = 3;
const SPIKEQUAD: c_int = 4;
const SUPERSPIKE: c_int = 5;
const SUPERSPIKEQUAD: c_int = 6;
const WIZSPIKE: c_int = 7;
const KNIGHTSPIKE: c_int = 8;
const EXPLOSION: c_int = 9;
const EXPLOSIONQUAD: c_int = 10;
const TAREXPLOSION: c_int = 11;
const TELEPORT: c_int = 12;
const LAVASPLASH: c_int = 13;
const SMALLFLASH: c_int = 14;
const FLAMEJET: c_int = 15;
const BLOOD: c_int = 17;
const SPARK: c_int = 18;
const PLASMABURN: c_int = 19;
const TEI_G3: c_int = 20;
const TEI_SMOKE: c_int = 21;
const TEI_BIGEXPLOSION: c_int = 22;
const TEI_PLASMAHIT: c_int = 23;

/// cl_sound_ric_gunshot
const RIC_GUNSHOT: c_int = 1;
const RIC_GUNSHOTQUAD: c_int = 2;

/// byte of a color to light, 255 is 2
const COLOR: f32 = 2.0 / 255.0;

/// a position in the message, moved out of a wall it is up to `radius` in
unsafe fn position(e: &Env, radius: f32) -> [f32; 3] {
    free(e.vector(), radius)
}

unsafe fn free(mut pos: [f32; 3], radius: f32) -> [f32; 3] {
    let p = pos.as_mut_ptr();
    CL_FindNonSolidLocation(p, p, radius);
    pos
}

unsafe fn sound(sfx: *mut sfx_s, mut pos: [f32; 3]) {
    S_StartSound(-1, 0, sfx, pos.as_mut_ptr(), 1.0, 1.0);
}

/// a spike or bullet on a wall: mostly a tink, sometimes a ricochet
unsafe fn ricochet(e: &Env, pos: [f32; 3]) {
    let cl = e.cl;
    let sfx = if rand() % 5 != 0 {
        (*cl).sfx_tink1
    } else {
        match rand() & 3 {
            1 => (*cl).sfx_ric1,
            2 => (*cl).sfx_ric2,
            _ => (*cl).sfx_ric3,
        }
    };
    sound(sfx, pos);
}

/// one effect at a point, without a direction
unsafe fn at(effect: c_int, count: f32, pos: &[f32; 3]) {
    particle_effect(effect, count, pos, pos, &ZERO, &ZERO);
}

/// the light of an explosion
unsafe fn flash(pos: &[f32; 3], radius: f32, color: [f32; 3], decay: f32, lifetime: f32, ambient: f32) {
    let mut matrix = core::mem::MaybeUninit::<matrix4x4_s>::uninit();
    Matrix4x4_CreateTranslate(matrix.as_mut_ptr(), pos[0] as f64, pos[1] as f64, pos[2] as f64);
    // LIGHTFLAG_NORMALMODE | LIGHTFLAG_REALTIMEMODE
    CL_AllocLightFlash(null_mut(), matrix.as_mut_ptr(), radius, color[0], color[1], color[2], decay, lifetime, null_mut(), -1, 1, 1.0, 0.25, ambient, 1.0, 1.0, 3);
}

/// position, direction in 3 signed bytes, count
unsafe fn splash(e: &Env, effect: c_int) {
    let pos = position(e, 4.0);
    let dir = [e.char() as f32, e.char() as f32, e.char() as f32];
    let count = e.byte();
    particle_effect(effect, count as f32, &pos, &pos, &dir, &dir);
}

unsafe fn explosion(e: &Env, effect: c_int) -> [f32; 3] {
    let pos = position(e, 10.0);
    at(effect, 1.0, &pos);
    sound((*e.cl).sfx_r_exp3, pos);
    pos
}

unsafe fn spike(e: &Env, effect: c_int) {
    let pos = position(e, 4.0);
    at(effect, 1.0, &pos);
    ricochet(e, pos);
}

/// The types both families have. False: not one of them.
unsafe fn common(e: &Env, kind: c_int) -> bool {
    let cl = e.cl;
    match kind {
        0 => spike(e, SPIKE),
        1 => spike(e, SUPERSPIKE),
        4 => {
            explosion(e, TAREXPLOSION);
        }
        5 => beam(e, (*cl).model_bolt, true),
        6 => beam(e, (*cl).model_bolt2, true),
        7 => {
            let pos = position(e, 4.0);
            at(WIZSPIKE, 1.0, &pos);
            sound((*cl).sfx_wizhit, pos);
        }
        8 => {
            let pos = position(e, 4.0);
            at(KNIGHTSPIKE, 1.0, &pos);
            sound((*cl).sfx_knighthit, pos);
        }
        9 => beam(e, (*cl).model_bolt3, false),
        10 => at(LAVASPLASH, 1.0, &e.vector()),
        11 => at(TELEPORT, 1.0, &e.vector()),
        _ => return false,
    }
    true
}

unsafe fn bad(kind: c_int) -> ! {
    Host_Error(c"CL_ParseTempEntity: bad type %d (hex %02X)".as_ptr(), kind, kind)
}

/// CL_ParseTempEntity. By the protocol, not by the loop that found the command: they differ after an svc_serverinfo that
/// changed the protocol in the middle of a message.
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn parse(e: &Env) {
    if e.protocol() == QUAKEWORLD {
        quakeworld(e);
    } else {
        quake(e);
    }
}

unsafe fn quakeworld(e: &Env) {
    let kind = e.byte();
    match kind {
        2 => {
            let radius = e.byte() as f32;
            let pos = position(e, 4.0);
            let (mins, maxs) = (pos.map(|p| p - radius), pos.map(|p| p + radius));
            particle_effect(GUNSHOT, radius, &mins, &maxs, &ZERO, &ZERO);
            if (*e.cl_sound_ric_gunshot).integer & RIC_GUNSHOT != 0 {
                ricochet(e, mins);
            }
        }
        3 => {
            let mut pos = explosion(e, EXPLOSION);
            CL_Effect(pos.as_mut_ptr(), CL_GetModelByIndex((*e.cl).qw_modelindex_s_explod), 0, 6, 10.0);
        }
        12 => {
            let count = e.byte();
            at(BLOOD, count as f32, &position(e, 4.0));
        }
        13 => at(BLOOD, 2.5, &position(e, 4.0)),
        _ => {
            if !common(e, kind) {
                bad(kind);
            }
        }
    }
}

unsafe fn quake(e: &Env) {
    let cl = e.cl;
    let kind = e.byte();
    match kind {
        2 | 57 => {
            let (effect, flag) = if kind == 2 { (GUNSHOT, RIC_GUNSHOT) } else { (GUNSHOTQUAD, RIC_GUNSHOTQUAD) };
            let pos = position(e, 4.0);
            at(effect, 1.0, &pos);
            if (*e.cl_sound_ric_gunshot).integer & flag != 0 {
                ricochet(e, pos);
            }
        }
        3 => {
            explosion(e, EXPLOSION);
        }
        12 => {
            // TE_EXPLOSION2: colors from the palette
            let pos = position(e, 10.0);
            let start = e.byte();
            let length = e.byte();
            // The C read behind the palette if the range goes over its end (or both are missing); here it stops there.
            let start = start.max(0);
            let length = length.max(1).min(256 - start);
            CL_ParticleExplosion2(pos.as_ptr(), start, length);
            let color = (*e.palette)[(rand() % length + start) as usize];
            flash(&pos, 350.0, color.map(|c| c as f32 * COLOR), 700.0, 0.5, 0.25);
            sound((*cl).sfx_r_exp3, pos);
        }
        13 => beam(e, (*cl).model_beam, false),
        16 => {
            // TE_EXPLOSION3: from the Nehahra movie
            let pos = position(e, 10.0);
            let color = [e.coord() * 2.0, e.coord() * 2.0, e.coord() * 2.0];
            CL_ParticleExplosion(pos.as_ptr());
            flash(&pos, 350.0, color, 700.0, 0.5, 0.25);
            sound((*cl).sfx_r_exp3, pos);
        }
        17 => {
            // TE_LIGHTNING4NEH
            e.string();
            beam(e, Mod_ForName(e.text, true, false, core::ptr::null()), false);
        }
        50 => splash(e, BLOOD),
        51 => splash(e, SPARK),
        52 => {
            // TE_BLOODSHOWER
            let (mins, maxs) = (e.vector(), e.vector());
            let speed = e.coord();
            let count = e.ushort();
            particle_effect(BLOOD, count as f32, &mins, &maxs, &[-speed; 3], &[speed; 3]);
        }
        53 => {
            // TE_EXPLOSIONRGB
            let pos = position(e, 10.0);
            CL_ParticleExplosion(pos.as_ptr());
            let color = [e.byte(), e.byte(), e.byte()];
            flash(&pos, 350.0, color.map(|c| c as f32 * COLOR), 700.0, 0.5, 0.25);
            sound((*cl).sfx_r_exp3, pos);
        }
        54 => {
            // TE_PARTICLECUBE
            let (mins, maxs, dir) = (e.vector(), e.vector(), e.vector());
            let count = e.ushort();
            let color = e.byte();
            let gravity = e.byte() != 0;
            let randomvel = e.coord();
            CL_ParticleCube(mins.as_ptr(), maxs.as_ptr(), dir.as_ptr(), count, color, gravity as u8 as f32, randomvel);
        }
        55 | 56 => {
            // TE_PARTICLERAIN, TE_PARTICLESNOW
            let (mins, maxs, dir) = (e.vector(), e.vector(), e.vector());
            let count = e.ushort();
            let color = e.byte();
            CL_ParticleRain(mins.as_ptr(), maxs.as_ptr(), dir.as_ptr(), count, color, kind - 55);
        }
        58 => spike(e, SPIKEQUAD),
        59 => spike(e, SUPERSPIKEQUAD),
        70 => {
            explosion(e, EXPLOSIONQUAD);
        }
        72 => at(SMALLFLASH, 1.0, &position(e, 10.0)),
        73 => {
            // TE_CUSTOMFLASH
            let pos = position(e, 4.0);
            let radius = ((e.byte() + 1) * 8) as f32;
            let lifetime = ((e.byte() + 1) as f64 * (1.0 / 256.0)) as f32;
            let color = [e.byte(), e.byte(), e.byte()];
            flash(&pos, radius, color.map(|c| c as f32 * COLOR), radius / lifetime, lifetime, 1.0);
        }
        74 => {
            // TE_FLAMEJET
            let (pos, dir) = (e.vector(), e.vector());
            let count = e.byte();
            particle_effect(FLAMEJET, count as f32, &pos, &pos, &dir, &dir);
        }
        75 => at(PLASMABURN, 1.0, &position(e, 4.0)),
        76 => {
            // TE_TEI_G3
            let (start, end, dir) = (e.vector(), e.vector(), e.vector());
            CL_ParticleTrail(TEI_G3, 1.0, start.as_ptr(), end.as_ptr(), dir.as_ptr(), dir.as_ptr(), null_mut(), 0, true, true, null_mut(), null_mut(), 1.0);
        }
        77 | 79 => {
            // TE_TEI_SMOKE, TE_TEI_PLASMAHIT: with a direction that nothing uses
            let (effect, radius) = if kind == 77 { (TEI_SMOKE, 4.0) } else { (TEI_PLASMAHIT, 5.0) };
            let pos = e.vector();
            e.vector();
            let count = e.byte();
            at(effect, count as f32, &free(pos, radius));
        }
        78 => {
            explosion(e, TEI_BIGEXPLOSION);
        }
        _ => {
            if !common(e, kind) {
                bad(kind);
            }
        }
    }
}
