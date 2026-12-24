// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_input.c (CL_ClientMovement_Replay, CL_RotateMoves) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Prediction: from the player as the server last sent it, all moves it hasn't answered yet are run again every frame.

use super::mover::Mover;
use super::*;
use crate::clents::angles;
use crate::matrix::Matrix4x4;

/// CL_ClientMovement_PlayerMove_Frame, which CSQC also calls (runstandardplayerphysics)
///
/// # Safety
/// `env` holds the addresses of the engine's globals, `s` is a valid state.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_playermove_frame(env: *const Env, s: *mut Mover) {
    (*s).frame(&*env);
}

/// CL_ClientMovement_Replay
///
/// # Safety
/// `env` holds the addresses of the engine's globals; the world and the player's entity exist.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_movement_replay(env: *const Env) {
    let env = &*env;
    let cl = env.client;
    (*cl).movement_velocity = (*cl).mvelocity[0];
    // nothing new since the last time
    if (*cl).movement_predicted && !(*cl).movement_replay {
        return;
    }
    if env.cl_movement_replay().integer == 0 {
        return;
    }

    let mut s = Mover::zeroed();
    s.origin = (*(*cl).entities.offset((*cl).playerentity as isize)).state_current.origin;
    s.velocity = (*cl).mvelocity[0];
    s.crouched = true; // the first move finds out

    // (a raw pointer: traces in between are the engine's code, which has its own view of cl)
    let moves = &raw mut (*cl).movecmd as *mut crate::sys::usercmd_t;
    let answered = env.servermovesequence();
    let mut waiting = 0.0f64; // milliseconds of moves on their way
    for i in 0..MAX_MOVES {
        if (*moves.add(i)).sequence > answered {
            waiting += (*moves.add(i)).msec as f64;
        }
    }
    (*cl).movement_predicted = waiting >= env.cl_movement_minping().value as f64
        && answered != 0
        && env.cl_movement().integer != 0
        && !env.demoplayback()
        && env.signon() == SIGNONS
        && (*cl).stats[0] > 0 // health
        && (*cl).intermission == 0;

    if (*cl).movement_predicted {
        // the newest is first: from the oldest unanswered one to it
        let mut n = 0;
        while n < MAX_MOVES && (*moves.add(n)).sequence > answered {
            n += 1;
        }
        for i in (0..n).rev() {
            s.cmd = *moves.add(i);
            if i < MAX_MOVES - 1 {
                s.cmd.canjump = (*moves.add(i + 1)).canjump;
            }
            s.frame(env);
            (*moves.add(i)).canjump = s.cmd.canjump;
        }
        s.update_status(cl);
    } else {
        s.cmd = *moves; // for crouching
    }

    if !env.demoplayback() {
        (*cl).movement_replay = false;
        (*cl).movement_origin = s.origin;
        (*cl).movement_velocity = s.velocity;
    }
    if (*cl).movement_predicted {
        (*cl).onground = s.onground;
    } else if s.onground {
        // cl_parse.c clears it for every packet; this hides a server's gaps in it
        (*cl).onground = true;
    }
}

/// CL_RotateMoves: turns the view of the unanswered moves (a warpzone was passed)
///
/// # Safety
/// `env` holds the addresses of the engine's globals, `m` is a valid matrix.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_rotate_moves(env: *const Env, m: *const Matrix4x4) {
    let env = &*env;
    let answered = env.servermovesequence();
    for c in &mut (*env.client).movecmd {
        if c.sequence > answered {
            let (forward, up) = angles::forward_up(&c.viewangles);
            c.viewangles = angles::from_vectors(&(*m).transform(&forward), &(*m).transform(&up));
        }
    }
}
