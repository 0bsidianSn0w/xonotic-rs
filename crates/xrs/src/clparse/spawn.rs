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

//! What the messages of both protocol families share for entities and effects: sounds, baselines, static entities,
//! lightning beams and single particle effects.

use super::engine::*;
use super::env::*;
use crate::sys::{beam_t, entity_t, model_s};
use core::ffi::c_int;
use core::ptr::null_mut;

const SND_VOLUME: c_int = 1;
const SND_ATTENUATION: c_int = 2;
const SND_LARGEENTITY: c_int = 8;
const SND_LARGESOUND: c_int = 16;
const SND_SPEEDUSHORT4000: c_int = 32;
const DEFAULT_VOLUME: c_int = 255;
pub const ZERO: [f32; 3] = [0.0; 3];

/// CL_ParseStartSoundPacket
///
/// # Safety
/// As all of clparse: `e` is the C's table (see `Env`).
pub unsafe fn start_sound(e: &Env, large_index: bool) {
    let attenuation_of = |b: c_int| (b as f64 / 64.0) as f32;
    let mut volume = DEFAULT_VOLUME;
    let mut attenuation = 1.0;
    let mut speed = 1.0;
    let (mut channel, entity, sound);
    if e.protocol() == QUAKEWORLD {
        channel = e.short();
        if channel & 1 << 15 != 0 {
            volume = e.byte();
        }
        if channel & 1 << 14 != 0 {
            attenuation = attenuation_of(e.byte());
        }
        entity = channel >> 3 & 1023;
        channel &= 7;
        sound = e.byte();
    } else {
        let fields = e.byte();
        if fields & SND_VOLUME != 0 {
            volume = e.byte();
        }
        if fields & SND_ATTENUATION != 0 {
            attenuation = attenuation_of(e.byte());
        }
        if fields & SND_SPEEDUSHORT4000 != 0 {
            speed = e.ushort() as f32 / 4000.0;
        }
        if fields & SND_LARGEENTITY != 0 {
            entity = e.ushort();
            channel = e.char();
        } else {
            channel = e.ushort();
            entity = channel >> 3;
            channel &= 7;
        }
        sound = if large_index || fields & SND_LARGESOUND != 0 || matches!(e.protocol(), BJP2 | BJP3) { e.ushort() } else { e.byte() };
    }
    let mut pos = e.vector();
    if !(0..MAX_SOUNDS).contains(&sound) {
        return Con_Printf(c"CL_ParseStartSoundPacket: sound_num (%i) >= MAX_SOUNDS (%i)\n".as_ptr(), sound, MAX_SOUNDS);
    }
    if entity >= MAX_EDICTS {
        return Con_Printf(c"CL_ParseStartSoundPacket: ent = %i".as_ptr(), entity);
    }
    room_for(e, entity);
    let volume = volume as f32 / 255.0;
    if !CL_VM_Event_Sound(sound, volume, channel, attenuation, entity, pos.as_mut_ptr(), 0, speed) {
        // read here: the QuakeC may have changed it
        let sfx = (*e.cl).sound_precache[sound as usize];
        S_StartSound_StartPosition_Flags(entity, channel, sfx, pos.as_mut_ptr(), volume, attenuation, 0.0, 0, speed);
    }
}

/// CL_ParseStaticSound
///
/// # Safety
/// See `start_sound`.
pub unsafe fn static_sound(e: &Env, large: bool) {
    let mut org = e.vector();
    let sound = if large { e.ushort() } else { e.byte() };
    if !(0..MAX_SOUNDS).contains(&sound) {
        return Con_Printf(c"CL_ParseStaticSound: sound_num(%i) >= MAX_SOUNDS (%i)\n".as_ptr(), sound, MAX_SOUNDS);
    }
    let volume = e.byte();
    let attenuation = e.byte();
    S_StaticSound((*e.cl).sound_precache[sound as usize], org.as_mut_ptr(), volume as f32 / 255.0, attenuation as f32);
}

/// Grows cl.entities if `entity` (below MAX_EDICTS) isn't in it yet
///
/// # Safety
/// See `start_sound`.
#[inline]
pub unsafe fn room_for(e: &Env, entity: c_int) {
    if entity >= (*e.cl).max_entities {
        CL_ExpandEntities(entity);
    }
}

/// svc_spawnbaseline and its variants; `name` is what the error message calls it
///
/// # Safety
/// See `start_sound`.
pub unsafe fn spawn_baseline(e: &Env, large: bool, name: &core::ffi::CStr) {
    let i = e.ushort();
    if i >= MAX_EDICTS {
        Host_Error(c"CL_ParseServerMessage: %s: invalid entity number %i".as_ptr(), name.as_ptr(), i);
    }
    room_for(e, i);
    baseline(e, (*e.cl).entities.add(i as usize), large);
}

/// CL_ParseBaseline
unsafe fn baseline(e: &Env, ent: *mut entity_t, large: bool) {
    let state = &raw mut (*ent).state_baseline;
    state.copy_from_nonoverlapping(e.defaultstate, 1);
    let s = &mut *state;
    s.active = 1;
    if large {
        s.modelindex = e.short() as u16;
        s.frame = e.short() as u16;
    } else {
        s.modelindex = if matches!(e.protocol(), BJP | BJP2 | BJP3) { e.short() } else { e.byte() } as u16;
        s.frame = e.byte() as u16;
    }
    s.colormap = e.byte() as u8;
    s.skin = e.byte() as u8;
    for i in 0..3 {
        s.origin[i] = e.coord();
        s.angles[i] = e.angle();
    }
    (&raw mut (*ent).state_current).copy_from_nonoverlapping(state, 1);
    (&raw mut (*ent).state_previous).copy_from_nonoverlapping(state, 1);
}

