// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_user.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Movement commands: reading them, running them (at once if the client predicts its movement, or later with the
//! server's physics), and giving them to the QuakeC

use super::edict::{global, prog, Ed};
use super::engine::*;
use super::num::*;
use super::types::NETGRAPH_PACKETS;
use super::*;
use crate::netchan::channel::LOSTPACKET;
use crate::sys::usercmd_t;

/// CL_MAX_USERCMDS
const MAX_MOVES: c_int = 128;

/// The C says after each part if the message has ended too early. `line` is that of sv_user.c.
unsafe fn check(msg: In, line: c_int) {
    if msg.bad() {
        badread(line);
    }
}
#[cold]
pub(super) unsafe fn badread(line: c_int) {
    Con_Printf(c"SV_ReadClientMessage: badread at %s:%i\n".as_ptr(), c"sv_user.c".as_ptr(), line);
}

/// What a protocol has in clc_move
struct Format {
    protocol: c_int,
}
impl Format {
    /// from DP7 on
    fn sequence(&self) -> bool {
        !(is_netquake(self.protocol) || matches!(self.protocol, PROTOCOL_DARKPLACES6..=PROTOCOL_DARKPLACES1))
    }
    /// from DP6 on: 32 buttons and the cursor
    fn cursor(&self) -> bool {
        !(is_netquake(self.protocol) || matches!(self.protocol, PROTOCOL_DARKPLACES5..=PROTOCOL_DARKPLACES1))
    }
    unsafe fn angle(&self, msg: In) -> f32 {
        match self.protocol {
            p if is_netquake(p) => msg.angle8(),
            PROTOCOL_DARKPLACES3 | PROTOCOL_DARKPLACES2 => msg.float(),
            _ => msg.angle16(),
        }
    }
}

/// clc_move, without what depends on the client
unsafe fn parse(msg: In) -> usercmd_t {
    let format = Format { protocol: sv.protocol };
    let mut cmd: usercmd_t = core::mem::zeroed();
    check(msg, 652);
    if format.sequence() {
        cmd.sequence = msg.long() as u32;
    }
    cmd.time = msg.float() as f64;
    check(msg, 658);
    cmd.receivetime = sv.time as f32;
    // not from the future
    cmd.time = mind(cmd.time, sv.time + sv.frametime);
    for angle in &mut cmd.viewangles {
        *angle = format.angle(msg);
    }
    check(msg, 680);
    cmd.forwardmove = msg.short() as f32;
    cmd.sidemove = msg.short() as f32;
    cmd.upmove = msg.short() as f32;
    check(msg, 686);
    cmd.buttons = if format.cursor() { msg.long() } else { msg.byte() };
    check(msg, 695);
    cmd.impulse = msg.byte();
    check(msg, 699);

    if format.cursor() {
        cmd.cursor_screen[0] = msg.short() as f32 * (1.0 / 32767.0);
        cmd.cursor_screen[1] = msg.short() as f32 * (1.0 / 32767.0);
        for v in &mut cmd.cursor_start {
            *v = msg.float();
        }
        for v in &mut cmd.cursor_impact {
            *v = msg.float();
        }
        let mut number = msg.short() as u16 as c_int;
        if number >= (*prog()).max_edicts {
            Con_DPrintf(c"SV_ReadClientMessage: client send bad cursor_entitynumber\n".as_ptr());
            number = 0;
        }
        // an entity that is gone by now is as good as the world
        cmd.cursor_entitynumber = if Ed::of(number).free() { 0 } else { number };
        check(msg, 723);
    }
    cmd
}

/// Notes in movement_count which moves have arrived: how often, or -1 for a lost one
unsafe fn count_move(sequence: u32) {
    let client = &mut *host();
    let slot = |sequence: u32| sequence as usize % NETGRAPH_PACKETS;
    // (not while a map starts, that would look like many lost)
    if sequence == 0 || !client.begun {
        client.movement_highestsequence_seen = 0;
        client.movement_count = [0; NETGRAPH_PACKETS];
        return;
    }
    let highest = client.movement_highestsequence_seen;
    if sequence > highest {
        if highest != 0 {
            let lost = sequence - highest - 1;
            if (lost as usize) < NETGRAPH_PACKETS {
                for i in 0..lost {
                    client.movement_count[slot(highest + 1 + i)] = -1;
                }
            } else {
                client.movement_count = [-1; NETGRAPH_PACKETS];
            }
        }
        client.movement_count[slot(sequence)] = 1;
        client.movement_highestsequence_seen = sequence;
    } else {
        let count = &mut client.movement_count[slot(sequence)];
        if *count >= 0 {
            *count = count.wrapping_add(1);
        }
    }
}

