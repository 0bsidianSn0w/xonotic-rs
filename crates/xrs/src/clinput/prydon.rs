// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_input.c (CL_UpdatePrydonCursor) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The pointer of games that are played with one: from its place on the screen (-1 to 1) to what it points at.

use super::*;
use crate::matrix::Matrix4x4;

/// CL_UpdatePrydonCursor. Runs for every packet, as the protocol always has the cursor in it.
///
/// # Safety
/// The engine's globals behind `env`.
pub(super) unsafe fn update(env: &Env) {
    let cl = env.client;
    let cmd = &mut (*cl).cmd;
    if env.cl_prydoncursor().integer <= 0 {
        cmd.cursor_screen = [0.0; 3];
    }
    cmd.cursor_screen[0] = boundf(-1.0, cmd.cursor_screen[0], 1.0);
    cmd.cursor_screen[1] = boundf(-1.0, cmd.cursor_screen[1], 1.0);
    cmd.cursor_screen[2] = 1.0;

    let view = &*(env.view_matrix as *const Matrix4x4);
    cmd.cursor_start = view.origin();
    // far along the direction through that place
    let flip = if env.v_flipped().integer != 0 { -1.0f32 } else { 1.0 };
    let direction = [
        cmd.cursor_screen[2] * 1000000.0,
        flip * cmd.cursor_screen[0] * -env.frustum_x() * 1000000.0,
        cmd.cursor_screen[1] * -env.frustum_y() * 1000000.0,
    ];
    cmd.cursor_end = view.transform(&direction);
    if env.cl_prydoncursor_notrace().integer != 0 {
        cmd.cursor_fraction = 1.0;
        cmd.cursor_impact = cmd.cursor_end;
        cmd.cursor_normal = [0.0; 3];
        cmd.cursor_entitynumber = 0;
    } else {
        // CL_SelectTraceLine into the same fields
        xrs_clinput_trace_cursor();
    }
}
