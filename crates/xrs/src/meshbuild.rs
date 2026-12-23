// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/curves.c and engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Building and finishing triangle meshes (replaces engine/curves.c and the mesh building functions of
//! engine/model_shared.c). Every result is bit-exact with the C; which of several NaN encodings comes out of a
//! NaN operation is not defined by the C and may differ.

/// Quake 3 curved patches: how finely to divide them, the vertices and the triangles (render and collision)
pub mod curves;
/// checks and clean-up of triangle index lists
pub mod elements;
/// the last step of a dynamic mesh before it is drawn: bounds, surfaces sorted by texture, validation
pub mod finalize;
/// vertex normals and tangents
pub mod normals;
pub(crate) mod simd;
