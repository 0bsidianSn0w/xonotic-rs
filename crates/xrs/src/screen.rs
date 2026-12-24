// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Dale Weiler, Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_sprites.c, engine/r_sky.c, engine/r_explosion.c, engine/view.c, engine/cl_screen.c, engine/cap_avi.c and engine/cap_ogg.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What is drawn around the world and over it: sprites, explosion shells, the sky, the isometric camera, the size of
//! the view, the loading screen, centered messages, the network graph, and the pixels of screenshots and videos.
//! The status bar is in `draw2d`, the view and its flashes in `clmain`. Calls into OpenGL and the renderer, the
//! cvars and commands stay in C.
//!
//! Same results bit for bit. What is faster: sides of the sky box that are off the screen are not drawn, the network
//! graph skips what it doesn't show, screenshots correct their gamma with a table, and videos are converted 8 or 16
//! pixels at a time.

/// gamma of screenshots, tables and color conversion of videos
pub mod capture;
/// shells of explosions
pub mod explosion;
/// each frame's view size, render quality and changing colors
pub mod frame;
/// centered messages and the loading screen
pub mod message;
/// net_graph
pub mod netgraph;
/// the sky box and the sky sphere
pub mod sky;
/// where sprites are and which way they face
pub mod sprite;
/// v_isometric
pub mod isometric;

/// the C's `a > b ? a : b`: b if either is NaN
#[inline(always)]
fn max<T: PartialOrd>(a: T, b: T) -> T {
    if a > b {
        a
    } else {
        b
    }
}

/// the C's `a < b ? a : b`: b if either is NaN
#[inline(always)]
fn min<T: PartialOrd>(a: T, b: T) -> T {
    if a < b {
        a
    } else {
        b
    }
}

/// the C's `bound(lo, v, hi)`: lo if v is NaN
#[inline(always)]
fn bound<T: PartialOrd>(lo: T, v: T, hi: T) -> T {
    if v >= lo {
        min(v, hi)
    } else {
        lo
    }
}
