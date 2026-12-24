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

//! What gl_rmain.c still did itself in every frame, for every entity or for every batch, after [`crate::material`],
//! [`crate::rsurf`] and [`crate::shadow`] took the larger parts.
//!
//! - [`framedata`]: memory that lasts for one frame
//! - [`buffers`], [`stream`]: vertices, indices and uniforms on their way to OpenGL
//! - [`upload`]: the arrays of a batch become OpenGL's vertex arrays, and are drawn
//! - [`matrix`]: the matrices of an entity
//! - [`transparent`]: surfaces from the transparent queue
//! - [`entities`]: the loops over all entities for the animation cache and decals
//! - [`sky`]: the box around sky surfaces
//! - [`skinframe`]: finding a texture by name, and its average color
//!
//! The engine's variables and functions are in [`env::Env`], one constant record in gl_rmain.c.

pub mod buffers;
pub mod entities;
pub mod env;
pub mod framedata;
pub mod matrix;
pub mod skinframe;
pub mod sky;
pub mod stream;
pub mod transparent;
pub mod upload;
