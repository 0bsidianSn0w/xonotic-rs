// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_send.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Can a client see any part of a box? A few lines to random points in it decide.

use super::edict::{Ed, V3};
use super::engine::*;
use super::num::*;
use super::types::MAX_EDICTS;
use super::*;
use crate::matrix::Matrix4x4;
use crate::sys::{model_t, modtype_e};
use core::mem::MaybeUninit;

const MAX_TRACES: usize = 64;

/// brush.TraceLineOfSight
type LineOfSight = unsafe extern "C" fn(*mut model_t, *const f32, *const f32, *const f32, *const f32) -> bool;

/// lhrandom
#[inline(always)]
unsafe fn random(min: f32, max: f32) -> f32 {
    ((rand() as f64 + 0.5) / (2147483647.0 + 1.0) * (max - min) as f64 + min as f64) as f32
}
#[inline(always)]
unsafe fn random_point(mins: &V3, maxs: &V3) -> V3 {
    // in this order
    let x = random(mins[0], maxs[0]);
    let y = random(mins[1], maxs[1]);
    let z = random(mins[2], maxs[2]);
    [x, y, z]
}

/// A BSP entity that may be in the way
#[derive(Clone, Copy)]
struct Occluder {
    model: *mut model_t,
    sight: LineOfSight,
    /// from the world to the entity, and the box looked for there
    inverse: Matrix4x4,
    mins: V3,
    maxs: V3,
}

impl Occluder {
    /// None if one can see through the entity
    unsafe fn new(ent: Ed, boxmins: &V3, boxmaxs: &V3) -> Option<Occluder> {
        if *ent.solid() != SOLID_BSP {
            return None;
        }
        let model = ent.model_of();
        if model.is_null() {
            return None;
        }
        let sight = (*model).brush.TraceLineOfSight?;
        let alpha = *ent.alpha();
        if alpha != 0.0 && alpha < 1.0 || int(*ent.effects()) as u32 & EF_ADDITIVE != 0 {
            return None;
        }
        let mut angles = *ent.angles();
        // SV_GetPitchSign
        if (*model).type_ == modtype_e::mod_alias {
            angles[0] = -angles[0];
        }
        let inverse = Matrix4x4::from_quake_entity(*ent.origin(), angles, 1.0).invert_simple();
        // the box around the turned box
        let (mins, maxs) = (inverse.transform(boxmins), inverse.transform(boxmaxs));
        let center = middle(&mins, &maxs);
        let extents: V3 = core::array::from_fn(|i| (maxs[i] - center[i]).abs());
        Some(Occluder { model, sight, inverse, mins: core::array::from_fn(|i| center[i] - extents[i]), maxs: add(&center, &extents) })
    }

    unsafe fn blocks(&self, start: &V3, end: &V3) -> bool {
        let (start, end) = (self.inverse.transform(start), self.inverse.transform(end));
        !(self.sight)(self.model, start.as_ptr(), end.as_ptr(), self.mins.as_ptr(), self.maxs.as_ptr())
    }
}

/// how many occluders are prepared at once; more than that are rare
const BATCH: usize = 32;

/// SV_CanSeeBox: `numtraces` lines from around `eye` to random points in the box, which is made larger by `enlarge`
/// times its size and by `expand` units
pub(super) unsafe fn can_see_box(numtraces: c_int, eyejitter: f32, enlarge: f32, expand: f32, eye: &V3, entmins: &V3, entmaxs: &V3) -> bool {
    let numtraces = numtraces.min(MAX_TRACES as c_int);
    let eyemins = eye.map(|e| e - eyejitter);
    let eyemaxs = eye.map(|e| e + eyejitter);
    let mins: V3 = core::array::from_fn(|i| (enlarge + 1.0) * entmins[i] - enlarge * entmaxs[i] - expand);
    let maxs: V3 = core::array::from_fn(|i| (enlarge + 1.0) * entmaxs[i] - enlarge * entmins[i] + expand);

    let mut ends = [MaybeUninit::<V3>::uninit(); MAX_TRACES];
    ends[0].write(middle(&mins, &maxs));
    let count = numtraces.max(0) as usize;
    let mut i = 1;
    while i < count {
        ends[i].write(random_point(&mins, &maxs));
        i += 1;
    }
    // SAFETY: those have been written
    let ends = core::slice::from_raw_parts(ends.as_ptr().cast::<V3>(), count);

    // entities in the box around all lines
    static mut TOUCHED: [MaybeUninit<Ed>; MAX_EDICTS] = [MaybeUninit::uninit(); MAX_EDICTS];
    let touched = (&raw mut TOUCHED).cast::<Ed>();
    let mut numtouched = 0;
    if sv_cullentities_trace_entityocclusion.integer != 0 {
        let (mut clipmins, mut clipmaxs) = (eyemins, eyemaxs);
        for end in ends {
            for i in 0..3 {
                clipmins[i] = minf(clipmins[i], end[i]);
                clipmaxs[i] = maxf(clipmaxs[i], end[i]);
            }
        }
        numtouched = SV_EntitiesInBox(clipmins.as_ptr(), clipmaxs.as_ptr(), MAX_EDICTS as c_int, touched);
        if numtouched > MAX_EDICTS as c_int {
            Con_Printf(c"SV_EntitiesInBox returned %i edicts, max was %i\n".as_ptr(), numtouched, MAX_EDICTS as c_int);
            numtouched = MAX_EDICTS as c_int;
        }
    }

    // Each entity is prepared when the first line gets to it. Most lines are stopped by the map or by nothing.
    let mut next = 0;
    let mut occluders = [MaybeUninit::<Occluder>::uninit(); BATCH];
    let mut prepared = 0;

    'traces: for end in ends {
        let start = random_point(&eyemins, &eyemaxs);
        let world = sv.worldmodel;
        if !world.is_null() {
            if let Some(sight) = (*world).brush.TraceLineOfSight {
                if !sight(world, start.as_ptr(), end.as_ptr(), mins.as_ptr(), maxs.as_ptr()) {
                    continue;
                }
            }
        }
        for o in &occluders[..prepared] {
            if o.assume_init_ref().blocks(&start, end) {
                continue 'traces;
            }
        }
        while next < numtouched && prepared < BATCH {
            let occluder = Occluder::new(*touched.add(next as usize), &mins, &maxs);
            next += 1;
            if let Some(o) = occluder {
                let o = occluders[prepared].write(o);
                prepared += 1;
                if o.blocks(&start, end) {
                    continue 'traces;
                }
            }
        }
        // no room to remember these
        for i in next..numtouched {
            if let Some(o) = Occluder::new(*touched.add(i as usize), &mins, &maxs) {
                if o.blocks(&start, end) {
                    continue 'traces;
                }
            }
        }
        return true;
    }
    false
}

/// SV_CanSeeBox
///
/// # Safety
/// A server is running; the vectors are valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_canseebox(numtraces: c_int, eyejitter: f32, enlarge: f32, expand: f32, eye: *const V3, mins: *const V3, maxs: *const V3) -> bool {
    can_see_box(numtraces, eyejitter, enlarge, expand, &*eye, &*mins, &*maxs)
}
