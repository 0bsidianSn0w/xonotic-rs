// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_main.c (CL_Update*Entity*, CL_LinkNetworkEntity) and prvm_cmds.c (VM_FrameBlendFromFrameGroupBlend) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! From the state of an entity to what the renderer takes: where it is at this time and what it is attached to, its
//! animation, box and flags, and the light and trail that come from its effects.

use super::angles::{forward_up, from_vectors};
use super::*;
use crate::matrix::Matrix4x4;
use crate::msg::write::c_int_f64;
use core::ptr::{addr_of, addr_of_mut, null, null_mut};

/// `xrs_entrender_t`: what CL_UpdateNetworkEntity reads
#[repr(C)]
pub struct RenderSetup {
    pub cl: *mut client_state_t,
    pub viewmodel_nobob: *const matrix4x4_t,
    pub viewmodel_withbob: *const matrix4x4_t,
    pub pantscolormap: *const [[u8; 3]; 16],
    pub shirtcolormap: *const [[u8; 3]; 16],
    pub lerpexcess: f32,
    pub itembobheight: f32,
    pub itembobspeed: f32,
    pub maxdelta_server: f32,
    pub maxdelta_framegroups: f32,
    pub blendflags: c_int,
    pub nolerp: bool,
    pub fullbright: bool,
    pub noplayershadow: bool,
    pub nehahramovie: bool,
    pub tenebrae: bool,
}
const _: () = assert!(core::mem::size_of::<RenderSetup>() == 72);

/// `xrs_entlink_t`
#[repr(C)]
pub struct EntLink {
    pub origin: [f32; 3],
    pub trailtype: c_int,
    pub dlightradius: f32,
    pub dlightcolor: [f32; 3],
    pub light: [f32; 4],
}

/// `xrs_enttrail_t`
#[repr(C)]
pub struct EntTrail {
    pub origin: [f32; 3],
    pub trailtype: c_int,
    pub velocity: [f32; 3],
}

const BLEND_LERPSPRITES: c_int = 1;
const BLEND_LERPMODELS: c_int = 2;
const BLEND_DEVELOPER: c_int = 4;

const MOD_SPRITE: modtype_e = modtype_e::mod_sprite;
const MOD_ALIAS: modtype_e = modtype_e::mod_alias;

const RENDER_SHADOW: c_int = 65536;
const RENDER_LIGHT: c_int = 131072;
const RENDER_NOSELFSHADOW: c_int = 262144;
const RENDER_NODEPTHTEST: c_int = 1048576;
const RENDER_ADDITIVE: c_int = 2097152;
const RENDER_DOUBLESIDED: c_int = 4194304;
const RENDER_DYNAMICMODELLIGHT: c_int = 8388608;

const EF_SELECTABLE: c_int = 16384;
const EF_DOUBLESIDED: c_int = 32768;
const EF_NOSELFSHADOW: c_int = 65536;
const EF_DYNAMICMODELLIGHT: c_int = 131072;
const EF_ROCKET: c_int = 1 << 24;
const EF_GRENADE: c_int = 1 << 25;
const EF_GIB: c_int = 1 << 26;
const EF_ROTATE: c_int = 1 << 27;
const EF_TRACER: c_int = 1 << 28;
const EF_ZOMGIB: c_int = 1 << 29;
const EF_TRACER2: c_int = 1 << 30;
const EF_TRACER3: c_int = 1 << 31;
/// EF_NOMODELFLAGS (1 << 23) and all above: these override the flags of the model
const EF_MODELFLAGS: c_int = -1 << 23;

const PFLAGS_FULLDYNAMIC: u8 = 128;
const IT_INVISIBILITY: c_int = 524288;
const STAT_HEALTH: usize = 0;
const STAT_WEAPON: usize = 2;
const STAT_WEAPONFRAME: usize = 5;
const STAT_ITEMS: usize = 15;

// effectnameindex_t
const TR_ROCKET: c_int = 25;
const TR_GRENADE: c_int = 26;
const TR_BLOOD: c_int = 27;
const TR_WIZSPIKE: c_int = 28;
const TR_SLIGHTBLOOD: c_int = 29;
const TR_KNIGHTSPIKE: c_int = 30;
const TR_VORESPIKE: c_int = 31;
const TR_NEHAHRASMOKE: c_int = 32;
const TR_NEXUIZPLASMA: c_int = 33;
const TR_GLOWTRAIL: c_int = 34;

