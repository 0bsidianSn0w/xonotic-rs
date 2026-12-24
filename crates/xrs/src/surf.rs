// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rsurf.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What gl_rsurf.c still did itself after [`crate::vis`] took the walk over the visible clusters: which leafs and
//! surfaces of the world are visible, which of them a light reaches, their shadow maps and lighting, and lightmaps
//! that change while the game runs.
//!
//! - [`cull`]: boxes against the planes of a frustum
//! - [`world`]: the visible leafs and surfaces of a view
//! - [`lightinfo`]: the leafs, surfaces and triangles that a light reaches
//! - [`draw`]: batches of surfaces for shadow maps and lights, water planes
//! - [`lightmap`]: q1bsp and q2bsp lightmaps with animated styles and stains
//!
//! The engine's variables and functions are in [`env::Env`], one constant record in gl_rsurf.c.

pub mod cull;
pub mod draw;
pub mod env;
pub mod lightinfo;
pub mod lightmap;
pub mod world;
