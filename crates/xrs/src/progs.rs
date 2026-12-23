// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), David Knapp (Cloudwalk),
// Dale Weiler (graphitemaster) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_edict.c of DarkPlaces; the original copyright and licence above carry over to
// this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! QuakeC programs: loading, strings, lookup by name, entity text (replaces the bulk of engine/prvm_edict.c).
//!
//! Program files and entity text come from servers, so everything read from them is bounds-checked. Errors are
//! returned as codes: the C wrappers in prvm_edict.c raise them, because prog->error_cmd is a longjmp that must
//! not cross Rust frames. The layout of everything in prvm_prog_t is the C's (the interpreter and the native
//! QuakeC compiler read it); the indexes this port adds sit behind the arrays they belong to, in the same
//! allocation, so they live and die with the program.
//!
//! Everything the engine provides comes through one table, `xrs_progs_env`.

/// name index behind globaldefs, fielddefs and functions
pub mod find;
/// garbage collection and the leak test's searches
pub mod gc;
/// program files to memory
pub mod load;
/// entity and savegame text to values
pub mod parse;
/// .po translations
pub mod po;
/// string numbers
pub mod strings;
/// shared types, the engine's table
pub mod types;
/// values to text, savegame writing
pub mod value;
