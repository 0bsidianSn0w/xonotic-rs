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

//! Sending: one unreliable message per packet, and the reliable stream beside it. NetQuake style protocols (Xonotic's
//! included) send a reliable message in fragments of 1024 bytes, one in flight until its acknowledgement; QuakeWorld
//! puts the whole reliable message in front of the unreliable one and repeats it until the other side's bit flips.

use super::address::Address;
use super::engine::*;
use crate::sys::sizebuf_t;
use core::ffi::{c_int, c_uint, c_void};
use core::mem::MaybeUninit;

/// NET_MAXMESSAGE (netconn.c asserts the size of netconn_t, which has three buffers of it)
pub const MAX_MESSAGE: usize = 65536;
/// MAX_PACKETFRAGMENT
pub const FRAGMENT: usize = 1024;
/// NET_HEADERSIZE
pub const HEADER: usize = 8;
/// CRYPTO_HEADERSIZE
const CRYPTO_HEADER: usize = 31;
/// The size of the C's buffers, which crypto.c is told: it prints it when a packet is malformed. Ours can be smaller, but
/// always have room for what a packet of that length becomes.
pub const CRYPTED: usize = HEADER + MAX_MESSAGE + CRYPTO_HEADER;
/// what a packet costs on the wire besides its data (IP and UDP headers)
pub const OVERHEAD: c_int = 28;
/// largest QuakeWorld packet
const QW_PACKET: usize = 1400;

/// protocolversion_t: PROTOCOL_QUAKEWORLD
pub const PROTOCOL_QUAKEWORLD: c_uint = 12;

pub const FLAG_DATA: u32 = 0x00010000;
pub const FLAG_ACK: u32 = 0x00020000;
pub const FLAG_EOM: u32 = 0x00080000;
pub const FLAG_UNRELIABLE: u32 = 0x00100000;
const FLAG_CRYPTO0: u32 = 0x10000000;
pub const FLAG_CTL: u32 = 0x80000000;

pub const NETGRAPH_PACKETS: usize = 256;
pub const NOPACKET: c_int = 0;
pub const LOSTPACKET: c_int = -1;
const CHOKEDPACKET: c_int = -2;

/// netgraphitem_t
#[repr(C)]
pub struct GraphItem {
    pub time: f64,
    pub reliablebytes: c_int,
    pub unreliablebytes: c_int,
    pub ackbytes: c_int,
    pub cleartime: f64,
}

impl GraphItem {
    /// starts a new item
    pub fn set(&mut self, time: f64, cleartime: f64, unreliablebytes: c_int) {
        self.time = time;
        self.cleartime = cleartime;
        self.unreliablebytes = unreliablebytes;
        self.reliablebytes = NOPACKET;
        self.ackbytes = NOPACKET;
    }
}

/// crypto_t
#[repr(C)]
pub struct Crypto {
    pub dhkey: [u8; 16],
    /// NUL-terminated fingerprints: of the client's own key, and of the key that signed it
    pub client_idfp: [u8; 45],
    pub client_keyfp: [u8; 45],
    pub client_issigned: bool,
    pub server_idfp: [u8; 45],
    pub server_keyfp: [u8; 45],
    pub server_issigned: bool,
    pub authenticated: bool,
    pub use_aes: bool,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct NqState {
    pub ack_sequence: u32,
    pub send_sequence: u32,
    pub receive_sequence: u32,
    pub unreliable_receive_sequence: u32,
}

#[repr(C)]
pub struct QwState {
    fatal_error: bool,
    last_received: f32,
    frame_latency: f32,
    frame_rate: f32,
    drop_count: c_int,
    good_count: c_int,
    qport: c_int,
    pub incoming_sequence: u32,
    pub incoming_acknowledged: u32,
    pub incoming_reliable_acknowledged: bool,
    pub incoming_reliable_sequence: bool,
    pub reliable_sequence: bool,
    pub last_reliable_sequence: u32,
}

/// netconn_t (netconn.c asserts the layout)
#[repr(C)]
pub struct NetConn {
    next: *mut NetConn,
    pub mysocket: *mut c_void,
    pub peeraddress: Address,
    connecttime: f64,
    pub timeout: f64,
    pub last_message_time: f64,
    pub last_send_time: f64,
    pub message: sizebuf_t,
    messagedata: [u8; MAX_MESSAGE],
    pub send_message_length: c_int,
    pub send_message: [u8; MAX_MESSAGE],
    pub receive_message_length: c_int,
    pub receive_message: [u8; MAX_MESSAGE],
    pub outgoing_unreliable_sequence: u32,
    pub nq: NqState,
    pub qw: QwState,
    pub cleartime: f64,
    pub incoming_cleartime: f64,
    pub incoming_packetcounter: c_int,
    pub incoming_netgraph: [GraphItem; NETGRAPH_PACKETS],
    pub outgoing_packetcounter: c_int,
    pub outgoing_netgraph: [GraphItem; NETGRAPH_PACKETS],
    pub address: [u8; 128],
    pub crypto: Crypto,
    pub packets_sent: c_int,
    packets_resent: c_int,
    pub packets_received: c_int,
    pub received_duplicate_count: c_int,
    pub dropped_datagrams: c_int,
    unreliable_messages_sent: c_int,
    pub unreliable_messages_received: c_int,
    reliable_messages_sent: c_int,
    pub reliable_messages_received: c_int,
}

/// xrs_netenv_t of netconn.c: where the engine keeps what a packet depends on
#[repr(C)]
pub struct Env {
    /// host.realtime
    realtime: *const f64,
    /// cls.netcon: the connection to the server, all others are clients of our own
    client: *const *mut NetConn,
    /// cls.qw_outgoing_sequence, cls.qw_incoming_sequence
    pub qw_outgoing_sequence: *mut u32,
    pub qw_incoming_sequence: *mut u32,
    pub cl_message: *mut sizebuf_t,
    pub sv_message: *mut sizebuf_t,
    qw_qport: *const c_int,
    net_test: *const c_int,
    cl_rate: *const c_int,
    cl_rate_burstsize: *const c_int,
    developer_networking: *const c_int,
}

macro_rules! getters {
    ($($name:ident: $t:ty),*) => {
        $(#[inline(always)]
        pub fn $name(&self) -> $t {
            // SAFETY: the address of a global of the engine
            unsafe { *self.$name }
        })*
    };
}

impl Env {
    getters!(realtime: f64, client: *mut NetConn, qw_qport: c_int, net_test: c_int, cl_rate: c_int, cl_rate_burstsize: c_int, developer_networking: c_int);

