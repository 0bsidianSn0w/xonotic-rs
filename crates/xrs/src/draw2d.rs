// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), David Knapp (Cloudwalk)
// and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_draw.c and engine/sbar.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! 2D drawing: pictures by name, the shapes made of them, font settings, and the classic HUD (engine/gl_draw.c and
//! engine/sbar.c). Text itself is in text.rs. OpenGL, loading files and the cvars stay in C.
//!
//! Everything drawn here ends up in the UI mesh, in the same order and with the same bits as the C. What is faster:
//! a picture that was drawn before is found again by one comparison, both by its name and in the mesh's texture list
//! (the C walks that list, a kilobyte per entry, for each rectangle), and a rectangle's four vertices are added in one
//! go.

/// widths files and the arguments of loadfont
pub mod font;
/// the table of fonts and loading them (LoadFont, FindFont, the loadfont command)
pub mod fonts;
/// the info lines of cl_showfps and its relatives
pub mod info;
/// rectangles in the UI mesh
pub mod mesh;
/// numbers, inventory, face and scores of the classic HUD
pub mod hud;
/// the table of pictures (Draw_CachePic, Draw_NewPic, Draw_FreePic, Draw_Frame, ...)
pub mod pics;
/// scoreboard order and scoreboard drawing
pub mod scores;
/// DrawQ_Pic and its relatives
pub mod shapes;
