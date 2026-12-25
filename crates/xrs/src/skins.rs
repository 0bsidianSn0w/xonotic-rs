// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c and engine/model_sprite.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The images of models: skins of Quake and Quake 2 models with their skin files, and sprites, which are nothing but
//! images. [`crate::modload`] loads the geometry of models.
//!
//! - [`alias`]: skin files, Quake 2 models
//! - [`mdl`]: Quake models, which have their skins inside
//! - [`sprite`]: sprites of Quake (also with 32 bit colors), Half-Life and Quake 2
//!
//! The files come from servers, so every read is checked. Where the C would read past the end of a file, loading stops
//! with an error. `Host_Error` leaves through a longjmp: nothing here holds memory of its own.
//!
//! The engine's variables and functions are in [`env::Env`], one constant record in model_alias.c.

pub mod alias;
pub mod env;
pub mod mdl;
pub mod sprite;