    /// NetConn_UpdateCleartime: the time from which the next packet fits into the rate
    pub fn update_cleartime(&self, cleartime: &mut f64, rate: c_int, burstsize: c_int, len: c_int) {
        let bursttime = burstsize as f64 / rate as f64;
        if *cleartime < self.realtime() - bursttime {
            *cleartime = self.realtime() - bursttime;
        }
        *cleartime += len as f64 / rate as f64;
        // no bursts at all
        if self.net_test() != 0 && *cleartime < self.realtime() {
            *cleartime = self.realtime();
        }
    }
}

/// NetConn_AddCryptoFlag: encrypted connections set unused flags at random, so that a repeated packet looks different
fn crypto_flag(crypto: &Crypto) -> u32 {
    if !crypto.authenticated {
        return 0;
    }
    // SAFETY: no arguments
    let r = unsafe { rand() } % 7 + 1;
    // the three flags are neighbours
    (r as u32 & 7) * FLAG_CRYPTO0
}

/// Packets up to this size are built in small buffers. Rust touches every page of a frame that is larger than one, which
/// for buffers of the largest size takes several times as long as the rest of the work.
pub const SMALL: usize = 1536;

/// a header and a message of at most N bytes, and room for it when encrypted
#[repr(C, align(64))]
struct Buffers<const N: usize> {
    header: [u8; HEADER],
    payload: [u8; N],
    crypted_header: [u8; HEADER + CRYPTO_HEADER],
    crypted_payload: [u8; N],
}

/// Encrypts and sends NetQuake style packets.
pub struct Sender {
    /// length of the last packet as sent; the C leaves it unset if the first encryption fails, here it is 0
    pub sent: usize,
}

impl Sender {
    #[inline(always)]
    pub fn new() -> Self {
        Sender { sent: 0 }
    }

    /// Sends a packet with these flags (random ones are added), true if the socket took all of it. The length of
    /// `payload` is checked by the callers: at most MAX_MESSAGE.
    pub fn send(&mut self, crypto: &mut Crypto, socket: *mut c_void, peer: &Address, flags: u32, sequence: u32, payload: &[u8]) -> bool {
        if payload.len() <= SMALL {
            self.send_in::<SMALL>(crypto, socket, peer, flags, sequence, payload)
        } else {
            self.send_large(crypto, socket, peer, flags, sequence, payload)
        }
    }

    #[cold]
    #[inline(never)]
    fn send_large(&mut self, crypto: &mut Crypto, socket: *mut c_void, peer: &Address, flags: u32, sequence: u32, payload: &[u8]) -> bool {
        self.send_in::<MAX_MESSAGE>(crypto, socket, peer, flags, sequence, payload)
    }

