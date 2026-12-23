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

//! The CPU work done for every batch of surfaces in every frame: what a material looks like right now, which shader
//! draws it, that shader's uniforms and textures, and the loops that split a model's surfaces into batches.
//!
//! OpenGL calls and the engine's own GL state stay in C, behind the function pointers of [`env::Env`]. The exception are
//! uniforms: `glUniform` is called from [`uniforms`], which skips values that are already set.
//!
//! From the outside in:
//! - [`surfaces`]: which surfaces to draw
//! - [`batch`]: batches, and what happens to each
//! - [`entity`]: what the surfaces belong to
//! - [`texture`]: the material
//! - [`water`]: water planes
//! - [`setup`], [`shader`], [`uniforms`]: the shader
//! - [`frame`]: once per frame

pub mod batch;
pub mod entity;
pub mod env;
pub mod frame;
pub mod setup;
pub mod shader;
pub mod surfaces;
pub mod texture;
pub mod uniforms;
pub mod water;
