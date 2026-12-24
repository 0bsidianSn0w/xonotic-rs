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

//! Think functions, and the touch functions of two entities that hit each other.

use super::edict::{execute, global, prog, Ed, SelfOther};
use super::engine::*;
use super::math::{max, neg, normal};
use super::*;
use crate::sys::trace_t;

/// progsvm.h: what `mark` of an entity says while its touch functions run
const MARK_WAIT_FOR_SETORIGIN: i32 = -1;
const MARK_SETORIGIN_CAUGHT: i32 = -2;

/// whether it is time to think before the end of this frame
#[inline(always)]
pub unsafe fn thinks_this_frame(ent: Ed) -> bool {
    *ent.nextthink() > 0.0 && *ent.nextthink() as f64 <= time() + frametime()
}

/// SV_RunThink: thinks if it is time to. Not for pushers, which must be exact: this runs before the entity moves.
/// Returns whether the entity still exists.
pub unsafe fn run_think(ent: Ed) -> bool {
    // (a NaN thinks)
    if *ent.nextthink() <= 0.0 || *ent.nextthink() as f64 > time() + frametime() {
        return true;
    }
    for _ in 0..128 {
        if ent.free() {
            break;
        }
        // nothing thinks in the past, which a trigger with a local time can ask for
        *global::time() = max(time(), *ent.nextthink() as f64) as f32;
        *ent.nextthink() = 0.0;
        *global::self_() = ent.num();
        *global::other() = Ed::world().num();
        execute(*ent.think(), c"QC function self.think is missing");
        // Many set nextthink to time to think every frame, that must not loop. The time is the global, which the
        // function can have changed.
        let next = *ent.nextthink();
        if next <= *global::time() || next as f64 > time() + frametime() || sv_gameplayfix_multiplethinksperframe.integer == 0 {
            break;
        }
    }
    !ent.free()
}

/// SV_Impact: `e1` has hit `trace.ent`, both touch functions run. Returns false if one of them has moved `e1`.
pub unsafe fn impact(e1: Ed, trace: &trace_t) -> bool {
    let e2 = Ed(trace.ent.cast());
    (*e1.private()).mark = MARK_WAIT_FOR_SETORIGIN;

    let old = SelfOther::save();
    let tempstrings = (*prog()).tempstringsbuf.cursize;
    VM_SetTraceGlobals(prog(), trace);

    if touches(e1, e2, e1) {
        *global::time() = time() as f32;
        *global::self_() = e1.num();
        *global::other() = e2.num();
        execute(*e1.touch(), c"QC function self.touch is missing");
    }
    if touches(e1, e2, e2) {
        *global::time() = time() as f32;
        *global::self_() = e2.num();
        *global::other() = e1.num();
        *global::trace_endpos() = *e2.origin();
        *global::trace_plane_normal() = neg(normal(trace));
        *global::trace_plane_dist() = -trace.plane.normal_and_dist[3];
        *global::trace_ent() = e1.num();
        *global::trace_dpstartcontents() = 0.0;
        *global::trace_dphitcontents() = 0.0;
        *global::trace_dphitq3surfaceflags() = 0.0;
        *global::trace_dphittexturename() = 0;
        execute(*e2.touch(), c"QC function self.touch is missing");
    }

    old.restore();
    (*prog()).tempstringsbuf.cursize = tempstrings;

    let mark = (*e1.private()).mark;
    if mark == MARK_WAIT_FOR_SETORIGIN || mark == MARK_SETORIGIN_CAUGHT {
        (*e1.private()).mark = 0;
    } else {
        Con_Printf(c"^1The edict mark had been overwritten! Please debug this.\n".as_ptr());
    }
    mark != MARK_SETORIGIN_CAUGHT
}

/// whether `whose` touch function runs when `e1` hits `e2`
#[inline(always)]
unsafe fn touches(e1: Ed, e2: Ed, whose: Ed) -> bool {
    !e1.free() && !e2.free() && *whose.touch() != 0 && *whose.solid() != SOLID_NOT as f32
}