/// VM_FrameBlendFromFrameGroupBlend: up to four animations, each with a weight and a start time, to the two poses
/// each is between, with weights.
///
/// # Safety
/// `frameblend` has room for 8, `framegroupblend` has 4; `model` is null or a model.
#[no_mangle]
pub unsafe extern "C" fn xrs_frameblend(frameblend: *mut frameblend_t, framegroupblend: *const framegroupblend_t, model: *const model_t, curtime: f64, flags: c_int) {
    let blend = &mut *(frameblend as *mut [frameblend_t; 8]);
    *blend = [frameblend_t { subframe: 0, lerp: 0.0 }; 8];
    let Some(model) = model.as_ref() else {
        blend[0].lerp = 1.0;
        return;
    };
    let interpolate = flags & if model.type_ == MOD_SPRITE { BLEND_LERPSPRITES } else { BLEND_LERPMODELS } != 0;
    let nolerp = !interpolate || model.nolerp;
    // adds to the slot of the frame, or a free one
    let mut add = |frame: c_int, d: f64| {
        if d > 0.0 {
            if let Some(b) = blend.iter_mut().find(|b| b.lerp <= 0.0 || b.subframe == frame) {
                b.subframe = frame;
                b.lerp = (b.lerp as f64 + d) as f32;
            }
        }
    };
    let mut first = true;
    for g in &*(framegroupblend as *const [framegroupblend_t; 4]) {
        let mut frame = g.frame;
        if frame as c_uint >= model.numframes as c_uint {
            if flags & BLEND_DEVELOPER != 0 {
                xrs_ents_dprintf(c"VM_FrameBlendFromFrameGroupBlend: no such frame %d in model %s\n".as_ptr(), frame, model.name.as_ptr());
            }
            frame = 0;
        }
        let mut lerp = g.lerp as f64;
        if lerp <= 0.0 {
            continue;
        }
        if nolerp {
            if !first {
                continue;
            }
            lerp = 1.0;
            first = false;
        }
        if model.animscenes.is_null() {
            add(frame, lerp);
            continue;
        }
        let scene = &*model.animscenes.offset(frame as isize);
        if scene.framecount <= 1 {
            add(scene.firstframe, lerp);
            continue;
        }
        // an animation of its own: .zym models and torches
        let position = scene.framerate as f64 * (curtime - g.start);
        let mut frame = c_int_f64(position.floor());
        let mut sublerp = position - frame as f64;
        let mut next = frame.wrapping_add(1);
        if sublerp < 1.0 / 65536.0 {
            sublerp = 0.0;
        }
        if sublerp > 65535.0 / 65536.0 {
            sublerp = 1.0;
        }
        if nolerp {
            sublerp = 0.0;
        }
        if scene.loop_ != 0 {
            frame %= scene.framecount;
            next %= scene.framecount;
        }
        let pose = |f: c_int| f.clamp(0, scene.framecount - 1).wrapping_add(scene.firstframe);
        add(pose(next), sublerp * lerp);
        add(pose(frame), (1.0 - sublerp) * lerp);
    }
}

#[inline(always)]
fn ma(a: &[f32; 3], scale: f32, b: &[f32; 3]) -> [f32; 3] {
    [a[0] + scale * b[0], a[1] + scale * b[1], a[2] + scale * b[2]]
}

