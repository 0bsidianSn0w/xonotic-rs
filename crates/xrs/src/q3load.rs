// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_brush.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Loading Quake 3 maps: everything Mod_Q3BSP_Load computes from the file, one exported function per lump, called by
//! the engine in the order of the C (each one relies on what the ones before stored in the model).
//!
//! - `lump`: the engine's side (`Loader`), errors, reading the file, and the header
//! - `geometry`: planes, brushes, effects, vertices and triangles
//! - `faces`: the surfaces and their mesh, with `patches` for how finely the curved ones are divided
//! - `tree`: models, leaf lists, leafs, nodes and visibility
//! - `lightmaps`, `lightgrid`: light, and the textures made of it
//! - `portals`: the polygons between leafs (also for Q1 and Q2 maps; only if mod_bsp_portalize is on)
//! - `models`: bounds of the submodels, and the list of things to collide with (for all model formats)
//!
//! Maps are untrusted downloads. The file is only read through bounds-checked slices, and sizes are computed without
//! overflow. What the C rejects is rejected with the same message; for a valid map the model gets the same contents
//! from the same memory pool, bit for bit (the collision geometry decides movement). Where the C would read or write
//! out of bounds the map is rejected or the bad part left out; each such place says so in a comment.

pub mod faces;
pub mod geometry;
pub mod lightgrid;
pub mod lightmaps;
pub mod lump;
pub mod models;
mod patches;
pub mod portals;
pub mod tree;
