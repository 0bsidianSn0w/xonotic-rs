// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Rudolf Polzer (divVerent), Wolfgang Bumiller (Blub\0) and Ashley Rose Hale (LadyHavoc)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/ft2.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! TrueType and other FreeType fonts (engine/ft2.c): which size of a font a text gets, which map (a texture with 256
//! glyphs) has a character, rendering the maps with outline and blur, kerning, loading with fallback fonts.
//!
//! The FreeType library is loaded by the C, which hands over its functions (types::FreeType). The cvars, the library
//! handle and the memory pool stay in ft2.c too.
//!
//! What is faster than the C: characters outside the first 256 and their kerning are remembered in small tables instead
//! of walking lists of 12 KB maps or asking FreeType (lookup.rs, kerning.rs); the default kerning table asks once per
//! different glyph pair; outline and blur work on rows of 16-bit numbers which the compiler vectorises
//! (postprocess.rs).

/// the font files in memory, shared between fonts
mod files;
/// one glyph: from FreeType's bitmap to pixels and metrics
mod glyph;
/// maps that grow glyph by glyph, for scripts with very many characters
mod incmap;
/// kerning of character pairs
pub mod kerning;
/// loading and unloading fonts and their sizes
pub mod load;
/// which map has a character
pub mod lookup;
/// outline, shadow offset and blur
pub mod postprocess;
/// rendering a map
mod render;
/// font sizes
pub mod size;
/// the structs shared with ft2.c, and FreeType's
pub mod types;
