// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What model_shared.c still did itself after [`crate::meshbuild`] and [`crate::q3shader`]: the cache of loaded
//! models, and meshes and materials that are made while loading or while drawing.
//!
//! - [`cache`]: the models by name, which are in use and which can go
//! - [`load`]: loads a model with the loader for its format
//! - [`shadowmesh`]: meshes of triangles that share vertices, for shadows and physics
//! - [`surfmesh`]: vertex buffers and surface order of a model
//! - [`dynamic`]: models that are filled anew in every frame (user interface, polygons of the game)
//! - [`custom`]: materials without a shader file
//! - [`export`]: the modeldecompile command
//!
//! The engine's variables and functions are in [`env::Env`], one constant record in model_shared.c.

pub mod cache;
pub mod custom;
pub mod dynamic;
pub mod env;
pub mod export;
pub mod load;
pub mod shadowmesh;
pub mod surfmesh;
