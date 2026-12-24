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

//! Water: how deep an entity is in it, and what happens when it gets in and out.

use super::edict::{execute, global, Ed};
use super::engine::*;
use super::trace::point_supercontents;
use super::*;

/// SV_CheckContentsTransition: tells QuakeC that the contents have changed. Returns whether there is a function for it.
unsafe fn contents_transition(ent: Ed, contents: i32) -> bool {
    if *ent.watertype() == contents as f32 || *ent.contentstransition() == 0 {
        return false;
    }
    *global::at::<f32>(global::PARM0) = *ent.watertype();
    *global::at::<f32>(global::PARM1) = contents as f32;
    *global::self_() = ent.num();
    *global::time() = time() as f32;
    execute(*ent.contentstransition(), c"contentstransition: NULL function");
    true
}

/// SV_CheckWater: sets waterlevel (1 feet, 2 middle, 3 eyes) and watertype. Returns whether it swims.
pub unsafe fn check_water(ent: Ed) -> bool {
    let origin = *ent.origin();
    let mut point = [origin[0], origin[1], origin[2] + (*ent.mins())[2] + 1.0];
    let native = Mod_Q1BSP_NativeContentsFromSuperContents(point_supercontents(point));
    // 0: just spawned
    if *ent.watertype() != 0.0 {
        contents_transition(ent, native);
    }

    *ent.waterlevel() = 0.0;
    *ent.watertype() = CONTENTS_EMPTY as f32;
    // QuakeC may have changed the contents of the point
    if in_liquid(point) {
        *ent.watertype() = native as f32;
        *ent.waterlevel() = 1.0;
        point[2] = ((*ent.origin())[2] as f64 + ((*ent.mins())[2] + (*ent.maxs())[2]) as f64 * 0.5) as f32;
        if in_liquid(point) {
            *ent.waterlevel() = 2.0;
            point[2] = (*ent.origin())[2] + (*ent.view_ofs())[2];
            if in_liquid(point) {
                *ent.waterlevel() = 3.0;
            }
        }
    }
    *ent.waterlevel() > 1.0
}

unsafe fn in_liquid(point: [f32; 3]) -> bool {
    point_supercontents(point) & SUPERCONTENTS_LIQUIDSMASK != 0
}

/// SV_CheckWaterTransition: for what isn't a player. Without sv_gameplayfix_fixedcheckwatertransition it keeps Quake's
/// bugs (waterlevel 1 for what spawned, and the contents as the level outside of water).
pub unsafe fn check_water_transition(ent: Ed) {
    let contents = Mod_Q1BSP_NativeContentsFromSuperContents(point_supercontents(*ent.origin()));
    // read again after QuakeC, which can change it
    let fixed = || sv_gameplayfix_fixedcheckwatertransition.integer != 0;
    if *ent.watertype() == 0.0 {
        // just spawned
        if !fixed() {
            *ent.watertype() = contents as f32;
            *ent.waterlevel() = 1.0;
            return;
        }
    } else if !contents_transition(ent, contents) {
        let was = *ent.watertype() == CONTENTS_WATER as f32 || *ent.watertype() == CONTENTS_SLIME as f32;
        let is = contents == CONTENTS_WATER || contents == CONTENTS_SLIME;
        let sound = sv_sound_watersplash.string;
        if !sound.is_null() && was != is {
            SV_StartSound(ent, 0, sound, 255, 1.0, false, 1.0);
        }
    }

    if contents <= CONTENTS_WATER {
        *ent.watertype() = contents as f32;
        *ent.waterlevel() = 1.0;
    } else {
        *ent.watertype() = CONTENTS_EMPTY as f32;
        *ent.waterlevel() = if fixed() { 0.0 } else { contents as f32 };
    }
}