/// CL_ParseStatic
///
/// # Safety
/// See `start_sound`.
pub unsafe fn static_entity(e: &Env, large: bool) {
    let cl = e.cl;
    if (*cl).num_static_entities >= (*cl).max_static_entities {
        Host_Error(c"Too many static entities".as_ptr());
    }
    let ent = (*cl).static_entities.add((*cl).num_static_entities as usize);
    (*cl).num_static_entities += 1;
    baseline(e, ent, large);
    let s = &(*ent).state_baseline;
    if s.modelindex == 0 {
        Con_DPrintf(c"svc_parsestatic: static entity without model at %f %f %f\n".as_ptr(), s.origin[0] as f64, s.origin[1] as f64, s.origin[2] as f64);
        (*cl).num_static_entities -= 1;
        return;
    }
    let r = &mut (*ent).render;
    r.model = CL_GetModelByIndex(s.modelindex as c_int);
    r.framegroupblend[0].frame = s.frame as c_int;
    r.framegroupblend[0].lerp = 1.0;
    // make torches play out of sync: lhrandom(-10, -1)
    r.framegroupblend[0].start = (rand() as f64 + 0.5) / (e.rand_max as f64 + 1.0) * 9.0 + -10.0;
    r.skinnum = s.skin as c_int;
    r.effects = s.effects;
    r.alpha = 1.0;
    let (o, a) = (s.origin.map(f64::from), s.angles.map(f64::from));
    Matrix4x4_CreateFromQuakeEntity(&mut r.matrix, o[0], o[1], o[2], a[0], a[1], a[2], 1.0);
    r.allowdecals = 1;
    CL_UpdateRenderEntity(r);
}

/// CL_ParseEffect, CL_ParseEffect2 (`large`)
///
/// # Safety
/// See `start_sound`.
pub unsafe fn effect(e: &Env, large: bool) {
    let mut org = e.vector();
    let model = if large { e.ushort() } else { e.byte() };
    let start = if large { e.ushort() } else { e.byte() };
    let count = e.byte();
    let rate = e.byte();
    CL_Effect(org.as_mut_ptr(), CL_GetModelByIndex(model), start, count, rate as f32);
}

/// CL_NewBeam: a beam from `start` to `end` for 0.2 seconds, in place of the entity's last one
///
/// # Safety
/// `e` is the C's table; `start` and `end` point to 3 floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_new_beam(e: *const Env, mut ent: c_int, start: *const f32, end: *const f32, model: *mut model_s, lightning: c_int) {
    let e = &*e;
    if ent >= MAX_EDICTS {
        Con_Printf(c"CL_NewBeam: invalid entity number %i\n".as_ptr(), ent);
        ent = 0;
    }
    room_for(e, ent);
    let cl = e.cl;
    let beams: &mut [beam_t] = match (*cl).max_beams {
        n if n > 0 => core::slice::from_raw_parts_mut((*cl).beams, n as usize),
        _ => &mut [],
    };
    let same = if ent != 0 { beams.iter().position(|b| b.entity == ent) } else { None };
    let Some(i) = same.or_else(|| beams.iter().position(|b| b.model.is_null())) else {
        return Con_DPrint(c"beam list overflow!\n".as_ptr());
    };
    (*cl).num_beams = (*cl).num_beams.max(i as c_int + 1);
    let b = &mut beams[i];
    b.entity = ent;
    b.lightning = lightning;
    b.model = model;
    b.endtime = ((*cl).mtime[0] + 0.2) as f32;
    b.start = *(start as *const [f32; 3]);
    b.end = *(end as *const [f32; 3]);
}

/// CL_ParseBeam
///
/// # Safety
/// See `start_sound`.
pub unsafe fn beam(e: &Env, model: *mut model_s, lightning: bool) {
    let mut ent = e.ushort();
    let start = e.vector();
    let end = e.vector();
    if ent >= MAX_EDICTS {
        Con_Printf(c"CL_ParseBeam: invalid entity number %i\n".as_ptr(), ent);
        ent = 0;
    }
    xrs_cl_new_beam(e, ent, start.as_ptr(), end.as_ptr(), model, lightning as c_int);
}

/// CL_ParseTrailParticles
///
/// # Safety
/// See `start_sound`.
pub unsafe fn trail_particles(e: &Env) {
    let mut entity = e.ushort();
    if entity >= MAX_EDICTS {
        entity = 0;
    }
    room_for(e, entity);
    let effect = e.ushort();
    let start = e.vector();
    let end = e.vector();
    let ent = if entity > 0 { (*e.cl).entities.add(entity as usize) } else { null_mut() };
    CL_ParticleTrail(effect, 1.0, start.as_ptr(), end.as_ptr(), ZERO.as_ptr(), ZERO.as_ptr(), ent, 0, true, true, null_mut(), null_mut(), 1.0);
}

/// CL_ParsePointParticles, CL_ParsePointParticles1 (`short`: one particle that stands still)
///
/// # Safety
/// See `start_sound`.
pub unsafe fn point_particles(e: &Env, short: bool) {
    let effect = e.ushort();
    let origin = e.vector();
    let (velocity, count) = if short {
        (ZERO, 1)
    } else {
        let v = e.vector();
        (v, e.ushort())
    };
    particle_effect(effect, count as f32, &origin, &origin, &velocity, &velocity);
}

/// CL_ParticleEffect without an entity and a color
#[inline]
pub unsafe fn particle_effect(effect: c_int, count: f32, mins: &[f32; 3], maxs: &[f32; 3], vmins: &[f32; 3], vmaxs: &[f32; 3]) {
    CL_ParticleEffect(effect, count, mins.as_ptr(), maxs.as_ptr(), vmins.as_ptr(), vmaxs.as_ptr(), null_mut(), 0);
}