/// CL_UpdateRenderEntity: the inverse matrix, animation blend, scale and box of an entity whose matrix changed
///
/// # Safety
/// `ent` is an entity whose model is null or valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_ent_update_render(ent: *mut entity_render_t, curtime: f64, blendflags: c_int) {
    let ent = &mut *ent;
    let matrix = *(addr_of!(ent.matrix) as *const Matrix4x4);
    *(addr_of_mut!(ent.inversematrix) as *mut Matrix4x4) = matrix.invert_simple();
    xrs_frameblend(ent.frameblend.as_mut_ptr(), ent.framegroupblend.as_ptr(), ent.model, curtime, blendflags);
    let origin = matrix.origin();
    let scale = matrix.scale() as f32;
    ent.scale = scale;
    let m = &matrix.m;
    let (mins, maxs) = match ent.model.as_ref() {
        // the box for any rotation, for one about z, or for none
        Some(model) if m[2][0] != 0.0 || m[2][1] != 0.0 => (&model.rotatedmins, &model.rotatedmaxs),
        Some(model) if m[0][1] != 0.0 || m[1][0] != 0.0 => (&model.yawmins, &model.yawmaxs),
        Some(model) => (&model.normalmins, &model.normalmaxs),
        None => {
            ent.mins = origin.map(|x| x - 16.0);
            ent.maxs = origin.map(|x| x + 16.0);
            return;
        }
    };
    ent.mins = ma(&origin, scale, mins);
    ent.maxs = ma(&origin, scale, maxs);
}

/// CL_SetEntityColormapColors; the engine has it as well, for CSQC
#[inline]
unsafe fn set_colormap(r: &RenderSetup, ent: &mut entity_render_t, colormap: Option<c_int>) {
    let color = |c: [u8; 3]| c.map(|c| c as f32 * (1.0 / 255.0));
    (ent.colormap_pantscolor, ent.colormap_shirtcolor) = match colormap {
        Some(c) if c >= 0 => (color((*r.pantscolormap)[(c & 15) as usize]), color((*r.shirtcolormap)[(c >> 4 & 15) as usize])),
        _ => ([0.0; 3], [0.0; 3]),
    };
}

/// The matrix `e` is relative to, None if what it is attached to isn't there.
///
/// # Safety
/// As `xrs_ent_update_network`.
unsafe fn parent(r: &RenderSetup, e: *mut entity_t, recursionlimit: c_int, interpolate: bool) -> Option<Matrix4x4> {
    let cl = r.cl;
    let tag = (*e).state_current.tagentity as usize;
    if tag == 0 {
        // the view, with or without the bobbing of the gun, or the world
        return Some(if (*e).render.flags & RENDER_VIEWMODEL != 0 {
            *(if (*e).render.effects & EF_NOGUNBOB != 0 { r.viewmodel_nobob } else { r.viewmodel_withbob } as *const Matrix4x4)
        } else {
            Matrix4x4::IDENTITY
        });
    }
    if tag as c_int >= (*cl).num_entities {
        return None;
    }
    let t = (*cl).entities.add(tag);
    let p: *const entity_render_t = if (*t).state_current.active != ACTIVE_NOT {
        // the parent goes first
        xrs_ent_update_network(r, t, recursionlimit - 1, interpolate);
        addr_of!((*t).render)
    } else {
        // it can be a CSQC entity: as it was in the last frame
        let number = (*cl).csqc_server2csqcentitynumber[tag];
        if number == 0 {
            return None;
        }
        let p = (*cl).csqcrenderentities.add(number as usize);
        if (*p).entitynumber == 0 {
            return None;
        }
        p
    };
    (*e).render.flags |= (*p).flags & (RENDER_EXTERIORMODEL | RENDER_VIEWMODEL);
    let matrix = *(addr_of!((*p).matrix) as *const Matrix4x4);
    let tagindex = (*e).state_current.tagindex as c_int;
    if tagindex >= 1 && !(*p).model.is_null() {
        let mut m = Matrix4x4::IDENTITY;
        if xrs_ents_tagmatrix((*p).model, (*p).frameblend.as_ptr(), (*p).skeleton, tagindex - 1, addr_of_mut!(m) as *mut matrix4x4_t) {
            return Some(matrix.concat(&m));
        }
    }
    Some(matrix)
}

