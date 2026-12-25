// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and EvilTypeGuy
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cmd.c and engine/cvar.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Console commands and cvars (replaces the text handling and the lookups of engine/cmd.c and engine/cvar.c).
//! Exact: the same commands run with the same arguments, the same values, messages, list orders and config file.
//!
//! What calls back into the game (cvar callbacks, the handlers of commands, notifying clients) and takes locks stays in
//! C, and so do exec with its settings for certain games, setting up the interpreters, and the very small commands
//! (wait, echo). The allocations made here go through small C functions, so they are in the engine's pools.
//! As in the C, all of this runs on the main thread or under the engine's command lock.
//!
//! Where the C is unsafe, this differs:
//! - an engine cvar that replaces an allocated one of the same name left the hash table pointing at the freed cvar;
//!   here the hash entry moves to the new one
//! - the list of matches for an empty partial name overran its buffer; here it is empty, as the count of matches says
//! - a cvar can be set to a part of its own value (the C copied from the freed old value)
//! - Cmd_QuoteString with an output size of 0 writes nothing

/// alias, unalias, toggle
pub mod alias;
/// the command buffer: splitting text into commands
pub mod buffer;
/// the lists of commands
pub mod commands;
/// tab completion
pub mod complete;
/// creating, changing and deleting cvars
pub mod cvar;
mod engine;
/// $cvar, ${cvar q}, $1 and quoting
pub mod expand;
/// finding commands and aliases
pub mod find;
mod index;
/// cvarlist, cmdlist, apropos
pub mod list;
/// the cvar hash table
pub mod lookup;
/// running commands
pub mod run;
/// setting cvars, set, seta, unset, defaults
pub mod set;
/// splitting a command into its arguments
pub mod tokenize;
pub(crate) mod types;
/// writing cvars to the config file
pub mod write;
