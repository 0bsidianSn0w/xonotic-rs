// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_input.c (CL_SendMove, QW_MSG_WriteDeltaUsercmd) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The packet with the player's moves. Its size and layout differ between protocols:
//! Quake 16 bytes, DarkPlaces 1 to 5 19 to 25 bytes, 6 to 8 up to three moves of 52 or 56 bytes, QuakeWorld three moves
//! as differences. Then come the acknowledgements of entity frames and downloads.

use super::*;
use crate::cltrace::c_int as to_int;
use crate::msg::buffer::put;
use crate::msg::crc::xrs_com_block_sequence_crc_byte_qw;
use crate::msg::write::{q_rint, short};
use crate::netchan::channel::{LOSTPACKET, NETGRAPH_PACKETS, PROTOCOL_QUAKEWORLD};
use crate::sys::usercmd_t;
use core::mem::MaybeUninit;

// protocolversion_t
const DARKPLACES8: Protocol = 1;
const DARKPLACES6: Protocol = 3;
const DARKPLACES5: Protocol = 4;
const DARKPLACES4: Protocol = 5;
const DARKPLACES3: Protocol = 6;
const DARKPLACES2: Protocol = 7;
const DARKPLACES1: Protocol = 8;
const QUAKEDP: Protocol = 9;
const NEHAHRABJP3: Protocol = 15;

const CLC_MOVE: u8 = 3;
const CLC_ACKFRAME: u8 = 50;
const CLC_ACKDOWNLOADDATA: u8 = 51;
const QW_CLC_MOVE: u8 = 3;
const QW_CLC_DELTA: u8 = 5;

/// QW_UPDATE_BACKUP
const QW_BACKUP: u32 = 64;
/// ca_connected
const CONNECTED: c_int = 3;

/// The message being written. 1024 bytes are more than any of them can have, so writing never fails.
struct Writer(sizebuf_t);

impl Writer {
    unsafe fn byte(&mut self, v: c_int) {
        put(&mut self.0, [v as u8]);
    }
    unsafe fn short(&mut self, v: c_int) {
        short(&mut self.0, v);
    }
    unsafe fn long(&mut self, v: c_int) {
        put(&mut self.0, v.to_le_bytes());
    }
    unsafe fn float(&mut self, v: f32) {
        put(&mut self.0, v.to_le_bytes());
    }
    unsafe fn floats(&mut self, v: &Vec3) {
        for &f in v {
            self.float(f);
        }
    }
    /// MSG_WriteAngle8i
    unsafe fn angle8(&mut self, v: f32) {
        self.byte(q_rint(v as f64 * (256.0 / 360.0)));
    }
    /// MSG_WriteAngle16i
    unsafe fn angle16(&mut self, v: f32) {
        self.short(q_rint(v as f64 * (65536.0 / 360.0)));
    }
    /// MSG_WriteCoord16i of the three directions of a move
    unsafe fn movement(&mut self, cmd: &usercmd_t) {
        for v in [cmd.forwardmove, cmd.sidemove, cmd.upmove] {
            self.short(q_rint(v as f64));
        }
    }

    /// QW_MSG_WriteDeltaUsercmd: what changed from one move to the next
    unsafe fn delta(&mut self, from: &usercmd_t, to: &usercmd_t) {
        const ANGLES: [c_int; 3] = [1 << 0, 1 << 7, 1 << 1];
        const MOVES: [c_int; 3] = [1 << 2, 1 << 3, 1 << 4];
        const BUTTONS: c_int = 1 << 5;
        const IMPULSE: c_int = 1 << 6;
        let moves = |c: &usercmd_t| [c.forwardmove, c.sidemove, c.upmove];
        let (old, new) = (moves(from), moves(to));
        let mut bits = 0;
        for i in 0..3 {
            if to.viewangles[i] != from.viewangles[i] {
                bits |= ANGLES[i];
            }
            if new[i] != old[i] {
                bits |= MOVES[i];
            }
        }
        if to.buttons != from.buttons {
            bits |= BUTTONS;
        }
        if to.impulse != from.impulse {
            bits |= IMPULSE;
        }

        self.byte(bits);
        for i in 0..3 {
            if bits & ANGLES[i] != 0 {
                self.angle16(to.viewangles[i]);
            }
        }
        for i in 0..3 {
            if bits & MOVES[i] != 0 {
                self.short(to_int(new[i])); // cut off, not rounded
            }
        }
        if bits & BUTTONS != 0 {
            self.byte(to.buttons);
        }
        if bits & IMPULSE != 0 {
            self.byte(to.impulse);
        }
        self.byte(to.msec as c_int);
    }

    unsafe fn quakeworld(&mut self, env: &Env, netcon: *const NetConn) {
        let cl = env.client;
        self.byte(QW_CLC_MOVE as c_int);
        let checksum = self.0.cursize as usize;
        self.byte(0);
        let lost = (*netcon).incoming_netgraph.iter().filter(|p| p.unreliablebytes == LOSTPACKET).count();
        self.byte((lost * 100 / NETGRAPH_PACKETS) as c_int);
        // the last three moves
        // SAFETY: numbers and bools
        let none: usercmd_t = core::mem::zeroed();
        let moves = &(*cl).movecmd;
        self.delta(&none, &moves[2]);
        self.delta(&moves[2], &moves[1]);
        self.delta(&moves[1], &(*cl).cmd);
        let sequence = (*netcon).outgoing_unreliable_sequence;
        let rest = self.0.data.add(checksum + 1);
        *self.0.data.add(checksum) = xrs_com_block_sequence_crc_byte_qw(rest, self.0.cursize - checksum as c_int - 1, sequence as c_int);

        // which entity frame the server may send differences to: none if ours are too old
        if sequence.wrapping_sub((*cl).qw_validsequence) >= QW_BACKUP - 1 {
            (*cl).qw_validsequence = 0;
        }
        let valid = (*cl).qw_validsequence;
        let slot = &mut (*cl).qw_deltasequence[(sequence % QW_BACKUP) as usize];
        if valid != 0 && env.cl_nodelta().integer == 0 && env.state() == CONNECTED && !env.demorecording() {
            *slot = valid;
            self.byte(QW_CLC_DELTA as c_int);
            self.byte(valid as c_int);
        } else {
            *slot = u32::MAX;
        }
    }