/// SV_ReadClientMove: adds the move to sv_readmoves
pub(super) unsafe fn read(msg: In) {
    let mut cmd = parse(msg);
    // buttons of a move that no physics have used yet are not lost
    let last = &raw const (*host()).cmd;
    if !(*last).applied {
        if cmd.impulse == 0 {
            cmd.impulse = (*last).impulse;
        }
        cmd.buttons |= (*last).buttons;
    }
    // the moves run when the whole message is read, as old ones are repeated in it
    if sv_numreadmoves < MAX_MOVES {
        sv_readmoves[sv_numreadmoves as usize] = cmd;
        sv_numreadmoves += 1;
    }
    count_move(cmd.sequence);
}

/// Is the client allowed to predict its movement, given its newest move?
unsafe fn prediction_allowed(newest: &usercmd_t) -> bool {
    let client = host();
    let ent = (*client).edict;
    if newest.sequence == 0 || sv_clmovement_enable.integer == 0 || !(sv_clmovement_inputtimeout.value > 0.0) || !((*client).clmovement_disabletimeout <= realtime()) {
        return false;
    }
    let disabled = *ent.disableclientprediction();
    disabled == -1.0 || (*ent.movetype() == MOVETYPE_WALK && disabled == 0.0)
}

/// SV_ExecuteClientMoves: what to do with the moves of a message
pub(super) unsafe fn execute() {
    if sv_numreadmoves < 1 || !(*host()).begun {
        return;
    }
    let newest = &raw mut sv_readmoves[sv_numreadmoves as usize - 1];
    // clients with a short way don't need prediction
    let delay = maxd((*newest).receivetime as f64 - (*newest).time, 0.0);
    if (delay * 1000.0).ceil() < sv_clmovement_minping.integer as f64 {
        (*host()).clmovement_disabletimeout = realtime() + sv_clmovement_minping_disabletime.value as f64 / 1000.0;
    }
    if prediction_allowed(&*newest) {
        run_all();
    } else {
        keep_newest(newest);
    }
}

/// Runs the physics for each move, in order
unsafe fn run_all() {
    let mut i = 0;
    while i < sv_numreadmoves {
        let cmd = &raw mut sv_readmoves[i as usize];
        // Not the old ones, but always the newest: after a change of the map the client's numbers start again.
        if (*host()).movesequence < (*cmd).sequence || i == sv_numreadmoves - 1 {
            run(cmd);
        }
        i += 1;
    }
}

unsafe fn run(cmd: *mut usercmd_t) {
    let client = host();
    // neither slower nor back in time
    (*cmd).time = maxd(boundd(sv.time - 1.0, (*cmd).time, sv.time), (*client).cmd.time);
    let timeout = sv_clmovement_inputtimeout.value as f64;
    let limit = if sys_ticrate.value > 0.0 && sv.frametime > 0.0 { sv.frametime * (timeout / sv.frametime).ceil() } else { timeout };
    let frametime = mind((*cmd).time - (*client).cmd.time, mind(0.1, limit));

    // Such a short one is used to gain speed by rounding errors, or came too late. It counts as lost.
    if frametime < 0.0005 {
        if (*client).movesequence != 0 && (*cmd).sequence > (*client).movesequence {
            (*client).movement_count[(*cmd).sequence as usize % NETGRAPH_PACKETS] = -1;
        }
        return;
    }

    (*client).cmd = *cmd;
    (*client).movesequence = (*cmd).sequence;
    let oldglobal = *global::frametime() as f64;
    let oldframetime = sv.frametime;
    (*client).ping = ((*client).cmd.receivetime as f64 - (*client).cmd.time) as f32;
    let set = |t: f64| {
        sv.frametime = t;
        *global::frametime() = t as f32;
    };
    set(frametime);
    // in two halves if it is long, as the client's prediction does
    if sv.frametime > 0.05 {
        set(frametime * 0.5);
        SV_Physics_ClientMove();
    }
    SV_Physics_ClientMove();
    set(oldframetime);
    *global::frametime() = oldglobal as f32;
    (*host()).clmovement_inputtimeout = mind(0.1, sv_clmovement_inputtimeout.value as f64) as f32;
}

