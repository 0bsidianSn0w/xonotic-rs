// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Blub\0, terencehill, David Knapp (Cloudwalk) and
// bones_was_here (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/keys.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Keys (engine/keys.c): who gets a key event, bindings, key names, editing the console's and the chat's line, the history
//! of commands. The C keeps the variables other files use, opening files, registering commands and the calls that
//! depend on how the engine was built.
//!
//! Events are handled at once, in the order of the C. Anything called from here can print, bind keys or send events
//! itself, so the state is only touched through raw pointers and read again after each such call, where the C did so too.
//!
//! Exact, except where the C reads or writes outside its memory:
//! - pasting into a line that gets too long could leave it without a terminator; here its last byte is one
//! - QuakeC can't bind a key number below 0 in the first bind map. In the others that means a key of the map before, as
//!   in the C
//! - Ctrl+Tab with the cursor in front of the prompt (broken UTF-8 can put it there) starts behind the prompt
//! - if CSQC changes the binding of the very key it is asked about, the new one runs (the C ran the freed text)
//! - Page Up/Down and text sizes of 0: scrolls as with size 1 (the C divided by zero)
//! - a key can be bound to a text that is part of its old binding
//! - saving a binding or a command of nearly MAX_INPUTLINE characters works (the C's FS_Printf used its arguments twice)

/// key numbers to commands: setting, finding, listing, saving
pub mod bindings;
/// bind, unbind, bindlist, history and the like
pub mod commands;
mod edit;
mod engine;
/// Key_Event: who gets a key
pub mod event;
/// the commands typed before
pub mod history;
/// what keys do in the console and in the chat line
pub mod input;
/// key names
pub mod names;

/// MAX_KEYS (keys.c checks the constants here)
pub const MAX_KEYS: usize = 0xac00;
pub const MAX_BINDMAPS: usize = 8;
/// MAX_INPUTLINE
pub const LINE: usize = 16384;
