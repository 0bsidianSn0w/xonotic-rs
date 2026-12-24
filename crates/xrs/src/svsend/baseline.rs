// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_main.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The states of the entities at the start of a map, which clients of older protocols get as part of the signon

use super::edict::{prog, Ed};
use super::engine::*;
use super::num::*;
use super::precache::model_index;
use super::*;

/// SV_CreateBaseline: stores each entity's baseline and writes them to sv.signon
///
/// # Safety
/// The map has been loaded and its entities have been spawned.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_baselines() {
    let out = Out(&raw mut sv.signon);
    let mut number = 0;
    while number < (*prog()).max_edicts {
        let ent = Ed::of(number);
        // free ones too
        let baseline = &raw mut (*ent.private()).baseline;
        *baseline = crate::clents::DEFAULT;
        let isplayer = number > 0 && number <= svs.maxclients;
        if ent.free() || (number > svs.maxclients && *ent.modelindex() == 0.0) {
            number += 1;
            continue;
        }

        (*baseline).origin = *ent.origin();
        (*baseline).angles = *ent.angles();
        (*baseline).frame = int(*ent.frame()) as u16;
        (*baseline).skin = int(*ent.skin()) as u8;
        if isplayer {
            (*baseline).colormap = number as u8;
            (*baseline).modelindex = model_index(c"progs/player.mdl".as_ptr(), 1) as u16;
        } else {
            (*baseline).colormap = 0;
            (*baseline).modelindex = int(*ent.modelindex()) as u16;
        }

        let b = *baseline;
        let bjp = is_bjp(sv.protocol);
        let large = (b.modelindex | b.frame) & 0xFF00 != 0 && !bjp;
        out.byte(if large { SVC_SPAWNBASELINE2 } else { SVC_SPAWNBASELINE });
        out.short(number);
        if large || bjp {
            out.short(b.modelindex as c_int);
        } else {
            out.byte(b.modelindex as c_int);
        }
        if large {
            out.short(b.frame as c_int);
        } else {
            out.byte(b.frame as c_int);
        }
        out.byte(b.colormap as c_int);
        out.byte(b.skin as c_int);
        for i in 0..3 {
            out.coord(b.origin[i], sv.protocol);
            out.angle(b.angles[i], sv.protocol);
        }
        number += 1;
    }
}
