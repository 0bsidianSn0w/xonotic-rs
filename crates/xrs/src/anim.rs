// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c, engine/mathlib.c (R_ConcatTransforms) and
// engine/mod_skeletal_animatevertices_generic.c and _sse.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Per-frame CPU animation of alias models: skeletal poses (`skeletal`) and vertex morphs of MD3 and MDL/MD2
//! models (`morph`), on four float lanes (`v4`: SSE2 on x86-64, plain arrays elsewhere).
//!
//! Exact: every output float is the same sum of the same f32 products in the same order as in the C. Only the
//! grouping of work changed: four bones are blended at once, and morph frames are summed per vertex instead of
//! one pass over the vertices per frame.
//!
//! Model files are not trusted here: frames, bone and blend indices outside their arrays (which the C would read
//! out of bounds) fall back to something harmless, see the functions.

mod morph;
mod skeletal;
pub(crate) use crate::v4;

pub use morph::{xrs_anim_md3_vertices, xrs_anim_mdl_vertices};
pub use skeletal::{xrs_anim_build_transforms, xrs_anim_skeletal_vertices};

/// MAX_FRAMEBLENDS of engine/client.h: every frameblend array has this many entries
const MAX_FRAMEBLENDS: usize = 8;
