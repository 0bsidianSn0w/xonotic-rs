// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/clvm_cmds.c and csprogs.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Builtins of the client's QuakeC program (CSQC), and what the engine does around its calls.
//!
//! - `vm`: access to a program's globals, parameters, edicts and strings, and the engine's table `xrs_clvm_env`
//! - `scene`: addentities and addentity: think and predraw, then from the fields of an edict to a render entity
//! - `tags`: the matrix of an edict with all it is attached to, gettaginfo, gettagindex, setattachment
//! - `skel`: the skeleton objects of FTE_CSQC_SKELETONOBJECTS, frames by name
//! - `view`: setproperty and getproperty, project and unproject
//! - `polygon`: R_BeginPolygon, R_PolygonVertex, R_EndPolygon
//! - `particles`: particle themes and the particles spawned from them
//! - `query`: getstat*, getentity, getinputstate, findradius, findbox
//! - `entities`: CSQC entities in a network message, the globals set before a call
//!
//! The builtins have the C's signature, so the table of builtins points straight at them. The results (globals,
//! fields, engine state) are the same bit for bit, as are the messages and their order. prog->error_cmd and errors in
//! QuakeC leave by longjmp: nothing in these modules holds anything to drop, and nothing is cached over a call into
//! QuakeC, which can move the fields, free the edict, and change any global.
//!
//! What stays in C: builtins that only hand their parameters to one engine function (sounds, traces, pics and text,
//! effects by number, messages), where there is nothing to gain.

mod entities;
mod particles;
mod polygon;
mod query;
mod scene;
mod skel;
mod tags;
mod view;
mod vm;

pub use entities::{xrs_csqc_readentities, xrs_csqc_setglobals};
pub use particles::{
    xrs_clvm_delayedparticle, xrs_clvm_initparticlespawner, xrs_clvm_particletheme, xrs_clvm_particlethemefree, xrs_clvm_particlethemesave, xrs_clvm_resetparticle,
    xrs_clvm_spawnparticle, Spawner, Theme,
};
pub use polygon::{xrs_clvm_polygonbegin, xrs_clvm_polygonend, xrs_clvm_polygonvertex};
pub use query::{xrs_clvm_findbox, xrs_clvm_findradius, xrs_clvm_getentity, xrs_clvm_getinputstate, xrs_clvm_getstatf, xrs_clvm_getstati, xrs_clvm_getstats};
pub use scene::{xrs_clvm_addentities, xrs_clvm_addentity};
pub use skel::{
    xrs_clvm_frameduration, xrs_clvm_frameforname, xrs_clvm_skel_build, xrs_clvm_skel_copybones, xrs_clvm_skel_find_bone, xrs_clvm_skel_get_boneabs, xrs_clvm_skel_get_bonename,
    xrs_clvm_skel_get_boneparent, xrs_clvm_skel_get_bonerel, xrs_clvm_skel_get_numbones, xrs_clvm_skel_mul_bone, xrs_clvm_skel_mul_bones, xrs_clvm_skel_set_bone,
};
pub use tags::{xrs_clvm_entitymatrix, xrs_clvm_gettagindex, xrs_clvm_gettaginfo, xrs_clvm_pitchsign, xrs_clvm_setattachment, xrs_clvm_tagmatrix};
pub use view::{xrs_clvm_project, xrs_clvm_setview, xrs_clvm_unproject};
pub use vm::Env;
