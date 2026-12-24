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

//! The server's physics (replaces engine/sv_phys.c and sv_move.c): traces through the world and its entities, links
//! into the area grid, and how every movetype moves.
//!
//! Every float operation has the C's order and precision, and everything QuakeC can see happens in the C's order. A
//! touch, think or blocked function can change, remove and spawn any entity, and move the memory of all fields and
//! private data. So nothing is kept over a call into QuakeC that the C reads again: `edict::Ed` is only the address of
//! an edict (those don't move), its accessors look up the field each time, and a value the C keeps in a local variable
//! is in a local variable here.
//!
//! The C may leave these functions through a longjmp (Host_Error), so nothing here has a destructor.
//!
//! - `engine`: what this needs from the C
//! - `edict`: fields of entities and globals of the program
//! - `math`: vectors and angles
//! - `trace`: SV_TraceBox, SV_TraceLine, SV_TracePoint, SV_PointSuperContents
//! - `link`: the area grid and touching triggers
//! - `think`: think functions, and the touch functions of two entities that hit each other
//! - `velocity`: limits, gravity, and sliding off a plane
//! - `push`: moving an entity along a line, and getting it out of solid
//! - `flymove`: moving with sliding along what is hit
//! - `pusher`: doors and lifts
//! - `water`: water level and transitions
//! - `walk`: players
//! - `toss`: missiles, items and gibs
//! - `simple`: MOVETYPE_FOLLOW, NOCLIP and STEP
//! - `frame`: a frame of all entities, a client's move
//! - `monster`: sv_move.c

pub mod edict;
pub mod engine;
pub mod flymove;
pub mod frame;
pub mod link;
pub mod math;
pub mod monster;
pub mod push;
pub mod pusher;
pub mod simple;
pub mod think;
pub mod toss;
pub mod trace;
pub mod velocity;
pub mod walk;
pub mod water;

use edict::Ed;

// server.h, world.h, bspfile.h, qdefs.h (sv_phys.c asserts the values)
pub const MOVETYPE_NONE: i32 = 0;
pub const MOVETYPE_WALK: i32 = 3;
pub const MOVETYPE_STEP: i32 = 4;
pub const MOVETYPE_FLY: i32 = 5;
pub const MOVETYPE_TOSS: i32 = 6;
pub const MOVETYPE_PUSH: i32 = 7;
pub const MOVETYPE_NOCLIP: i32 = 8;
pub const MOVETYPE_FLYMISSILE: i32 = 9;
pub const MOVETYPE_BOUNCE: i32 = 10;
pub const MOVETYPE_BOUNCEMISSILE: i32 = 11;
pub const MOVETYPE_FOLLOW: i32 = 12;
pub const MOVETYPE_FAKEPUSH: i32 = 13;
pub const MOVETYPE_PHYSICS: i32 = 32;
pub const MOVETYPE_FLY_WORLDONLY: i32 = 33;
pub const MOVETYPE_USER_FIRST: i32 = 128;
pub const MOVETYPE_USER_LAST: i32 = 191;

pub const SOLID_NOT: i32 = 0;
pub const SOLID_TRIGGER: i32 = 1;
pub const SOLID_BBOX: i32 = 2;
pub const SOLID_SLIDEBOX: i32 = 3;
pub const SOLID_BSP: i32 = 4;
pub const SOLID_CORPSE: i32 = 5;

pub const FL_FLY: i32 = 1;
pub const FL_SWIM: i32 = 2;
pub const FL_MONSTER: i32 = 32;
pub const FL_ITEM: i32 = 256;
pub const FL_ONGROUND: i32 = 512;
pub const FL_PARTIALGROUND: i32 = 1024;
pub const FL_WATERJUMP: i32 = 2048;

pub const MOVE_NORMAL: i32 = 0;
pub const MOVE_NOMONSTERS: i32 = 1;
pub const MOVE_MISSILE: i32 = 2;
pub const MOVE_WORLDONLY: i32 = 3;
pub const MOVE_HITMODEL: i32 = 4;

pub const SUPERCONTENTS_SOLID: i32 = 0x1;
pub const SUPERCONTENTS_BODY: i32 = 0x20;
pub const SUPERCONTENTS_CORPSE: i32 = 0x40;
pub const SUPERCONTENTS_PLAYERCLIP: i32 = 0x100;
pub const SUPERCONTENTS_MONSTERCLIP: i32 = 0x200;
/// lava, slime and water
pub const SUPERCONTENTS_LIQUIDSMASK: i32 = 0xe;

pub const CONTENTS_EMPTY: i32 = -1;
pub const CONTENTS_WATER: i32 = -3;
pub const CONTENTS_SLIME: i32 = -4;

pub const MAX_EDICTS: usize = 32768;
pub const MAX_MODELS: i32 = 8192;

/// one of the C's `static prvm_edict_t *list[MAX_EDICTS]`: a function that is called again from a callback overwrites
/// its own list, as in the C
pub type EdictList = [Ed; MAX_EDICTS];
pub const NO_EDICTS: EdictList = [Ed(core::ptr::null_mut()); MAX_EDICTS];

/// what the C does with an entity that is on the ground
#[inline(always)]
pub unsafe fn set_onground(ent: Ed, on: bool) {
    let flags = ent.int_flags();
    *ent.flags() = if on { flags | FL_ONGROUND } else { flags & !FL_ONGROUND } as f32;
}
