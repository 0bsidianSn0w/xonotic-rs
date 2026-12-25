// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), bones_was_here, David Knapp (Cloudwalk) and dresk
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_phys.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Traces through the world and the entities near the move.
//!
//! The C has the same function three times, for a point, a line and a box. They differ in how they clip and in one
//! test, so here it is one, compiled three times.

use super::edict::{prog, Ed};
use super::engine::*;
use super::link::entities_in_box;
use super::math::{int, max, min, same, V3};
use super::*;
use crate::clip::*;
use crate::matrix::Matrix4x4;
use crate::sys::{model_t, trace_t};
use core::mem::MaybeUninit;

/// what a move collides with
#[derive(Clone, Copy)]
pub struct Masks {
    pub hit: i32,
    pub skip: i32,
    pub skipmaterial: i32,
}

/// the masks of an entity that moves
#[inline(always)]
pub unsafe fn masks_of(ent: Ed) -> Masks {
    Masks { hit: hit_mask(ent), skip: 0, skipmaterial: 0 }
}

/// SV_GenericHitSuperContentsMask
#[inline]
pub unsafe fn hit_mask(ent: Ed) -> i32 {
    const SOLID_BODY: i32 = SUPERCONTENTS_SOLID | SUPERCONTENTS_BODY;
    if ent.0.is_null() {
        return SOLID_BODY | SUPERCONTENTS_CORPSE;
    }
    let mask = int(*ent.dphitcontentsmask());
    if mask != 0 {
        return mask;
    }
    let solid = *ent.solid();
    if solid == SOLID_SLIDEBOX as f32 {
        SOLID_BODY | if ent.int_flags() & FL_MONSTER != 0 { SUPERCONTENTS_MONSTERCLIP } else { SUPERCONTENTS_PLAYERCLIP }
    } else if solid == SOLID_CORPSE as f32 || solid == SOLID_TRIGGER as f32 {
        SOLID_BODY
    } else {
        SOLID_BODY | SUPERCONTENTS_CORPSE
    }
}

const POINT: u8 = 0;
const LINE: u8 = 1;
const BOX: u8 = 2;

struct Move {
    start: V3,
    mins: V3,
    maxs: V3,
    end: V3,
    kind: i32,
    masks: Masks,
    extend: f32,
}

/// SV_TraceBox
#[allow(clippy::too_many_arguments)]
pub unsafe fn trace_box(start: V3, mins: V3, maxs: V3, end: V3, kind: i32, passedict: Ed, masks: Masks, extend: f32) -> trace_t {
    if !same(mins, maxs) {
        return trace::<BOX>(&Move { start, mins, maxs, end, kind, masks, extend }, passedict);
    }
    // a point somewhere in or outside the entity
    let shift = |v: V3| super::math::add(v, mins);
    let mut t = if same(start, end) { trace_point(shift(start), kind, passedict, masks) } else { trace_line(shift(start), shift(end), kind, passedict, masks, extend) };
    for (e, m) in t.endpos.iter_mut().zip(mins) {
        *e -= m as f64;
    }
    t
}

/// SV_TraceLine
pub unsafe fn trace_line(start: V3, end: V3, kind: i32, passedict: Ed, masks: Masks, extend: f32) -> trace_t {
    if same(start, end) {
        return trace_point(start, kind, passedict, masks);
    }
    trace::<LINE>(&Move { start, mins: [0.0; 3], maxs: [0.0; 3], end, kind, masks, extend }, passedict)
}

/// SV_TracePoint
pub unsafe fn trace_point(start: V3, kind: i32, passedict: Ed, masks: Masks) -> trace_t {
    trace::<POINT>(&Move { start, mins: [0.0; 3], maxs: [0.0; 3], end: start, kind, masks, extend: 0.0 }, passedict)
}

static mut TOUCHED: EdictList = NO_EDICTS;