    #[inline(always)]
    fn send_in<const N: usize>(&mut self, crypto: &mut Crypto, socket: *mut c_void, peer: &Address, flags: u32, sequence: u32, payload: &[u8]) -> bool {
        assert!(payload.len() <= N);
        let mut buffers = MaybeUninit::<Buffers<N>>::uninit();
        let len = HEADER + payload.len();
        let flags = len as u32 | flags | crypto_flag(crypto);
        // SAFETY: the header and the payload fit into the first half; both functions only read `len` (or `sent`) bytes and
        // write at most CRYPTO_HEADER more, a connection's crypto and socket are valid
        unsafe {
            let plain = buffers.as_mut_ptr() as *mut u8;
            let crypted = plain.add(HEADER + N);
            (plain as *mut [u8; 4]).write(flags.to_be_bytes());
            (plain.add(4) as *mut [u8; 4]).write(sequence.to_be_bytes());
            core::ptr::copy_nonoverlapping(payload.as_ptr(), plain.add(HEADER), payload.len());
            let data = Crypto_EncryptPacket(crypto, plain as *const c_void, len, crypted as *mut c_void, &mut self.sent, CRYPTED);
            !data.is_null() && super::sockets::write(socket, data as *const u8, self.sent as c_int, peer) == self.sent as c_int
        }
    }

    /// `sent` with the wire overhead
    fn cost(&self) -> c_int {
        (self.sent as c_int).wrapping_add(OVERHEAD)
    }
}

/// the first fragment of the reliable message being sent: its length and the end flag if it is the last
pub fn fragment(length: c_int) -> (usize, u32) {
    if length <= FRAGMENT as c_int { (length as usize, FLAG_EOM) } else { (FRAGMENT, 0) }
}

impl NetConn {
    fn graph(&mut self) -> &mut GraphItem {
        &mut self.outgoing_netgraph[self.outgoing_packetcounter as usize]
    }

    /// NetConn_CanSend: whether the rate allows a packet now; starts a new netgraph item
    pub fn can_send(&mut self, realtime: f64) -> bool {
        self.outgoing_packetcounter = (self.outgoing_packetcounter + 1) % NETGRAPH_PACKETS as c_int;
        let cleartime = self.cleartime;
        let clear = realtime > cleartime;
        self.graph().set(realtime, cleartime, if clear { NOPACKET } else { CHOKEDPACKET });
        clear
    }

    /// Takes the queued reliable message as the one to send.
    ///
    /// # Safety
    /// `message` is a valid buffer, at most MAX_MESSAGE bytes long.
    unsafe fn take_message(&mut self) {
        let n = self.message.cursize as usize;
        assert!(n <= MAX_MESSAGE);
        core::ptr::copy_nonoverlapping(self.message.data, self.send_message.as_mut_ptr(), n);
        self.send_message_length = n as c_int;
        SZ_Clear(&mut self.message);
    }

    /// Returns what it cost of the rate, None if the reliable message is too long.
    unsafe fn send_quakeworld(&mut self, data: &sizebuf_t, env: &Env) -> Option<c_int> {
        // repeat the last reliable message if the other side has seen packets behind it, but not it
        let mut reliable = self.qw.incoming_acknowledged > self.qw.last_reliable_sequence && self.qw.incoming_reliable_acknowledged != self.qw.reliable_sequence;
        if self.send_message_length == 0 && self.message.cursize != 0 {
            self.take_message();
            self.qw.reliable_sequence = !self.qw.reliable_sequence;
            reliable = true;
        }

        let mut packet = [0u8; QW_PACKET];
        packet[..4].copy_from_slice(&(self.outgoing_unreliable_sequence | (reliable as u32) << 31).to_le_bytes());
        packet[4..8].copy_from_slice(&(self.qw.incoming_sequence | (self.qw.incoming_reliable_sequence as u32) << 31).to_le_bytes());
        let mut len = 8;
        self.outgoing_unreliable_sequence = self.outgoing_unreliable_sequence.wrapping_add(1);
        if core::ptr::eq(self, env.client()) {
            packet[8..10].copy_from_slice(&(env.qw_qport() as u16).to_le_bytes());
            len = 10;
            *env.qw_outgoing_sequence = self.outgoing_unreliable_sequence;
        }
        let reliable_length = if reliable { self.send_message_length as usize } else { 0 };
        if len + reliable_length > QW_PACKET {
            Con_Printf(c"NetConn_SendUnreliableMessage: reliable message too big %u\n".as_ptr(), data.cursize as Uint);
            return None;
        }

        let header = len as c_int + OVERHEAD;
        self.graph().unreliablebytes += header;
        if reliable {
            self.graph().reliablebytes += reliable_length as c_int + OVERHEAD;
            packet[len..len + reliable_length].copy_from_slice(&self.send_message[..reliable_length]);
            len += reliable_length;
            self.qw.last_reliable_sequence = self.outgoing_unreliable_sequence;
        }
        // the unreliable message is dropped if there is no room for it
        let n = data.cursize as usize;
        if len + n <= QW_PACKET {
            self.graph().unreliablebytes += n as c_int + OVERHEAD;
            if n != 0 {
                core::ptr::copy_nonoverlapping(data.data, packet[len..len + n].as_mut_ptr(), n);
            }
            len += n;
        }

        super::sockets::write(self.mysocket, packet.as_ptr(), len as c_int, &self.peeraddress);
        self.packets_sent = self.packets_sent.wrapping_add(1);
        self.unreliable_messages_sent = self.unreliable_messages_sent.wrapping_add(1);
        Some(len as c_int + OVERHEAD)
    }

