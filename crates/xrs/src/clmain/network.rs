// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_main.c (CL_UpdateNetworkEntities and the like, CL_LinkNetworkEntity, CL_AddQWCTFFlagModel) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The passes over the server's entities: where they are now, the trails they leave, and what they add to the scene.
//!
//! Most entity numbers are not in use (in Xonotic most are CSQC's), so a pass finds the used ones eight at a time
//! and only touches those, and the settings are gathered once per pass instead of once per entity.

use super::relink::xrs_cl_new_tempentity;
use super::*;
use crate::clents::{xrs_ent_light_matrix, xrs_ent_link, xrs_ent_trail, xrs_ent_update_network, xrs_ent_update_render, EntLink, EntTrail};
use core::ptr::{addr_of, addr_of_mut, null, null_mut};

const RENDER_VIEWMODEL: c_int = 4;
const EF_BRIGHTFIELD: c_int = 1;
const EF_NODRAW: c_int = 16;
const EF_FLAME: c_int = 1024;
const EF_STARDUST: c_int = 2048;
const INTEF_FLAG1QW: c_int = 1;
const INTEF_FLAG2QW: c_int = 2;
const PFLAGS_NOSHADOW: u8 = 1;
const PFLAGS_CORONA: u8 = 2;
const PFLAGS_FULLDYNAMIC: u8 = 128;
// effectnameindex_t
const EFFECT_EF_FLAME: c_int = 16;
const EFFECT_EF_STARDUST: c_int = 24;

/// The numbers from `next` to `end` whose byte in cl.entities_active is not 0.
struct Active {
    flags: *const u8,
    next: usize,
    end: usize,
}

impl Active {
    /// # Safety
    /// `cl` is the client's state. It may clear flags of numbers it already got, and set none, while this is in use.
    unsafe fn new(cl: *const client_state_t, from: c_int) -> Self {
        Self { flags: (*cl).entities_active, next: from as usize, end: (*cl).num_entities.max(0) as usize }
    }
}

impl Iterator for Active {
    type Item = usize;

    #[inline]
    fn next(&mut self) -> Option<usize> {
        while self.next < self.end {
            let i = self.next;
            // SAFETY: there is a flag for each number below `end`, and 8 of them left in the first case
            unsafe {
                if self.end - i >= 8 {
                    let word = u64::from_le_bytes(*(self.flags.add(i) as *const [u8; 8]));
                    if word == 0 {
                        self.next += 8;
                        continue;
                    }
                    let i = i + word.trailing_zeros() as usize / 8;
                    self.next = i + 1;
                    return Some(i);
                }
                self.next += 1;
                if *self.flags.add(i) != 0 {
                    return Some(i);
                }
            }
        }
        None
    }
}

/// CL_UpdateViewEntities: moves what is attached to the view or to another entity after the view changed.
///
/// # Safety
/// `r` is filled in from the client.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_update_view_entities(r: *const RenderSetup) {
    let cl = (*r).cl;
    for i in Active::new(cl, 1) {
        let e = (*cl).entities.add(i);
        if (*e).render.flags & RENDER_VIEWMODEL != 0 || (*e).state_current.tagentity != 0 {
            xrs_ent_update_network(r, e, 32, true);
        }
    }
    xrs_ent_update_network(r, addr_of_mut!((*cl).viewent), 32, true);
}

/// CL_UpdateNetworkCollisionEntities: finds the brush models that players collide with, and puts them where the server
/// last said, for the prediction.
///
/// # Safety
/// `r` is filled in from the client.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_update_collision_entities(r: *const RenderSetup) {
    let cl = (*r).cl;
    (*cl).num_brushmodel_entities = 0;
    for i in Active::new(cl, (*cl).maxclients + 1) {
        let e = (*cl).entities.add(i);
        if (*e).state_current.active == 0 {
            continue;
        }
        let model = (*e).render.model;
        if !model.is_null() && (*model).name[0] == b'*' as c_char && (*model).TraceBox.is_some() {
            xrs_ent_update_network(r, e, 32, false);
            *(*cl).brushmodel_entities.add((*cl).num_brushmodel_entities as usize) = i as c_int;
            (*cl).num_brushmodel_entities += 1;
        }
    }
}