/// Without prediction the server's physics use the newest move, with the buttons of those before.
unsafe fn keep_newest(newest: *mut usercmd_t) {
    let client = host();
    for i in 0..sv_numreadmoves as usize - 1 {
        let cmd = sv_readmoves[i];
        if (*client).cmd.time < cmd.time {
            (*newest).buttons |= cmd.buttons;
            if cmd.impulse != 0 {
                (*newest).impulse = cmd.impulse;
            }
        }
    }
    (*client).cmd = *newest;
    // the physics run until now, so no predicted move may start earlier: with prediction on and off in turns a client
    // would move twice
    (*client).cmd.time = maxd((*client).cmd.time, sv.time);
    (*client).movesequence = 0;
    (*client).clmovement_inputtimeout = 0.0;
    (*client).ping = ((*client).cmd.receivetime as f64 - (*newest).time) as f32;
}

/// SV_ApplyClientMove: stores the last move in the entity's fields. Before every physics run, as Quake's QuakeC clears
/// the jump button.
pub(super) unsafe fn apply() {
    let client = host();
    let cmd = &mut (*client).cmd;
    if cmd.receivetime == 0.0 {
        return;
    }
    cmd.applied = true;
    let ent = (*client).edict;
    let bit = |n: u32| (cmd.buttons >> n & 1) as f32;
    *ent.button0() = bit(0);
    *ent.button2() = bit(1);
    *ent.button3() = bit(2);
    *ent.button4() = bit(3);
    *ent.button5() = bit(4);
    *ent.button6() = bit(5);
    *ent.button7() = bit(6);
    *ent.button8() = bit(7);
    *ent.buttonuse() = bit(8);
    *ent.buttonchat() = bit(9);
    *ent.cursor_active() = bit(10);
    *ent.button9() = bit(11);
    *ent.button10() = bit(12);
    *ent.button11() = bit(13);
    *ent.button12() = bit(14);
    *ent.button13() = bit(15);
    *ent.button14() = bit(16);
    *ent.button15() = bit(17);
    *ent.button16() = bit(18);
    // once
    if cmd.impulse != 0 {
        *ent.impulse() = cmd.impulse as f32;
    }
    cmd.impulse = 0;

    let (mut packetloss, mut movementloss) = (0, 0);
    let connection = (*client).netconnection;
    if !connection.is_null() {
        // (sums of 32 bits are what SSE2 adds fastest)
        packetloss = (*connection).incoming_netgraph.iter().map(|p| (p.unreliablebytes == LOSTPACKET) as c_int).sum::<c_int>();
        movementloss = (*client).movement_count.iter().map(|&c| (c < 0) as c_int).sum::<c_int>();
    }

    *ent.v_angle() = cmd.viewangles;
    *ent.movement() = [cmd.forwardmove, cmd.sidemove, cmd.upmove];
    *ent.cursor_screen() = cmd.cursor_screen;
    *ent.cursor_trace_start() = cmd.cursor_start;
    *ent.cursor_trace_endpos() = cmd.cursor_impact;
    *ent.cursor_trace_ent() = Ed::of(cmd.cursor_entitynumber).num();
    *ent.ping() = ((*client).ping as f64 * 1000.0) as f32;
    *ent.ping_packetloss() = packetloss as f32 / NETGRAPH_PACKETS as f32;
    *ent.ping_movementloss() = movementloss as f32 / NETGRAPH_PACKETS as f32;
}

/// SV_ApplyClientMove
///
/// # Safety
/// host_client is a client with an entity.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_applymove() {
    apply();
}
