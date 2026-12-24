// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_input.c (CL_SendMove, CL_NewFrameReceived) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Every frame the move so far goes to the head of the history, for prediction. If a packet is due it is sent, and the
//! next frame starts a new move; if not, the next frame overwrites it. So input never waits for a packet to be seen.

use super::*;
use crate::msg::write::c_int_f64;
use crate::netchan::channel::PROTOCOL_QUAKEWORLD;

/// buttons: chatting, or the game isn't in front
const BUTTON_CHAT: c_int = 512;
/// buttons: there is a cursor
const BUTTON_CURSOR: c_int = 1024;

/// The button bits of this frame
unsafe fn buttons(env: &Env) -> c_int {
    let mut bits = env.button_bits();
    if env.key_dest() != 0 || env.key_consoleactive() != 0 || !env.vid_activewindow() {
        bits |= BUTTON_CHAT;
    }
    if env.cl_prydoncursor().integer > 0 {
        bits |= BUTTON_CURSOR;
        // +button4 to 7 at the edges of the screen, where the server turns or zooms the view
        let [x, y, _] = (*env.client).cmd.cursor_screen;
        for (edge, bit) in [(x <= -1.0, 8), (x >= 1.0, 16), (y <= -1.0, 32), (y >= 1.0, 64)] {
            if edge {
                bits |= bit;
            }
        }
    }
    bits
}

/// Fills in cl.cmd: all but the movement, which CL_Input has set
unsafe fn build(env: &Env, netcon: *mut NetConn) {
    let cl = env.client;
    let bits = buttons(env);
    let previous = (*cl).movecmd[1].time;
    let viewangles = (*cl).viewangles;
    let cmd = &mut (*cl).cmd;
    cmd.time = (*cl).time;
    cmd.sequence = (*netcon).outgoing_unreliable_sequence;
    cmd.buttons = bits;
    cmd.impulse = *env.impulse;
    cmd.viewangles = viewangles;

    // the exact time, not whole milliseconds. Ridiculous values are 0.1, as in QuakeWorld
    cmd.frametime = boundd(0.0, cmd.time - previous, 0.255);
    if cmd.frametime > 0.25 {
        cmd.frametime = 0.1;
    }
    cmd.msec = c_int_f64((cmd.frametime * 1000.0).floor()) as u8;

    // DarkPlaces 6 and later
    let modern = matches!(env.protocol(), 1..=3);
    cmd.predicted = if env.protocol() == PROTOCOL_QUAKEWORLD { env.cl_nopred().integer == 0 } else { modern && env.cl_movement().integer != 0 };

    // the first two moves may have input left over from the last level
    if cmd.sequence <= 2 {
        cmd.forwardmove = 0.0;
        cmd.sidemove = 0.0;
        cmd.upmove = 0.0;
        cmd.impulse = 0;
        cmd.buttons = 0;
    }
    cmd.jump = cmd.buttons & 2 != 0;
    cmd.crouch = modern && cmd.buttons & 16 != 0; // +button5 of Nexuiz and Xonotic
}

/// Whether a packet should leave in this frame. Asking the connection comes last, as it puts the frame into the netgraph.
/// The second value is whether the time is right for the server.
unsafe fn due(env: &Env) -> Option<bool> {
    let cl = env.client;
    let cmd = &(*cl).cmd;
    // moves of 0 ms mess up physics, and servers drop predicted ones. (Whether time has passed is asked of the server's
    // clock, as syncing ours to it may be what made the move so short.)
    if cmd.msec == 0 && (*cl).mtime[0] > (*cl).mtime[1] && (env.protocol() == PROTOCOL_QUAKEWORLD || env.signon() == SIGNONS) {
        return None;
    }

    let ticrate = (*cl).movevars_ticrate;
    let mut interval = 1.0 / boundf(10.0, env.cl_netfps().value, 1000.0);
    if ticrate != 0.0 {
        interval = boundf(ticrate * 0.5, interval, ticrate);
    }

    // buttons and impulses don't wait for that
    let important = cmd.impulse != 0 || (env.cl_netimmediatebuttons().integer != 0 && cmd.buttons != (*cl).movecmd[1].buttons);

    // the frame just before the server's next one gives the lowest ping
    let lag = ((*cl).mtime[0] - cmd.time) as f32;
    let opportune = if ticrate == 0.0 || lag > ticrate || lag < 0.0 {
        false // unknown, lost packets, or loading
    } else {
        let frames_per_tic = (ticrate as f64 / (*cl).realframetime) as f32;
        lag < 0.999 * (*cl).realframetime as f32 * (if frames_per_tic <= 1.0 { 1.0 } else { frames_per_tic.sqrt() })
    };

    if !important && (*cl).timesincepacket < interval * 0.999 && (!opportune || (*cl).opt_inputs_since_update != 0) {
        return None;
    }
    if !xrs_clinput_can_send() && !important {
        return None;
    }
    Some(opportune)
}

/// CL_SendMove. True if the connection's reliable message has overflowed: the caller disconnects.
///
/// # Safety
/// `env` holds the addresses of the engine's globals.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_send_move(env: *const Env) -> bool {
    let env = &*env;
    let cl = env.client;
    let netcon = env.netcon();
    if netcon.is_null() {
        return false; // a demo
    }

    // no more moves while the server doesn't answer
    let queue = env.realtime() - ((*cl).last_received_message as f64) < env.cl_movement_nettimeout().value as f64;
    build(env, netcon);
    if queue {
        (*cl).movecmd[0] = (*cl).cmd;
    }

    (*cl).timesincepacket = ((*cl).timesincepacket as f64 + (*cl).realframetime) as f32;
    // (the C compares with 1/256, which is 0 in C)
    if (*cl).timesincepacket >= 0.0 {
        (*cl).movement_replay = true;
    }

    let Some(opportune) = due(env) else {
        return false;
    };
    if opportune {
        (*cl).opt_inputs_since_update = (*cl).opt_inputs_since_update.wrapping_add(1);
    }
    (*cl).timesincepacket = 0.0;

    prydon::update(env);
    packet::send(env, netcon);

    if queue {
        // a new slot for the next move
        let moves = &mut (*cl).movecmd;
        moves.copy_within(0..MAX_MOVES - 1, 1);
        moves[0].msec = 0;
        moves[0].frametime = 0.0;
    }
    env.clear_clicks();
    *env.impulse = 0;
    (*netcon).message.overflowed
}

/// CL_NewFrameReceived: remembers the number of an entity frame, to acknowledge it in the next packets
///
/// # Safety
/// `cl` is the client's state.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_new_frame_received(cl: *mut client_state_t, num: c_int) {
    let cl = &mut *cl;
    let i = cl.latestframenumsposition as usize % cl.latestframenums.len();
    cl.latestframenums[i] = num;
    cl.latestsendnums[i] = cl.cmd.sequence;
    cl.latestframenumsposition = (i as c_int + 1) % cl.latestframenums.len() as c_int;
}
