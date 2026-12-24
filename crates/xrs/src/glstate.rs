// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_backend.c and engine/gl_textures.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The OpenGL backend and texture manager (engine/gl_backend.c, engine/gl_textures.c), without the parts that are
//! nothing but engine or GL calls.
//!
//! - `arrays`: vertex array and texture binding state, and the calls that change it
//! - `viewport`: view and projection matrices of a viewport
//! - `textype`: texture formats, sizes, filters, the lists of textures in a pool
//! - `upload`: preparing pixels for an upload, and the regions of a texture that wait for one
//! - `dds`: reading and writing DDS files
//!
//! The setters that do nothing but compare and make one GL call (GL_DepthMask and so on) stay in C: gcc inlines
//! them into their callers, and a call into this library costs as much as all they do. The C also keeps the early
//! return of the functions here that run for every draw call. engine/xrs_glstate.h is the C side of the types.

mod arrays;
mod dds;
mod textype;
mod upload;
pub(crate) mod viewport;

pub use arrays::*;
pub use dds::*;
pub use textype::*;
pub use upload::*;
pub use viewport::*;