/// CL_UpdateNetworkEntity: an entity's `render` for the current time, after that of the one it is attached to
///
/// # Safety
/// `r` is filled in from the client; `e` is one of its entities or the view model.
#[no_mangle]
pub unsafe extern "C" fn xrs_ent_update_network(r: *const RenderSetup, e: *mut entity_t, recursionlimit: c_int, interpolate: bool) {
    let r = &*r;
    let cl = &*r.cl;
    if (*e).state_current.active == ACTIVE_NOT || e == cl.entities || recursionlimit < 1 {
        return;
    }
    {
        let (s, ent) = (&(*e).state_current, &mut (*e).render);
        ent.alpha = s.alpha as f32 * (1.0 / 255.0);
        ent.scale = s.scale as f32 * (1.0 / 16.0);
        ent.flags = s.flags as c_int;
        ent.effects = s.effects;
        ent.colormod = s.colormod.map(|c| c as f32 * (1.0 / 32.0));
        ent.glowmod = s.glowmod.map(|c| c as f32 * (1.0 / 32.0));
        let entities = cl.entities as usize..cl.entities.offset(cl.num_entities as isize) as usize;
        ent.entitynumber = if entities.contains(&(e as usize)) { e.offset_from(cl.entities) as c_int } else { 0 };
        let colormap = s.colormap as c_int;
        let colormap = if s.flags as c_int & RENDER_COLORMAPPED != 0 {
            Some(colormap)
        } else if colormap > 0 && colormap <= cl.maxclients && !cl.scores.is_null() {
            Some((*cl.scores.offset(colormap as isize - 1)).colors as c_int)
        } else {
            None
        };
        set_colormap(r, ent, colormap);
        ent.skinnum = s.skin as c_int;
    }
    let Some(matrix) = parent(r, e, recursionlimit, interpolate) else { return };

    // (the parents are done, so nothing else has these now)
    let (s, p, ent) = (&(*e).state_current, &(*e).persistent, &mut (*e).render);
    let (mut origin, mut angles) = place(r, cl, p, e == cl.entities.offset(cl.playerentity as isize), interpolate && !r.nolerp);

    let mut frame = s.frame as c_int;
    ent.model = if s.modelindex > 0 && (s.modelindex as usize) < MAX_MODELS { cl.model_precache[s.modelindex as usize] } else { null_mut() };
    // alias models and lights in Tenebrae's way have the pitch the other way round (SV_GetPitchSign has to agree)
    if let Some(model) = ent.model.as_ref() {
        if ent.skinnum >= model.numskins {
            ent.skinnum = 0;
        }
        if frame >= model.numframes {
            frame = 0;
        }
        if ent.effects & EF_MODELFLAGS == 0 {
            ent.effects |= model.effects as c_int;
        }
        if model.type_ == MOD_ALIAS {
            angles[0] = -angles[0];
        }
        if ent.effects & EF_SELECTABLE != 0 && cl.cmd.cursor_entitynumber == s.number as c_int {
            ent.colormod = ent.colormod.map(|c| c * 2.0);
            ent.glowmod = ent.glowmod.map(|c| c * 2.0);
        }
    } else if s.lightpflags & PFLAGS_FULLDYNAMIC != 0 {
        angles[0] = -angles[0];
    }
    if ent.effects & EF_ROTATE != 0 && ent.flags & RENDER_VIEWMODEL == 0 {
        let a = 100.0 * cl.time;
        angles[1] = (a - 360.0 * (a / 360.0).floor()) as f32;
        if r.itembobheight != 0.0 {
            let bob = ((cl.time * r.itembobspeed as f64 * (2.0 * core::f64::consts::PI)).cos() + 1.0) * 0.5 * r.itembobheight as f64;
            origin[2] = (origin[2] as f64 + bob) as f32;
        }
    }

    ent.skeleton = null_mut();
    if ent.flags & RENDER_COMPLEXANIMATION != 0 {
        ent.framegroupblend = s.framegroupblend;
        if !s.skeletonobject.model.is_null() && !s.skeletonobject.relativetransforms.is_null() {
            ent.skeleton = addr_of!(s.skeletonobject) as *mut skeleton_t;
        }
    } else {
        animate(r, cl, ent, frame);
    }

    // (that the entity's own matrix is always combined with another one is what the C does: it is only a pointer to
    // the identity for those in the world)
    let own = Matrix4x4::from_quake_entity(origin, angles, ent.scale);
    *(addr_of_mut!(ent.matrix) as *mut Matrix4x4) = matrix.concat(&own);

    ent.flags |= render_flags(r, cl, ent, s.number as c_int == cl.viewentity);
    ent.allowdecals = 1;
    xrs_ent_update_render(ent, cl.time, r.blendflags);
}