/// CL_UpdateNetworkEntities: all entities at the current time, with their trails
///
/// # Safety
/// `f` is filled in from the client.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_update_entities(f: *const Frame) {
    let f = &*f;
    let cl = f.ent.cl;
    for i in Active::new(cl, 1) {
        let e = (*cl).entities.add(i);
        if (*e).state_current.active == 0 {
            xrs_clmain_resetdecals(addr_of_mut!((*e).render.decalsystem));
            *(*cl).entities_active.add(i) = 0;
            continue;
        }
        xrs_ent_update_network(&f.ent, e, 32, true);
        // the view model never leaves a trail
        if (*e).render.flags & RENDER_VIEWMODEL == 0 {
            trail(f, e);
        }
    }
}

/// CL_UpdateNetworkEntityTrail: the particles an entity leaves behind (its light is up to `link`)
unsafe fn trail(f: &Frame, e: *mut entity_t) {
    let time = frametime(f.ent.cl);
    let mut t = EntTrail { origin: [0.0; 3], trailtype: 0, velocity: [0.0; 3] };
    xrs_ent_trail(e, f.has(FRAME_NEXUIZ), &mut t);
    let origin = t.origin.as_ptr();
    let effects = (*e).render.effects;
    if effects & (EF_BRIGHTFIELD | EF_FLAME | EF_STARDUST) != 0 {
        // (Nexuiz has a trail for it)
        if effects & EF_BRIGHTFIELD != 0 && !f.has(FRAME_NEXUIZ) {
            xrs_clmain_entityparticles(e);
        }
        for (bit, effect) in [(EF_FLAME, EFFECT_EF_FLAME), (EF_STARDUST, EFFECT_EF_STARDUST)] {
            if effects & bit != 0 {
                f.trail(effect, time as f32, origin, origin, [0.0; 3].as_ptr(), null_mut(), 0, false, true);
            }
        }
    }
    let flags = (*e).render.internaleffects & (INTEF_FLAG1QW | INTEF_FLAG2QW);
    if flags != 0 {
        add_flag(f, e, (flags & INTEF_FLAG2QW != 0) as c_int);
    }
    let p = addr_of_mut!((*e).persistent);
    if (*p).muzzleflash > 0.0 {
        (*p).muzzleflash = ((*p).muzzleflash as f64 - time * 20.0) as f32;
    }
    // not after a teleport, for example
    if t.trailtype != 0 && (*p).trail_allowed {
        // the time as the count, so that trails that depend on time (an emitter) work if they have no spacing
        f.trail(t.trailtype, time as f32, (*p).trail_origin.as_ptr(), origin, t.velocity.as_ptr(), e, (*e).state_current.glowcolor as c_int, false, true);
    }
    (*p).trail_allowed = true;
    (*p).trail_origin = t.origin;
}

/// CL_AddQWCTFFlagModel: the flag on the back of a QuakeWorld player, who bends in some animations
unsafe fn add_flag(f: &Frame, player: *const entity_t, skin: c_int) {
    let bend = match (*player).render.framegroupblend[0].frame {
        // pain, with an axe and without
        29 | 35 | 40 => 2,
        30 | 38 => 8,
        31 => 12,
        32 => 11,
        33 | 36 | 37 => 10,
        34 | 39 => 4,
        // attacks: nails and lightning, rockets and shots
        103..=106 => 6,
        107..=118 => 7,
        _ => 0,
    };
    let flag = xrs_cl_new_tempentity(f.scene, (*player).render.shadertime);
    if flag.is_null() {
        return;
    }
    (*flag).model = model_by_index(f.ent.cl, (*f.ent.cl).qw_modelindex_flag);
    (*flag).skinnum = skin;
    let place = Matrix4x4::from_quake_entity([-(14 + bend) as f32, -22.0, 0.0], [0.0, 0.0, -45.0], 1.0);
    *(addr_of_mut!((*flag).matrix) as *mut Matrix4x4) = matrix(&(*player).render.matrix).concat(&place);
    xrs_ent_update_render(flag, (*f.ent.cl).time, f.ent.blendflags);
}

/// CL_RelinkNetworkEntities: puts all entities into the scene
///
/// # Safety
/// `f` is filled in from the client.
pub(super) unsafe fn link_all(f: &Frame) {
    let cl = f.ent.cl;
    for i in Active::new(cl, 1) {
        let e = (*cl).entities.add(i);
        if (*e).state_current.active != 0 {
            link(f, e);
        } else {
            *(*cl).entities_active.add(i) = 0;
        }
    }
}

/// "cubemaps/`number`" for a light with one, or null
fn cubemap(number: u8, name: &mut [u8; 24]) -> *const c_char {
    if number == 0 {
        return null();
    }
    let (prefix, digits) = name.split_at_mut(9);
    prefix.copy_from_slice(b"cubemaps/");
    let places = 1 + (number > 9) as usize + (number > 99) as usize;
    let mut n = number;
    for d in digits[..places].iter_mut().rev() {
        *d = b'0' + n % 10;
        n /= 10;
    }
    name.as_ptr() as *const c_char
}