unsafe fn trace<const MODE: u8>(m: &Move, passedict: Ed) -> trace_t {
    let mut best = MaybeUninit::uninit();
    clip_to_world::<MODE>(m, best.as_mut_ptr());
    let mut best: trace_t = best.assume_init();
    best.worldstartsolid = best.startsolid;
    best.bmodelstartsolid = best.startsolid;
    if best.startsolid || best.fraction < 1.0 {
        best.ent = Ed::world().0.cast();
    }
    if m.kind == MOVE_WORLDONLY {
        return best;
    }

    // monsters are bigger for missiles
    let (mut monstermins, mut monstermaxs) = (m.mins, m.maxs);
    if m.kind == MOVE_MISSILE {
        monstermins = monstermins.map(|v| v - 15.0);
        monstermaxs = monstermaxs.map(|v| v + 15.0);
    }
    let (boxmins, boxmaxs) = move_box::<MODE>(m, &best, monstermins, monstermaxs);

    let filter = Filter::new::<MODE>(m, passedict);
    let list = &raw mut TOUCHED;
    for i in 0..entities_in_box(boxmins, boxmaxs, list) {
        let touch = (*list)[i];
        if filter.skips(touch) {
            continue;
        }
        let mut t = MaybeUninit::uninit();
        clip_to_entity::<MODE>(m, touch, monstermins, monstermaxs, t.as_mut_ptr());
        xrs_combine_traces(&mut best, t.as_ptr(), touch.0.cast(), *touch.solid() == SOLID_BSP as f32);
    }
    best
}

#[inline(always)]
unsafe fn clip_to_world<const MODE: u8>(m: &Move, out: *mut trace_t) {
    let world = *xrs_svphys_env.worldmodel;
    let Masks { hit, skip, skipmaterial } = m.masks;
    match MODE {
        POINT => xrs_clip_point_to_world(out, world, m.start.as_ptr(), hit, skip, skipmaterial),
        LINE => xrs_clip_line_to_world(out, world, m.start.as_ptr(), m.end.as_ptr(), hit, skip, skipmaterial, m.extend, false),
        _ => xrs_clip_to_world(out, world, m.start.as_ptr(), m.mins.as_ptr(), m.maxs.as_ptr(), m.end.as_ptr(), hit, skip, skipmaterial, m.extend),
    }
}

/// the box around the move as far as the world allows it
#[inline(always)]
unsafe fn move_box<const MODE: u8>(m: &Move, best: &trace_t, monstermins: V3, monstermaxs: V3) -> (V3, V3) {
    // bmodels are clipped with the size of a hull if the world is q1bsp or hlbsp
    let (mut hullmins, mut hullmaxs) = (m.mins, m.maxs);
    if MODE == BOX {
        if let Some(world) = (*xrs_svphys_env.worldmodel).as_mut() {
            if let Some(round) = world.brush.RoundUpToHullSize {
                round(world, m.mins.as_ptr(), m.maxs.as_ptr(), hullmins.as_mut_ptr(), hullmaxs.as_mut_ptr());
            }
        }
    }
    if sv_debugmove.integer != 0 {
        return ([-999999999.0; 3], [999999999.0; 3]);
    }
    let (mut mins, mut maxs) = ([0.0; 3], [0.0; 3]);
    for i in 0..3 {
        // the points and lines of the C have no hull size
        let (low, high) = if MODE == BOX { (min(hullmins[i], monstermins[i]), max(hullmaxs[i], monstermaxs[i])) } else { (monstermins[i], monstermaxs[i]) };
        let start = m.start[i] as f64;
        mins[i] = (min(start, best.endpos[i]) + low as f64 - 1.0) as f32;
        maxs[i] = (max(start, best.endpos[i]) + high as f64 + 1.0) as f32;
    }
    (mins, maxs)
}

/// which entities a move passes through
struct Filter {
    kind: i32,
    /// null for none and for the world
    passedict: Ed,
    passnum: i32,
    owner: Ed,
    clipgroup: i32,
    /// points can't collide with points. (Never for a box: moves of points become the other two.)
    point: bool,
}

impl Filter {
    #[inline(always)]
    unsafe fn new<const MODE: u8>(m: &Move, passedict: Ed) -> Filter {
        let mut f = Filter { kind: m.kind, passedict: Ed(core::ptr::null_mut()), passnum: 0, owner: Ed(core::ptr::null_mut()), clipgroup: 0, point: MODE != BOX };
        if !passedict.0.is_null() && !passedict.is_world() {
            f.passedict = passedict;
            f.passnum = passedict.num();
            f.owner = Ed::of(*passedict.owner(), [178, 333, 517][MODE as usize]);
            f.clipgroup = int(*passedict.clipgroup());
        }
        f
    }

    #[inline(always)]
    unsafe fn skips(&self, touch: Ed) -> bool {
        let solid = *touch.solid();
        if solid < SOLID_BBOX as f32 || (self.kind == MOVE_NOMONSTERS && solid != SOLID_BSP as f32) {
            return true;
        }
        if self.passedict.0.is_null() {
            return false;
        }
        // itself, its owner, what it owns, its clip group
        self.passedict == touch
            || self.owner == touch
            || self.passnum == *touch.owner()
            || (self.clipgroup != 0 && self.clipgroup == int(*touch.clipgroup()))
            || (self.point && same(*touch.mins(), *touch.maxs()) && (self.kind != MOVE_MISSILE || touch.int_flags() & FL_MONSTER == 0))
    }
}