/// where an entity is at this time
#[inline]
unsafe fn place(r: &RenderSetup, cl: &client_state_t, p: &entity_persistent_t, own: bool, interpolate: bool) -> ([f32; 3], [f32; 3]) {
    // the player's own is where the prediction says, but not when the server controls the view (spectating, cutscenes)
    if own && cl.movement_predicted && !(cl.fixangle[0] && cl.fixangle[1]) {
        return (cl.movement_origin, [0.0, cl.viewangles[1], 0.0]);
    }
    if interpolate && p.lerpdeltatime > 0.0 {
        let lerp = ((cl.time - p.lerpstarttime as f64) / p.lerpdeltatime as f64) as f32;
        if lerp < 1.0 + r.lerpexcess {
            let lerp = if 0.0 > lerp { 0.0 } else { lerp };
            let origin = core::array::from_fn(|i| p.oldorigin[i] + lerp * (p.neworigin[i] - p.oldorigin[i]));
            // angles by way of the directions they stand for, as there is no good way between two sets of angles
            let (f0, u0) = forward_up(&p.oldangles);
            let (f1, u1) = forward_up(&p.newangles);
            let mix = |a: [f32; 3], b: [f32; 3]| core::array::from_fn(|i| (1.0 - lerp) * a[i] + lerp * b[i]);
            return (origin, from_vectors(&mix(f0, f1), &mix(u0, u1)));
        }
    }
    (p.neworigin, p.newangles)
}

/// the blend between the animation `frame` and the one before
#[inline]
unsafe fn animate(r: &RenderSetup, cl: &client_state_t, ent: &mut entity_render_t, frame: c_int) {
    let blend = &mut ent.framegroupblend;
    if blend[0].frame != frame {
        blend[1] = blend[0];
        blend[1].lerp = 1.0;
        blend[0] = framegroupblend_t { frame, lerp: 0.0, start: cl.time };
        return;
    }
    blend[0].lerp = 1.0;
    blend[1].lerp = 0.0;
    if blend[0].start > blend[1].start {
        // not longer than about 100 ms, which matters for framegroups that rarely change
        let mut maxdelta = r.maxdelta_server;
        if let Some(model) = ent.model.as_ref() {
            // (frames can come from the server without being in the model: the C doesn't check)
            let scene = |f: c_int| if !model.animscenes.is_null() && f >= 0 && f < model.numframes { model.animscenes.offset(f as isize) } else { null() };
            if [blend[0].frame, blend[1].frame].into_iter().any(|f| scene(f).as_ref().is_some_and(|s| s.framecount > 1)) {
                maxdelta = r.maxdelta_framegroups;
            }
        }
        let interval = cl.mtime[0] - cl.mtime[1];
        let maxdelta = if maxdelta as f64 > interval { maxdelta } else { interval as f32 } as f64;
        let delta = blend[0].start - blend[1].start;
        let lerp = ((cl.time - blend[0].start) / if delta < maxdelta { delta } else { maxdelta }) as f32;
        blend[0].lerp = boundf(0.0, lerp, 1.0);
        blend[1].lerp = 1.0 - blend[0].lerp;
    }
}

/// the RENDER_ flags that come from effects and settings
#[inline]
fn render_flags(r: &RenderSetup, cl: &client_state_t, ent: &entity_render_t, own: bool) -> c_int {
    let effect = |e: c_int| ent.effects & e != 0;
    let mut flags = 0;
    // SAFETY: the model is null or valid
    if r.tenebrae && unsafe { ent.model.as_ref() }.is_some_and(|m| m.type_ == MOD_SPRITE) {
        flags |= RENDER_ADDITIVE;
    }
    // the player's own model is only seen from outside
    if own {
        flags |= RENDER_EXTERIORMODEL;
    }
    if !r.fullbright && !effect(EF_FULLBRIGHT) {
        flags |= RENDER_LIGHT;
    }
    let viewmodel = ent.flags & RENDER_VIEWMODEL != 0;
    let exterior = (ent.flags | flags) & RENDER_EXTERIORMODEL != 0;
    if !effect(EF_NOSHADOW | EF_ADDITIVE | EF_NODEPTHTEST) && ent.alpha >= 1.0 && !viewmodel && (!exterior || (cl.intermission == 0 && !r.nehahramovie && !r.noplayershadow)) {
        flags |= RENDER_SHADOW;
    }
    if viewmodel || effect(EF_NOSELFSHADOW) {
        flags |= RENDER_NOSELFSHADOW;
    }
    for (e, f) in [(EF_NODEPTHTEST, RENDER_NODEPTHTEST), (EF_ADDITIVE, RENDER_ADDITIVE), (EF_DOUBLESIDED, RENDER_DOUBLESIDED), (EF_DYNAMICMODELLIGHT, RENDER_DYNAMICMODELLIGHT)] {
        if effect(e) {
            flags |= f;
        }
    }
    flags
}

