// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_main.c (CSQC_RelinkAllEntities, CL_Relink*, CL_NewTempEntity, CL_Effect, CL_Beam_CalculatePositions) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Fills the scene for a frame: the world, static entities, beams, effects and nails. Some of these are "temporary
//! entities", which the scene has a fixed number of per frame.

use super::*;
use crate::clents::{xrs_ent_update_render, xrs_frameblend};
use crate::cltrace::c_int as float_to_int;
use crate::msg::write::c_int_f64;
use crate::particles::verts::sin_cos;
use crate::sys::{effect_s, framegroupblend_t};
use core::f64::consts::PI;
use core::ptr::{addr_of_mut, null_mut};

extern "C" {
    fn rand() -> c_int;
}
#[cfg(windows)]
const RAND_MAX: f64 = 32767.0;
#[cfg(not(windows))]
const RAND_MAX: f64 = 2147483647.0;

const RENDER_SHADOW: c_int = 65536;
const RENDER_LIGHT: c_int = 131072;
const EF_ADDITIVE: c_int = 32;
const EF_FULLBRIGHT: c_int = 512;
const EF_NOSHADOW: c_int = 4096;
const EF_NODEPTHTEST: c_int = 8192;
const ENTMASK_ENGINE: c_int = 1;
const ENTMASK_ENGINEVIEWMODELS: c_int = 2;
/// XRS_BLEND_DEVELOPER of xrs_ents.h: prints when an entity's frame isn't in its model
const BLEND_DEVELOPER: c_int = 4;

/// CSQC_RelinkAllEntities (but the view blend): the order here is the order in the scene.
///
/// # Safety
/// `f` is filled in from the client; the scene has no entities yet, or some from CSQC.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_relink(f: *const Frame, drawmask: c_int) {
    let f = &*f;
    world(f);
    add(f.scene, f.scenemesh);
    static_entities(f);
    beams(f);
    effects(f);
    lights::relink(f);
    if drawmask & ENTMASK_ENGINE != 0 {
        network::link_all(f);
        if drawmask & ENTMASK_ENGINEVIEWMODELS != 0 {
            network::link(f, addr_of_mut!((*f.ent.cl).viewent));
        }
        nails(f);
    }
}

#[inline(always)]
unsafe fn add(scene: *mut Scene, ent: *mut entity_render_t) {
    *(*scene).entities.add((*scene).numentities as usize) = ent;
    (*scene).numentities += 1;
}

/// CL_NewTempEntity: an entity for this frame, already in the scene, or null if there is no room
///
/// # Safety
/// `scene` is the engine's.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_new_tempentity(scene: *mut Scene, shadertime: f64) -> *mut entity_render_t {
    if (*scene).numentities >= (*scene).maxentities {
        return null_mut();
    }
    if (*scene).numtempentities >= (*scene).maxtempentities {
        // there is more room in the next frame: in this one the scene points to them already, so they can't move
        (*scene).expandtempentities = true;
        return null_mut();
    }
    let ent = (*scene).tempentities.add((*scene).numtempentities as usize);
    (*scene).numtempentities += 1;
    core::ptr::write_bytes(ent, 0, 1);
    add(scene, ent);
    (*ent).shadertime = shadertime;
    (*ent).alpha = 1.0;
    (*ent).colormod = [1.0; 3];
    (*ent).glowmod = [1.0; 3];
    ent
}

/// CL_RelinkWorld
unsafe fn world(f: &Frame) {
    let cl = f.ent.cl;
    let ent = addr_of_mut!((*(*cl).entities).render);
    *(addr_of_mut!((*ent).matrix) as *mut Matrix4x4) = Matrix4x4::IDENTITY;
    (*ent).flags = if f.ent.fullbright { RENDER_SHADOW } else { RENDER_SHADOW | RENDER_LIGHT };
    (*ent).colormod = [1.0; 3];
    (*ent).glowmod = [1.0; 3];
    (*ent).allowdecals = 1;
    xrs_ent_update_render(ent, (*cl).time, f.ent.blendflags);
    (*f.scene).worldentity = ent;
    (*f.scene).worldmodel = (*cl).worldmodel;
    // the textures of a Quake 2 map have two frames a second
    if !(*ent).model.is_null() && (*(*ent).model).brush.isq2bsp {
        (*ent).framegroupblend[0].frame = c_int_f64((*cl).time * 2.0);
    }
}