/// updates what an entity's animation looks like now
#[inline(always)]
pub(super) unsafe fn update_frames(ent: Ed, model: *mut model_t) {
    let blend = |e: Ed| (&raw mut (*e.private()).framegroupblend).cast();
    let frames = |e: Ed| (&raw mut (*e.private()).frameblend).cast();
    VM_GenerateFrameGroupBlend(prog(), blend(ent), ent);
    VM_FrameBlendFromFrameGroupBlend(frames(ent), blend(ent), model, time());
    VM_UpdateEdictSkeleton(prog(), ent, model, frames(ent));
}

/// a model in the world
pub(super) struct Placed {
    pub model: *mut model_t,
    pub matrix: Matrix4x4,
    pub inverse: Matrix4x4,
}

impl Placed {
    #[inline(always)]
    pub fn new(model: *mut model_t, matrix: Matrix4x4) -> Placed {
        Placed { model, matrix, inverse: matrix.invert_simple() }
    }
}

/// Collision_ClipToGenericEntity against an entity's model, or its box if it has none
#[allow(clippy::too_many_arguments)]
#[inline(always)]
pub(super) unsafe fn clip_box(out: *mut trace_t, touch: Ed, at: &Placed, body: i32, start: V3, mins: V3, maxs: V3, end: V3, masks: Masks, extend: f32) {
    let p = touch.private();
    let (frameblend, skeleton) = ((&raw const (*p).frameblend).cast(), &raw const (*p).skeleton);
    let (bodymins, bodymaxs) = (*touch.mins(), *touch.maxs());
    let Masks { hit, skip, skipmaterial } = masks;
    if collision_debug_tracelineasbox.integer != 0 {
        return Collision_ClipToGenericEntity(
            out, at.model, frameblend, skeleton, bodymins.as_ptr(), bodymaxs.as_ptr(), body, (&raw const at.matrix).cast_mut().cast(), (&raw const at.inverse).cast_mut().cast(),
            start.as_ptr(), mins.as_ptr(), maxs.as_ptr(), end.as_ptr(), hit, skip, skipmaterial, extend,
        );
    }
    xrs_clip_to_generic_entity(
        out, at.model, frameblend, skeleton, bodymins.as_ptr(), bodymaxs.as_ptr(), body, &at.matrix, &at.inverse,
        start.as_ptr(), mins.as_ptr(), maxs.as_ptr(), end.as_ptr(), hit, skip, skipmaterial, extend, collision_impactnudge.value,
    );
}

unsafe fn clip_line(out: *mut trace_t, touch: Ed, at: &Placed, body: i32, m: &Move) {
    let p = touch.private();
    let (frameblend, skeleton) = ((&raw const (*p).frameblend).cast(), &raw const (*p).skeleton);
    let (bodymins, bodymaxs) = (*touch.mins(), *touch.maxs());
    let Masks { hit, skip, skipmaterial } = m.masks;
    if collision_debug_tracelineasbox.integer != 0 {
        return Collision_ClipLineToGenericEntity(
            out, at.model, frameblend, skeleton, bodymins.as_ptr(), bodymaxs.as_ptr(), body, (&raw const at.matrix).cast_mut().cast(), (&raw const at.inverse).cast_mut().cast(),
            m.start.as_ptr(), m.end.as_ptr(), hit, skip, skipmaterial, m.extend, false,
        );
    }
    xrs_clip_line_to_generic_entity(
        out, at.model, frameblend, skeleton, bodymins.as_ptr(), bodymaxs.as_ptr(), body, &at.matrix, &at.inverse,
        m.start.as_ptr(), m.end.as_ptr(), hit, skip, skipmaterial, m.extend, false, collision_impactnudge.value,
    );
}