/// The state of the player's own gun (CL_UpdateViewModel up to the update).
///
/// # Safety
/// `cl` is the client's state.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_viewmodel_state(cl: *mut client_state_t, deathnoviewmodel: bool, transfusion: bool) {
    let stats = &(*cl).stats;
    let time = (*cl).time;
    let view = &(*(*cl).entities.offset((*cl).viewentity as isize)).state_current;
    let ent = &mut (*cl).viewent;
    ent.state_previous = ent.state_current;
    let s = &mut ent.state_current;
    *s = DEFAULT;
    s.time = time;
    s.number = u16::MAX;
    s.active = ACTIVE_NETWORK;
    s.modelindex = stats[STAT_WEAPON] as u16;
    s.frame = stats[STAT_WEAPONFRAME] as u16;
    s.flags = RENDER_VIEWMODEL as u8;
    let dead = stats[STAT_HEALTH] <= 0 && deathnoviewmodel;
    if dead || (*cl).intermission != 0 || (stats[STAT_ITEMS] & IT_INVISIBILITY != 0 && !transfusion) {
        s.modelindex = 0;
    }
    // (Transfusion's alpha for the invisible is lost here in the C, too)
    s.alpha = view.alpha;
    s.effects = EF_NOSHADOW | view.effects & (EF_ADDITIVE | EF_FULLBRIGHT | EF_NODEPTHTEST | EF_NOGUNBOB);
    if ent.state_previous.modelindex != s.modelindex {
        // another gun: no blend with the last one's animation
        let frame = s.frame as c_int;
        ent.render.framegroupblend[0] = framegroupblend_t { frame, lerp: 1.0, start: time };
        ent.render.framegroupblend[1] = framegroupblend_t { frame, lerp: 0.0, start: time };
    }
}

/// where the light and trail of an entity come from: the middle of brush models, whose origin is usually 0
#[inline(always)]
unsafe fn center(e: &entity_t) -> [f32; 3] {
    let matrix = &*(addr_of!(e.render.matrix) as *const Matrix4x4);
    match e.render.model.as_ref() {
        Some(m) if m.soundfromcenter != 0 => matrix.transform(&core::array::from_fn(|i| 0.5 * m.normalmins[i] + 0.5 * m.normalmaxs[i])),
        _ => matrix.origin(),
    }
}

/// effects that leave a trail, and those that give light: most entities have none
const TRAILS: c_int = EF_GIB | EF_ZOMGIB | EF_TRACER | EF_TRACER2 | EF_ROCKET | EF_GRENADE | EF_TRACER3;
const LIGHTS: c_int = EF_DIMLIGHT | EF_BRIGHTLIGHT | EF_RED | EF_BLUE;