    /// Quake and DarkPlaces 1 to 5: one move, that of this frame
    unsafe fn single(&mut self, cmd: &usercmd_t, angle: unsafe fn(&mut Self, f32)) {
        self.byte(CLC_MOVE as c_int);
        self.float(cmd.time as f32);
        for v in cmd.viewangles {
            angle(self, v);
        }
        self.movement(cmd);
        self.byte(cmd.buttons);
        self.byte(cmd.impulse);
    }

    /// DarkPlaces 6 to 8: the latest moves, oldest first, so that a lost packet costs nothing if the next one arrives
    unsafe fn repeated(&mut self, env: &Env) {
        let cl = &*env.client;
        // without prediction the server ignores old ones
        let count = if cl.cmd.predicted { env.repeat() } else { 1 };
        for cmd in cl.movecmd[..count as usize].iter().rev() {
            if cmd.sequence != 0 && cmd.sequence < env.servermovesequence() {
                continue; // it has that one
            }
            self.byte(CLC_MOVE as c_int);
            if env.protocol() != DARKPLACES6 {
                self.long(if cmd.predicted { cmd.sequence as c_int } else { 0 });
            }
            self.float(cmd.time as f32);
            for v in cmd.viewangles {
                self.angle16(v);
            }
            self.movement(cmd);
            self.long(cmd.buttons);
            self.byte(cmd.impulse);
            self.short(to_int(cmd.cursor_screen[0] * 32767.0));
            self.short(to_int(cmd.cursor_screen[1] * 32767.0));
            self.floats(&cmd.cursor_start);
            self.floats(&cmd.cursor_impact);
            self.short(cmd.cursor_entitynumber);
        }
    }

    unsafe fn moves(&mut self, env: &Env, netcon: *const NetConn) {
        let cmd = &(*env.client).cmd;
        match env.protocol() {
            PROTOCOL_QUAKEWORLD => self.quakeworld(env, netcon),
            QUAKEDP..=NEHAHRABJP3 => self.single(cmd, if env.proquake_servermod() == 1 { Self::angle16 } else { Self::angle8 }),
            DARKPLACES3..=DARKPLACES2 => self.single(cmd, Self::float),
            DARKPLACES1 | DARKPLACES5..=DARKPLACES4 => {
                self.single(cmd, Self::angle16);
                // the C has no break here, so these servers get the move a second time in the newer format
                self.repeated(env);
            }
            DARKPLACES8..=DARKPLACES6 => self.repeated(env),
            _ => {}
        }
    }

    /// The entity frames received since the last packets, again as often as moves are repeated
    unsafe fn ack_frames(&mut self, env: &Env) {
        let cl = &*env.client;
        let repeat = env.repeat() as u32;
        let oldest = if cl.cmd.sequence > repeat { cl.cmd.sequence - repeat } else { 1 };
        let n = cl.latestframenums.len();
        for i in 0..n {
            let j = (cl.latestframenumsposition as usize + i) % n;
            if cl.latestsendnums[j] >= oldest {
                if env.developer_networkentities().integer >= 10 {
                    xrs_clinput_ack_sent(cl.latestframenums[j]);
                }
                self.byte(CLC_ACKFRAME as c_int);
                self.long(cl.latestframenums[j]);
            }
        }
    }

    unsafe fn ack_downloads(&mut self, env: &Env) {
        for ack in &mut *env.downloadack {
            if ack.start == 0 && ack.size == 0 {
                break;
            }
            self.byte(CLC_ACKDOWNLOADDATA as c_int);
            self.long(ack.start);
            self.short(ack.size);
            *ack = DownloadAck { start: 0, size: 0 };
        }
    }
}

impl Env {
    /// how many of the latest moves a packet has: cl_netrepeatinput + 1, from 1 to 3
    fn repeat(&self) -> c_int {
        self.cl_netrepeatinput().integer.saturating_add(1).clamp(1, 3)
    }
}

/// Writes the packet and gives it to the connection, which adds what it has to send reliably.
///
/// # Safety
/// The engine's globals behind `env`, `netcon` is the connection to the server.
pub(super) unsafe fn send(env: &Env, netcon: *mut NetConn) {
    let mut data = MaybeUninit::<[u8; 1024]>::uninit();
    // SAFETY: numbers, bools and a pointer
    let mut msg = Writer(core::mem::zeroed());
    msg.0.data = data.as_mut_ptr() as *mut u8;
    msg.0.maxsize = 1024;

    if env.protocol() == PROTOCOL_QUAKEWORLD || env.signon() == SIGNONS {
        msg.moves(env, netcon);
    }
    if env.protocol() != PROTOCOL_QUAKEWORLD && msg.0.cursize != 0 {
        msg.ack_frames(env);
    }
    msg.ack_downloads(env);

    if msg.0.cursize != 0 || (*netcon).message.cursize != 0 {
        // the rate limit never holds back moves
        let rate = env.cl_rate().integer.max(20 * (msg.0.cursize + 40));
        xrs_clinput_send(&mut msg.0, rate);
    }
}
