// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/netconn.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Receiving: checks the sequence numbers, acknowledges and collects reliable fragments, sends the next fragment when
//! the last one is acknowledged, and puts a complete message into cl_message or sv_message.

use super::channel::*;
use super::engine::*;
use core::ffi::{c_int, c_uint, c_void};
use core::mem::MaybeUninit;

/// the packet did nothing
const IGNORED: c_int = 0;
/// it was part of the connection
const USED: c_int = 1;
/// there is a message to parse
const MESSAGE: c_int = 2;

/// (count, sequence) of the packet header
fn header(data: &[u8]) -> ([u8; 4], [u8; 4]) {
    let h: [u8; 8] = data[..8].try_into().unwrap();
    ([h[0], h[1], h[2], h[3]], [h[4], h[5], h[6], h[7]])
}

impl NetConn {
    /// Records `lost` missing packets (the graph only has room for the last 256) and the one that arrived.
    fn graph_received(&mut self, lost: u32, bytes: c_int, env: &Env) {
        let cleartime = self.incoming_cleartime;
        for _ in 0..lost.min(NETGRAPH_PACKETS as u32) {
            self.next_received().set(env.realtime(), cleartime, LOSTPACKET);
        }
        self.next_received().set(env.realtime(), cleartime, bytes + OVERHEAD);
        self.count_received(bytes, env);
    }

    fn next_received(&mut self) -> &mut GraphItem {
        self.incoming_packetcounter = (self.incoming_packetcounter + 1) % NETGRAPH_PACKETS as c_int;
        self.received()
    }

    fn received(&mut self) -> &mut GraphItem {
        &mut self.incoming_netgraph[self.incoming_packetcounter as usize]
    }

    fn count_received(&mut self, bytes: c_int, env: &Env) {
        env.update_cleartime(&mut self.incoming_cleartime, env.cl_rate(), env.cl_rate_burstsize(), bytes + OVERHEAD);
    }

    fn alive(&mut self, newtimeout: f64, env: &Env) {
        self.last_message_time = env.realtime();
        self.timeout = env.realtime() + newtimeout;
    }

    unsafe fn deliver(&self, data: &[u8], env: &Env) -> c_int {
        let buf = if core::ptr::eq(self, env.client()) { env.cl_message } else { env.sv_message };
        SZ_Clear(buf);
        SZ_Write(buf, data.as_ptr(), data.len() as c_int);
        MSG_BeginReading(buf);
        MESSAGE
    }

    unsafe fn receive_quakeworld(&mut self, data: &[u8], newtimeout: f64, env: &Env) -> c_int {
        let is_client = core::ptr::eq(self, env.client());
        let (sequence, ack) = header(data);
        let (sequence, ack) = (u32::from_le_bytes(sequence), u32::from_le_bytes(ack));
        let mut rest = &data[8..];
        if !is_client {
            // the client's qport
            if rest.len() < 2 {
                return IGNORED;
            }
            rest = &rest[2..];
        }

        self.packets_received = self.packets_received.wrapping_add(1);
        let (reliable, sequence) = (sequence >> 31 != 0, sequence & 0x7fffffff);
        let (reliable_ack, ack) = (ack >> 31 != 0, ack & 0x7fffffff);
        if sequence <= self.qw.incoming_sequence {
            return IGNORED;
        }
        let lost = sequence - (self.qw.incoming_sequence + 1);
        self.dropped_datagrams = self.dropped_datagrams.wrapping_add(lost as c_int);
        self.graph_received(lost, data.len() as c_int, env);
        if env.net_test() != 0 && self.cleartime < env.realtime() {
            self.cleartime = env.realtime();
        }

        if reliable_ack == self.qw.reliable_sequence {
            // the reliable message arrived: there can be another
            self.send_message_length = 0;
            self.reliable_messages_received = self.reliable_messages_received.wrapping_add(1);
        }
        self.qw.incoming_sequence = sequence;
        if is_client {
            *env.qw_incoming_sequence = sequence;
        }
        self.qw.incoming_acknowledged = ack;
        self.qw.incoming_reliable_acknowledged = reliable_ack;
        self.qw.incoming_reliable_sequence ^= reliable;
        self.alive(newtimeout, env);
        self.unreliable_messages_received = self.unreliable_messages_received.wrapping_add(1);
        self.deliver(rest, env)
    }

