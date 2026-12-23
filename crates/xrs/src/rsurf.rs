// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c, engine/polygon.c and engine/fractalnoise.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The CPU geometry of the surface renderer (gl_rmain.c): which vertices a batch of surfaces needs, and whatever
//! has to be computed for them before they go to the GPU. Exact: same arrays chosen, same
//! contents. (The copied arrays of a batch are one allocation, and a few that the C would make twice are only
//! made once.)
//!
//! - `state`: the engine's `rsurface` (mirrored) and the other engine variables these functions use
//! - `batch`: RSurf_PrepareVerticesForBatch: static, combined index or copied vertices
//! - `skeletal`: skeletal animation of copied vertices
//! - `deform`: q3 deformvertexes
//! - `texcoord`: q3 tcgen and tcmod turb, which are done per vertex
//! - `wave`: q3 wave functions and the noise of deformvertexes normal
//! - `tcmod`: the other q3 tcmods, which are a texture matrix
//! - `light`: q1bsp vertex colours from lightstyles, and fog
//! - `decals`: clipping decals out of models and building their vertices

pub mod batch;
pub mod decals;
mod deform;
pub mod light;
mod simd;
mod skeletal;
pub mod state;
pub mod tcmod;
mod texcoord;
pub(crate) mod wave;
