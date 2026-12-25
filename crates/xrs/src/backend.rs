// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_backend.c, engine/gl_textures.c and engine/gl_draw.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The OpenGL backend: every call to OpenGL that sets state, draws, or handles buffers, framebuffers, shaders and
//! textures.
//!
//! - `gl`: the functions and constants of OpenGL, and what this needs of the engine
//! - `state`: blending, depth, culling, scissor, viewport, clearing
//! - `buffers`: buffer objects
//! - `draw`: the draw call
//! - `targets`: framebuffers, reading and copying pixels, video capture
//! - `shader`: compiling programs
//! - `latency`: limits how far the GPU may be behind
//! - `pool`: texture pools, and what is done to all textures at once
//! - `textures`: creating, uploading and updating textures
//! - `ddsfile`: textures from and to DDS files
//!
//! The state itself is `glstate::GlState` (gl_state in gl_backend.c). glstate/ has the vertex arrays, the texture
//! bindings, viewport matrices, and all that is done to pixels before an upload. engine/xrs_glstate.h is the C side.

mod buffers;
mod ddsfile;
mod draw;
pub(crate) mod gl;
mod latency;
mod pool;
mod shader;
mod state;
mod targets;
mod textures;

#[cfg(feature = "difftest")]
pub use gl::GL_FUNCTION_NAMES;
pub use gl::{GlEnv, GlFunctions};
pub use pool::{TexEnv, Textures};
pub use state::Raster;