    /// `bytes`: length of the packet before decryption
    unsafe fn receive_netquake(&mut self, data: &[u8], bytes: c_int, newtimeout: f64, env: &Env) -> c_int {
        if data.len() < HEADER {
            return IGNORED;
        }
        let (flags, sequence) = header(data);
        let (flags, sequence) = (u32::from_be_bytes(flags), u32::from_be_bytes(sequence));
        // control packets have been handled
        if flags & FLAG_CTL != 0 || (flags & 0xffff) as usize != data.len() {
            return IGNORED;
        }
        self.packets_received = self.packets_received.wrapping_add(1);
        let data = &data[HEADER..];
        if flags & FLAG_UNRELIABLE != 0 {
            if sequence >= self.nq.unreliable_receive_sequence {
                let lost = sequence - self.nq.unreliable_receive_sequence;
                self.dropped_datagrams = self.dropped_datagrams.wrapping_add(lost as c_int);
                self.graph_received(lost, bytes, env);
                self.nq.unreliable_receive_sequence = sequence.wrapping_add(1);
                self.alive(newtimeout, env);
                self.unreliable_messages_received = self.unreliable_messages_received.wrapping_add(1);
                if !data.is_empty() {
                    return self.deliver(data, env);
                }
            }
            USED
        } else if flags & FLAG_ACK != 0 {
            self.received().ackbytes += bytes + OVERHEAD;
            self.count_received(bytes, env);
            self.acknowledged(sequence, newtimeout, env);
            USED
        } else if flags & FLAG_DATA != 0 {
            self.received().reliablebytes += bytes + OVERHEAD;
            self.count_received(bytes, env);
            self.outgoing_netgraph[self.outgoing_packetcounter as usize].ackbytes += HEADER as c_int + OVERHEAD;
            Sender::new().send(&mut self.crypto, self.mysocket, &self.peeraddress, FLAG_ACK, sequence, &[]);
            if sequence != self.nq.receive_sequence {
                self.received_duplicate_count = self.received_duplicate_count.wrapping_add(1);
                return USED;
            }
            self.alive(newtimeout, env);
            self.nq.receive_sequence = sequence.wrapping_add(1);
            self.fragment_received(data, flags & FLAG_EOM != 0, sequence, env)
        } else {
            IGNORED
        }
    }

    /// The other side has fragment `sequence`: send the next one if there is more.
    unsafe fn acknowledged(&mut self, sequence: u32, newtimeout: f64, env: &Env) {
        // anything else is old or a duplicate
        if sequence != self.nq.send_sequence.wrapping_sub(1) || sequence != self.nq.ack_sequence {
            return;
        }
        // now equal to send_sequence, so the C's "ack sequencing error" can't happen
        self.nq.ack_sequence = sequence.wrapping_add(1);
        self.alive(newtimeout, env);
        if self.send_message_length <= FRAGMENT as c_int {
            self.send_message_length = 0;
            return;
        }
        let length = self.send_message_length as usize;
        self.send_message.copy_within(FRAGMENT..length, 0);
        self.send_message_length -= FRAGMENT as c_int;
        let (n, eom) = fragment(self.send_message_length);
        let sequence = self.nq.send_sequence;
        self.nq.send_sequence = sequence.wrapping_add(1);
        if Sender::new().send(&mut self.crypto, self.mysocket, &self.peeraddress, FLAG_DATA | eom, sequence, &self.send_message[..n]) {
            self.last_send_time = env.realtime();
            self.packets_sent = self.packets_sent.wrapping_add(1);
        }
    }

    unsafe fn fragment_received(&mut self, data: &[u8], last: bool, sequence: u32, env: &Env) -> c_int {
        let start = self.receive_message_length as usize;
        let end = start + data.len();
        let Some(room) = self.receive_message.get_mut(start..end) else {
            Con_Printf(c"Reliable message (seq: %i) too big for message buffer!\nDropping the message!\n".as_ptr(), sequence as c_int);
            self.receive_message_length = 0;
            return USED;
        };
        room.copy_from_slice(data);
        self.receive_message_length = end as c_int;
        if last {
            self.reliable_messages_received = self.reliable_messages_received.wrapping_add(1);
            self.receive_message_length = 0;
            if end > 0 {
                return self.deliver(&self.receive_message[..end], env);
            }
        }
        USED
    }
}

/// NetConn_ReceivedMessage: 0 if the packet was ignored, 1 if it was used, 2 if it left a message to parse
///
/// # Safety
/// `conn` is a connection, `data` has `length` bytes, `env` describes the engine.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_receive(conn: &mut NetConn, data: *const u8, length: usize, protocol: c_uint, newtimeout: f64, env: &Env) -> c_int {
    if length < 8 {
        return IGNORED;
    }
    if protocol == PROTOCOL_QUAKEWORLD {
        return conn.receive_quakeworld(core::slice::from_raw_parts(data, length), newtimeout, env);
    }
    // (see SMALL)
    if length <= SMALL { conn.receive_decrypted::<SMALL>(data, length, newtimeout, env) } else { conn.receive_large(data, length, newtimeout, env) }
}

impl NetConn {
    #[cold]
    #[inline(never)]
    unsafe fn receive_large(&mut self, data: *const u8, length: usize, newtimeout: f64, env: &Env) -> c_int {
        self.receive_decrypted::<CRYPTED>(data, length, newtimeout, env)
    }

    /// N: at least `length`. A decrypted packet is 16 bytes shorter (crypto.c checks that).
    #[inline(always)]
    unsafe fn receive_decrypted<const N: usize>(&mut self, data: *const u8, length: usize, newtimeout: f64, env: &Env) -> c_int {
        // (a UDP packet is always shorter than CRYPTED)
        if length > N {
            return IGNORED;
        }
        let mut plain = MaybeUninit::<[u8; N]>::uninit();
        let mut plain_length = length;
        let p = Crypto_DecryptPacket(&mut self.crypto, data as *const c_void, length, plain.as_mut_ptr() as *mut c_void, &mut plain_length, CRYPTED);
        if p.is_null() {
            return IGNORED;
        }
        // either the packet itself or `plain`
        self.receive_netquake(core::slice::from_raw_parts(p as *const u8, plain_length), length as c_int, newtimeout, env)
    }
}
