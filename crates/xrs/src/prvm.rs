// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), David Knapp (Cloudwalk),
// Dale Weiler (graphitemaster) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_edict.c and prvm_exec.c of DarkPlaces; the original copyright and licence above carry over to
// this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What the QuakeC VM does around the interpreter: the entities of a program and their reuse, entity text and spawn
//! functions, the steps of loading a program that follow its file, console commands, break- and watchpoints, the leak
//! test, stack traces, profiles, and the entering and leaving of functions.
//!
//! crate::progs has the files, strings, lookups, value texts and the garbage collection. The interpreter loop
//! (prvm_execprogram.h) and the glue that registers commands and raises load errors stay C.
//!
//! prog->error_cmd does not return, it jumps out of all frames: nothing here holds memory of Rust's allocator while
//! it calls something that may raise an error.

mod commands;
mod debug;
mod edict;
mod engine;
mod exec;
mod leak;
mod load;
mod print;
mod profile;
mod spawn;
mod trace;

pub use edict::{xrs_prvm_alloc, xrs_prvm_free};
