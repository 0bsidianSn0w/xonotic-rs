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
//! - [`visit`]: what is done with every entity the view sees
//! - [`surfaces`]: which surfaces of a model to draw
//! - [`view`]: viewport and vectors of a view, and the textures it is rendered to
//! - [`post`]: from the rendered scene to what is shown: bloom, motion blur, colors
//! - [`water`]: textures of water, mirrors, portals and cameras
//!
//! The engine's variables and functions they use are in constant records in gl_rmain.c ([`program::Env`],
//! [`env::Env`]), so passing them costs nothing, and the tests put their own in. engine/xrs_rmain2.h is the C side.
//! What stays in C are sequences of calls to other parts of the engine (R_RenderView, R_RenderScene, starting and
//! stopping the renderer), compiling shaders and loading skins.

pub mod decals;
pub mod env;
pub mod post;
pub mod program;
pub mod surfaces;
pub mod tables;
pub mod view;
pub mod visit;
pub mod water;