/// CL_LinkNetworkEntity: an entity's lights and model
///
/// # Safety
/// `f` is filled in from the client, `e` is one of its entities or the view model, and is up to date.
pub(super) unsafe fn link(f: &Frame, e: *mut entity_t) {
    let (cl, scene) = (f.ent.cl, f.scene);
    if (*e).state_current.active == 0 || e == (*cl).entities {
        return;
    }
    let tag = (*e).state_current.tagentity as usize;
    if tag != 0 {
        // what it is attached to has to be there, as the server's or CSQC's
        if tag as c_int >= (*cl).num_entities {
            return;
        }
        if (*(*cl).entities.add(tag)).state_current.active == 0 {
            let number = (*cl).csqc_server2csqcentitynumber[tag] as usize;
            if number == 0 || (*(*cl).csqcrenderentities.add(number)).entitynumber == 0 {
                return;
            }
        }
    }

    let mut l = EntLink { origin: [0.0; 3], trailtype: 0, dlightradius: 0.0, dlightcolor: [0.0; 3], light: [0.0; 4] };
    xrs_ent_link(e, f.palette_rgb, f.has(FRAME_NEXUIZ), &mut l);
    let (s, r) = (addr_of!((*e).state_current), addr_of!((*e).render));
    let origin = l.origin.as_ptr();
    let light_trail = |effect: c_int, color: c_int| f.trail(effect, 1.0, origin, origin, [0.0; 3].as_ptr(), null_mut(), color, true, false);
    if (*r).effects & EF_FLAME != 0 {
        light_trail(EFFECT_EF_FLAME, 0);
    }
    if (*r).effects & EF_STARDUST != 0 {
        light_trail(EFFECT_EF_STARDUST, 0);
    }
    // it fades, and is a bit in front
    let muzzleflash = (*e).persistent.muzzleflash;
    if muzzleflash > 0.0 && Scene::room_for_light(scene) {
        let entmatrix = matrix(&(*r).matrix);
        let front = entmatrix.transform(&[18.0, 0.0, 0.0]);
        let mut end = [0.0; 3];
        xrs_clmain_muzzletrace(origin, front.as_ptr(), &mut end);
        let mut m = *entmatrix;
        m.scale_rotation(1.0 / m.scale());
        for (row, x) in m.m.iter_mut().zip(end) {
            row[3] = x as f32;
        }
        m.scale_rotation(150.0);
        f.add_light(&m, &[muzzleflash * 4.0; 3], -1, null(), true, 0.0, &[0.25, 0.0, 1.0, 1.0]);
    }
    let mut m = Matrix4x4::IDENTITY;
    let light_matrix = |m: &mut Matrix4x4, radius: f32| xrs_ent_light_matrix(m as *mut Matrix4x4 as *mut matrix4x4_t, addr_of!((*r).matrix), radius);
    if (*s).lightpflags & PFLAGS_FULLDYNAMIC != 0 && Scene::room_for_light(scene) {
        // the entity is a light of its own
        light_matrix(&mut m, l.light[3]);
        let color = [l.light[0], l.light[1], l.light[2]];
        let corona = ((*s).lightpflags & PFLAGS_CORONA != 0) as c_int as f32;
        let mut name = [0; 24];
        f.add_light(&m, &color, (*s).lightstyle as c_int, cubemap((*s).skin, &mut name), (*s).lightpflags & PFLAGS_NOSHADOW == 0, corona, &[0.25, 0.0, 1.0, 1.0]);
    } else if l.dlightradius > 0.0 && l.dlightcolor.iter().any(|&c| c != 0.0) && (*r).flags & RENDER_VIEWMODEL == 0 && Scene::room_for_light(scene) {
        // it glows
        light_matrix(&mut m, l.dlightradius);
        f.add_light(&m, &l.dlightcolor, -1, null(), true, 1.0, &[0.25, 0.0, 1.0, 1.0]);
    }
    if l.trailtype != 0 {
        light_trail(l.trailtype, (*s).glowcolor as c_int);
    }

    // (a model that is missing isn't shown; the light is)
    if !(*r).model.is_null() && (*r).effects & EF_NODRAW == 0 && (*scene).numentities < (*scene).maxentities {
        *(*scene).entities.add((*scene).numentities as usize) = r as *mut entity_render_t;
        (*scene).numentities += 1;
    }
}
