// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What gl_rmain.c still did in C after [`crate::rmain`], [`crate::material`], [`crate::rsurf`] and
//! [`crate::shadow`], in the order of what it costs in a frame.
//!
//! - [`program`]: which shader program is in use, and the simple shaders (2D, depth, deferred lights)
//!
//! Each module has a record of the engine's variables and functions it uses. gl_rmain.c fills it in once, as a
//! constant, so passing it costs nothing, and the tests put their own in. engine/xrs_rmain2.h is the C side.

pub mod program;