/// CL_RelinkStaticEntities: things like torches
unsafe fn static_entities(f: &Frame) {
    let cl = f.ent.cl;
    for i in 0..(*cl).num_static_entities.max(0) as usize {
        if (*f.scene).numentities >= (*f.scene).maxentities {
            break;
        }
        let e = (*cl).static_entities.add(i);
        let ent = addr_of_mut!((*e).render);
        // (it may not have been loaded when the entity was made)
        (*ent).model = model_by_index(cl, (*e).state_baseline.modelindex as c_int);
        let effects = (*ent).effects;
        let mut flags = 0;
        if !f.ent.fullbright && effects & EF_FULLBRIGHT == 0 {
            flags |= RENDER_LIGHT;
        }
        if effects & (EF_NOSHADOW | EF_ADDITIVE | EF_NODEPTHTEST) == 0 && (*ent).alpha >= 1.0 {
            flags |= RENDER_SHADOW;
        }
        (*ent).flags = flags;
        (*ent).colormod = [1.0; 3];
        (*ent).glowmod = [1.0; 3];
        // the C blends the animation here and again in the update, with the same result; what differs is that its
        // messages about missing frames come twice
        if f.ent.blendflags & BLEND_DEVELOPER != 0 {
            xrs_frameblend((*ent).frameblend.as_mut_ptr(), (*ent).framegroupblend.as_ptr(), (*ent).model, (*cl).time, f.ent.blendflags);
        }
        (*ent).allowdecals = 1;
        xrs_ent_update_render(ent, (*cl).time, f.ent.blendflags);
        add(f.scene, ent);
    }
}

/// CL_Effect, for a model and counts that make sense: an animated sprite that ends after its last frame
///
/// # Safety
/// `cl` is the client's state.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_effect(cl: *mut client_state_t, origin: *const [f32; 3], model: *mut model_t, startframe: c_int, framecount: c_int, framerate: f32) {
    let time = (*cl).time;
    for i in 0..(*cl).max_effects.max(0) as usize {
        let e = &mut *(*cl).effects.add(i);
        if e.active != 0 {
            continue;
        }
        *e = effect_s { active: 1, origin: *origin, starttime: time, framerate, model, startframe, endframe: startframe.wrapping_add(framecount), frame: 0, frame1time: time, frame2time: time };
        (*cl).num_effects = (*cl).num_effects.max(i as c_int + 1);
        return;
    }
}

/// CL_RelinkEffects
unsafe fn effects(f: &Frame) {
    let cl = f.ent.cl;
    let time = (*cl).time;
    let mut i = 0;
    while (i as c_int) < (*cl).num_effects {
        let e = &mut *(*cl).effects.add(i);
        i += 1;
        if e.active == 0 {
            continue;
        }
        let frame = ((time - e.starttime) * e.framerate as f64 + e.startframe as f64) as f32;
        let whole = float_to_int(frame);
        if whole < 0 || whole >= e.endframe {
            core::ptr::write_bytes(e, 0, 1);
            while (*cl).num_effects > 0 && (*(*cl).effects.add((*cl).num_effects as usize - 1)).active == 0 {
                (*cl).num_effects -= 1;
            }
            continue;
        }
        if whole != e.frame {
            e.frame = whole;
            e.frame1time = e.frame2time;
            e.frame2time = time;
        }
        if !f.has(FRAME_DRAWEFFECTS) {
            continue;
        }
        let ent = xrs_cl_new_tempentity(f.scene, e.starttime);
        if ent.is_null() {
            continue;
        }
        // (1 - frame - whole is what the C has; it is below 0 from the second frame on, so only the next one shows)
        (*ent).framegroupblend[0] = framegroupblend_t { frame: whole, lerp: 1.0 - frame - whole as f32, start: e.frame1time };
        if whole.wrapping_add(1) < e.endframe {
            (*ent).framegroupblend[1] = framegroupblend_t { frame: whole.wrapping_add(1), lerp: frame - whole as f32, start: e.frame2time };
        }
        (*ent).model = e.model;
        *(addr_of_mut!((*ent).matrix) as *mut Matrix4x4) = Matrix4x4::from_quake_entity(e.origin, [0.0; 3], 1.0);
        xrs_ent_update_render(ent, time, f.ent.blendflags);
    }
}

/// CL_Beam_CalculatePositions: where a beam starts and ends now. The player's own can follow the view.
///
/// # Safety
/// `cl` is the client's state, `view` the view's matrix, `b` a beam; `start` and `end` have room for 3 floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_beam_positions(cl: *const client_state_t, view: *const Matrix4x4, positionhack: bool, aimhack: bool, b: *const beam_t, start: *mut [f32; 3], end: *mut [f32; 3]) {
    let b = &*b;
    *start = b.start;
    *end = b.end;
    if b.entity != (*cl).viewentity {
        return;
    }
    if positionhack {
        // Quake's way of covering less of the view with it: from the waist. (Quake does that for all players)
        *start = matrix(&(*(*cl).entities.offset(b.entity as isize)).render.matrix).origin();
    }
    if aimhack {
        // in the direction of the view, with the same length
        let (s, e) = (*start, *end);
        let dir = [e[0] - s[0], e[1] - s[1], e[2] - s[2]];
        let len = ((dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]) as f64).sqrt() as f32;
        *end = (*view).transform(&[len, 0.0, 0.0]);
    }
}