/// the trail of an entity, 0 for none; `flags`: whether those of the model count
#[inline(always)]
fn trailtype(e: &entity_t, nexuiz: bool, flags: bool) -> c_int {
    let effects = e.render.effects;
    if e.state_current.traileffectnum != 0 {
        return e.state_current.traileffectnum as c_int;
    }
    if e.render.flags & RENDER_GLOWTRAIL != 0 {
        return TR_GLOWTRAIL;
    }
    if flags && effects & TRAILS != 0 && e.render.flags & RENDER_VIEWMODEL == 0 {
        for (bit, trail) in [
            (EF_GIB, TR_BLOOD),
            (EF_ZOMGIB, TR_SLIGHTBLOOD),
            (EF_TRACER, TR_WIZSPIKE),
            (EF_TRACER2, TR_KNIGHTSPIKE),
            (EF_ROCKET, TR_ROCKET),
            // (an alpha of -1 is for Nehahra's demos: the smoke of a cigar)
            (EF_GRENADE, if e.render.alpha == -1.0 { TR_NEHAHRASMOKE } else { TR_GRENADE }),
            (EF_TRACER3, TR_VORESPIKE),
        ] {
            if effects & bit != 0 {
                return trail;
            }
        }
    }
    if effects & EF_BRIGHTFIELD != 0 && nexuiz {
        TR_NEXUIZPLASMA
    } else {
        0
    }
}

/// The light and trail of an entity (the maths of CL_LinkNetworkEntity).
///
/// # Safety
/// `e` is an entity whose model is null or valid; `palette_rgb` has 256 colors.
#[no_mangle]
pub unsafe extern "C" fn xrs_ent_link(e: *const entity_t, palette_rgb: *const [u8; 3], nexuiz: bool, l: *mut EntLink) {
    let e = &*e;
    let s = &e.state_current;
    let mut radius: f32 = 0.0;
    let mut color = [0.0f32; 3];
    if e.render.effects & LIGHTS != 0 {
        for (bit, r, c) in [
            (EF_DIMLIGHT, 200.0, [1.5, 1.5, 1.5]),
            (EF_BRIGHTLIGHT, 400.0, [3.0, 3.0, 3.0]),
            (EF_RED, 200.0, [1.5, 0.15, 0.15]),
            (EF_BLUE, 200.0, [0.15, 0.15, 1.5]),
        ] {
            if e.render.effects & bit != 0 {
                radius = radius.max(r);
                color = ma(&color, 1.0, &c);
            }
        }
    }
    if s.glowsize != 0 {
        // the size is in units of 4
        radius = radius.max(s.glowsize as f32 * 4.0);
        color = ma(&color, 1.0 / 255.0, &(*palette_rgb.add(s.glowcolor as usize)).map(|c| c as f32));
    }
    let mut light = [0.0; 4];
    if s.lightpflags & PFLAGS_FULLDYNAMIC != 0 {
        // white and 350 by default
        light = [s.light[0] as f32 * (1.0 / 256.0), s.light[1] as f32 * (1.0 / 256.0), s.light[2] as f32 * (1.0 / 256.0), s.light[3] as f32];
        if light[..3] == [0.0; 3] {
            light[..3].fill(1.0);
        }
        if light[3] == 0.0 {
            light[3] = 350.0;
        }
    }
    *l = EntLink { origin: center(e), trailtype: trailtype(e, nexuiz, !e.render.model.is_null()), dlightradius: radius, dlightcolor: color, light };
}

/// The trail of an entity (the maths of CL_UpdateNetworkEntityTrail).
///
/// # Safety
/// `e` is an entity whose model is null or valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_ent_trail(e: *const entity_t, nexuiz: bool, t: *mut EntTrail) {
    let e = &*e;
    let trailtype = trailtype(e, nexuiz, true);
    let mut velocity = [0.0; 3];
    if trailtype != 0 && e.persistent.trail_allowed {
        let (new, old) = (&e.state_current, &e.state_previous);
        let mut scale = (new.time - old.time) as f32;
        if scale > 0.0 {
            scale = 1.0 / scale;
        }
        velocity = core::array::from_fn(|i| (new.origin[i] - old.origin[i]) * scale);
    }
    *t = EntTrail { origin: center(e), trailtype, velocity };
}

/// The matrix of a light of `radius` at an entity (Matrix4x4_Normalize, Matrix4x4_Scale).
///
/// # Safety
/// `out` and `m` are matrices, and may be the same.
#[no_mangle]
pub unsafe extern "C" fn xrs_ent_light_matrix(out: *mut matrix4x4_t, m: *const matrix4x4_t, radius: f32) {
    let mut m = *(m as *const Matrix4x4);
    m.scale_rotation(1.0 / m.scale());
    m.scale_rotation(radius as f64);
    *(out as *mut Matrix4x4) = m;
}
