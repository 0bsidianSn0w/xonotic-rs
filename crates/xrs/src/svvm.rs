// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/svvm_cmds.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Builtins of the server's QuakeC program that do real work themselves.
//!
//! - `vm`: the engine's table `xrs_svvm_env`; everything else is shared with `vmcmds`
//! - `query`: findradius, findbox, and the stats that the program defines (SV_AddStat)
//! - `tags`: the matrix of an edict with all it is attached to, gettaginfo, skel_build, frameforname
//!
//! The other builtins for skeletons are the client's (clvm/skel.rs), which work with any program. What stays in C hands
//! its parameters to the engine: traces, moves, sounds, effects and messages.

mod query;
mod tags;
mod vm;

pub(crate) use tags::entity_matrix;
pub(crate) use vm::model_of;

pub use query::{xrs_svvm_findbox, xrs_svvm_findradius, xrs_svvm_updatecustomstats};
pub use tags::{xrs_svvm_entitymatrix, xrs_svvm_frameforname, xrs_svvm_gettaginfo, xrs_svvm_skel_build};