#[inline(always)]
unsafe fn clip_to_entity<const MODE: u8>(m: &Move, touch: Ed, monstermins: V3, monstermaxs: V3, out: *mut trace_t) {
    let solid = *touch.solid();
    let body = if solid == SOLID_CORPSE as f32 { SUPERCONTENTS_CORPSE } else { SUPERCONTENTS_BODY };
    let model = if int(solid) == SOLID_BSP || m.kind == MOVE_HITMODEL { touch.model() } else { core::ptr::null_mut() };
    let origin = *touch.origin();
    let matrix = if model.is_null() {
        let mut matrix = Matrix4x4::IDENTITY;
        for (row, o) in matrix.m.iter_mut().zip(origin) {
            row[3] = o;
        }
        matrix
    } else {
        let [pitch, yaw, roll] = *touch.angles();
        Matrix4x4::from_quake_entity(origin, [SV_GetPitchSign(prog(), touch) as f32 * pitch, yaw, roll], 1.0)
    };
    let at = Placed::new(model, matrix);
    update_frames(touch, model);

    let monster = m.kind == MOVE_MISSILE && touch.int_flags() & FL_MONSTER != 0;
    match MODE {
        // the extend parameter of a point is 0
        _ if monster => clip_box(out, touch, &at, body, m.start, monstermins, monstermaxs, m.end, m.masks, m.extend),
        POINT => {
            let p = touch.private();
            let Masks { hit, skip, skipmaterial } = m.masks;
            let (bodymins, bodymaxs) = (*touch.mins(), *touch.maxs());
            xrs_clip_point_to_generic_entity(
                out, model, (&raw const (*p).frameblend).cast(), &raw const (*p).skeleton, bodymins.as_ptr(), bodymaxs.as_ptr(), body,
                &at.matrix, &at.inverse, m.start.as_ptr(), hit, skip, skipmaterial,
            )
        }
        LINE => clip_line(out, touch, &at, body, m),
        _ => clip_box(out, touch, &at, body, m.start, m.mins, m.maxs, m.end, m.masks, m.extend),
    }
}

static mut CONTAINING: EdictList = NO_EDICTS;

/// SV_PointSuperContents
pub unsafe fn point_supercontents(point: V3) -> i32 {
    let mut contents = 0;
    let world = *xrs_svphys_env.worldmodel;
    if let Some(f) = world.as_ref().and_then(|w| w.PointSuperContents) {
        contents = f(world, 0, point.as_ptr());
    }
    if sv_gameplayfix_swiminbmodels.integer == 0 {
        return contents;
    }
    let list = &raw mut CONTAINING;
    for i in 0..entities_in_box(point, point, list) {
        let touch = (*list)[i];
        if *touch.solid() != SOLID_BSP as f32 {
            continue;
        }
        let model = touch.model();
        let Some(f) = model.as_ref().and_then(|m| m.PointSuperContents) else { continue };
        let inside = Matrix4x4::from_quake_entity(*touch.origin(), *touch.angles(), 1.0).invert_simple().transform(&point);
        // bound(0, frame, numframes - 1), which has no lower limit if there are no frames
        let frame = int(*touch.frame());
        let frame = if frame >= 0 { min(frame, (*model).numframes.wrapping_sub(1)) } else { 0 };
        contents |= f(model, frame, inside.as_ptr());
    }
    contents
}

type P = *const f32;
#[inline(always)]
unsafe fn v3(p: P) -> V3 {
    *p.cast()
}

/// # Safety
/// As the C: vectors of 3 floats, an edict or NULL, a server that runs.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_sv_tracebox(out: *mut trace_t, start: P, mins: P, maxs: P, end: P, kind: i32, passedict: Ed, hit: i32, skip: i32, skipmaterial: i32, extend: f32) {
    *out = trace_box(v3(start), v3(mins), v3(maxs), v3(end), kind, passedict, Masks { hit, skip, skipmaterial }, extend);
}

/// # Safety
/// As `xrs_sv_tracebox`
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_sv_traceline(out: *mut trace_t, start: P, end: P, kind: i32, passedict: Ed, hit: i32, skip: i32, skipmaterial: i32, extend: f32) {
    *out = trace_line(v3(start), v3(end), kind, passedict, Masks { hit, skip, skipmaterial }, extend);
}

/// # Safety
/// As `xrs_sv_tracebox`
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_tracepoint(out: *mut trace_t, start: P, kind: i32, passedict: Ed, hit: i32, skip: i32, skipmaterial: i32) {
    *out = trace_point(v3(start), kind, passedict, Masks { hit, skip, skipmaterial });
}

/// # Safety
/// As `xrs_sv_tracebox`
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_pointsupercontents(point: P) -> i32 {
    point_supercontents(v3(point))
}

/// # Safety
/// NULL or an edict
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_hitmask(passedict: Ed) -> i32 {
    hit_mask(passedict)
}