    /// As `send_quakeworld`; None if one of the messages is too long.
    unsafe fn send_netquake(&mut self, data: &sizebuf_t, env: &Env, suppress_reliables: bool) -> Option<c_int> {
        let mut total: c_int = 0;
        let mut sender = Sender::new();

        // no acknowledgement for a second: send the fragment again
        if self.send_message_length != 0 && env.realtime() - self.last_send_time > 1.0 {
            let (n, eom) = fragment(self.send_message_length);
            self.graph().reliablebytes += (HEADER + n) as c_int + OVERHEAD;
            if sender.send(&mut self.crypto, self.mysocket, &self.peeraddress, FLAG_DATA | eom, self.nq.send_sequence.wrapping_sub(1), &self.send_message[..n]) {
                self.last_send_time = env.realtime();
                self.packets_resent = self.packets_resent.wrapping_add(1);
            }
            total += sender.cost();
        }

        // the last reliable message is through: start with the next
        if self.send_message_length == 0 && self.message.cursize != 0 && !suppress_reliables {
            if self.message.cursize as usize > MAX_MESSAGE {
                Con_Printf(c"NetConn_SendUnreliableMessage: reliable message too big (%u > %u)\n".as_ptr(), self.message.cursize as Uint, MAX_MESSAGE as Uint);
                self.message.overflowed = true;
                return None;
            }
            if env.developer_networking() != 0 && core::ptr::eq(self, env.client()) {
                Con_Print(c"client sending reliable message to server:\n".as_ptr());
                SZ_HexDumpToConsole(&self.message);
            }
            self.take_message();
            let (n, eom) = fragment(self.send_message_length);
            self.graph().reliablebytes += (HEADER + n) as c_int + OVERHEAD;
            let sequence = self.nq.send_sequence;
            self.nq.send_sequence = sequence.wrapping_add(1);
            sender.send(&mut self.crypto, self.mysocket, &self.peeraddress, FLAG_DATA | eom, sequence, &self.send_message[..n]);
            self.last_send_time = env.realtime();
            self.packets_sent = self.packets_sent.wrapping_add(1);
            self.reliable_messages_sent = self.reliable_messages_sent.wrapping_add(1);
            total += sender.cost();
        }

        if data.cursize != 0 {
            // (a negative length counts as too big, as in the C)
            let n = data.cursize as u32 as usize;
            if n > MAX_MESSAGE {
                Con_Printf(c"NetConn_SendUnreliableMessage: message too big %u\n".as_ptr(), data.cursize as Uint);
                return None;
            }
            self.graph().unreliablebytes += (HEADER + n) as c_int + OVERHEAD;
            let sequence = self.outgoing_unreliable_sequence;
            self.outgoing_unreliable_sequence = sequence.wrapping_add(1);
            sender.send(&mut self.crypto, self.mysocket, &self.peeraddress, FLAG_UNRELIABLE, sequence, core::slice::from_raw_parts(data.data, n));
            self.packets_sent = self.packets_sent.wrapping_add(1);
            self.unreliable_messages_sent = self.unreliable_messages_sent.wrapping_add(1);
            total += sender.cost();
        }
        Some(total)
    }
}

/// NetConn_CanSend
///
/// # Safety
/// `conn` is a connection.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_can_send(conn: &mut NetConn, realtime: f64) -> bool {
    conn.can_send(realtime)
}

/// NetConn_SendUnreliableMessage: 0, or -1 if a message is too long
///
/// # Safety
/// `conn` is a connection and `data` a buffer the engine set up, `env` describes the engine.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_send(conn: &mut NetConn, data: &sizebuf_t, protocol: c_uint, rate: c_int, burstsize: c_int, suppress_reliables: bool, env: &Env) -> c_int {
    let cleartime = conn.cleartime;
    let graph = conn.graph();
    // a packet that goes out although the rate said no (level changes, disconnects) starts counting at zero
    if graph.unreliablebytes == CHOKEDPACKET {
        graph.unreliablebytes = NOPACKET;
    }
    graph.cleartime = cleartime;

    let sent = if protocol == PROTOCOL_QUAKEWORLD { conn.send_quakeworld(data, env) } else { conn.send_netquake(data, env, suppress_reliables) };
    let Some(sent) = sent else { return -1 };
    env.update_cleartime(&mut conn.cleartime, rate, burstsize, sent);
    0
}