/// CL_RelinkBeams: lightning, as polygons or a row of models
unsafe fn beams(f: &Frame) {
    let cl = f.ent.cl;
    for i in 0..(*cl).num_beams.max(0) as usize {
        let b = (*cl).beams.add(i);
        if (*b).model.is_null() {
            continue;
        }
        if ((*b).endtime as f64) < (*cl).time {
            (*b).model = null_mut();
            continue;
        }
        let (mut start, mut end) = ([0.0; 3], [0.0; 3]);
        xrs_cl_beam_positions(cl, f.view, f.has(FRAME_BEAM_POSITIONHACK), f.has(FRAME_BEAM_AIMHACK), b, &mut start, &mut end);
        if (*b).lightning != 0 {
            if f.has(FRAME_BEAM_LIGHTATEND) && Scene::room_for_light(f.scene) {
                let m = Matrix4x4::from_quake_entity(end, [0.0; 3], 200.0);
                f.add_light(&m, &[0.3, 0.7, 1.0], -1, core::ptr::null(), true, 1.0, &[0.25, 1.0, 0.0, 0.0]);
            }
            if f.has(FRAME_BEAM_POLYGONS) {
                xrs_clmain_beampolygons(b);
                continue;
            }
        }
        if !beam_models(f, (*b).model, start, end) {
            // no room for more (the C leaves num_beams as it is, too)
            return;
        }
    }
    while (*cl).num_beams > 0 && (*(*cl).beams.add((*cl).num_beams as usize - 1)).model.is_null() {
        (*cl).num_beams -= 1;
    }
}

/// A model every 30 units, turned at random about the beam; false if the scene is full.
unsafe fn beam_models(f: &Frame, model: *mut model_t, start: [f32; 3], end: [f32; 3]) -> bool {
    let mut dir = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    // as QuakeC's vectoangles
    let (mut yaw, mut pitch);
    if dir[1] == 0.0 && dir[0] == 0.0 {
        yaw = 0.0;
        pitch = if dir[2] > 0.0 { 90.0 } else { 270.0 };
    } else {
        yaw = (dir[1] as f64).atan2(dir[0] as f64) * 180.0 / PI;
        if yaw < 0.0 {
            yaw += 360.0;
        }
        let forward = ((dir[0] * dir[0] + dir[1] * dir[1]) as f64).sqrt() as f32;
        pitch = (dir[2] as f64).atan2(forward as f64) * 180.0 / PI;
        if pitch < 0.0 {
            pitch += 360.0;
        }
    }
    // VectorNormalizeLength
    let mut left = ((dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]) as f64).sqrt() as f32;
    if left != 0.0 {
        let scale = 1.0 / left;
        dir = dir.map(|x| x * scale);
    }

    // Matrix4x4_CreateFromQuakeEntity with these angles, in double; only the roll changes along the beam
    const DEG2RAD: f64 = PI * 2.0 / 360.0;
    let (sy, cy) = sin_cos(yaw * DEG2RAD);
    let (sp, cp) = sin_cos(-pitch * DEG2RAD);
    let mut origin = start;
    while left > 0.0 {
        let ent = xrs_cl_new_tempentity(f.scene, 0.0);
        if ent.is_null() {
            return false;
        }
        (*ent).model = model;
        // lhrandom(0, 360), never exactly 0
        let roll = (rand() as f64 + 0.5) / (RAND_MAX + 1.0) * 360.0;
        let (sr, cr) = sin_cos(roll * DEG2RAD);
        *(addr_of_mut!((*ent).matrix) as *mut Matrix4x4) = Matrix4x4 {
            m: [
                [(cp * cy) as f32, (sr * sp * cy + cr * -sy) as f32, (cr * sp * cy + -sr * -sy) as f32, origin[0]],
                [(cp * sy) as f32, (sr * sp * sy + cr * cy) as f32, (cr * sp * sy + -sr * cy) as f32, origin[1]],
                [(-sp) as f32, (sr * cp) as f32, (cr * cp) as f32, origin[2]],
                [0.0, 0.0, 0.0, 1.0],
            ],
        };
        xrs_ent_update_render(ent, (*f.ent.cl).time, f.ent.blendflags);
        for (o, d) in origin.iter_mut().zip(dir) {
            *o += 30.0 * d;
        }
        left -= 30.0;
    }
    true
}

/// CL_RelinkQWNails
unsafe fn nails(f: &Frame) {
    let cl = f.ent.cl;
    for i in 0..((*cl).qw_num_nails.max(0) as usize).min((*cl).qw_nails.len()) {
        let ent = xrs_cl_new_tempentity(f.scene, 0.0);
        if ent.is_null() {
            continue;
        }
        let [x, y, z, pitch, yaw, roll] = (*cl).qw_nails[i];
        (*ent).model = model_by_index(cl, (*cl).qw_modelindex_spike);
        *(addr_of_mut!((*ent).matrix) as *mut Matrix4x4) = Matrix4x4::from_quake_entity([x, y, z], [pitch, yaw, roll], 1.0);
        xrs_ent_update_render(ent, (*cl).time, f.ent.blendflags);
    }
}
