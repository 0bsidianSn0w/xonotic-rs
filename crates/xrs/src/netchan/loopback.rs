// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/lhnet.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The loopback "network" between the client and a server in the same program: a queue of packets for all loopback
//! sockets, which are told apart by their ports. Packets nobody reads are thrown away after a while.

use super::address::{Address, LOOP};
use core::cell::UnsafeCell;
use core::ffi::c_int;
use std::collections::VecDeque;

struct Packet {
    data: Box<[u8]>,
    source: c_int,
    destination: c_int,
    /// time() from which on it is gone
    timeout: i64,
    /// host.realtime when it was sent, for net_fakelag
    sent: f64,
}

struct Queue(UnsafeCell<VecDeque<Packet>>);

// SAFETY: netconn.c holds netconn_mutex around all loopback reads and writes when the server has its own thread
unsafe impl Sync for Queue {}

static QUEUE: Queue = Queue(UnsafeCell::new(VecDeque::new()));

/// LHNET_Write to a loopback socket
///
/// # Safety
/// `data` has `length` bytes, at least one. No other thread is in this module.
#[no_mangle]
pub unsafe extern "C" fn xrs_lhnet_loop_write(data: *const u8, length: c_int, source: c_int, destination: c_int, timeout: i64, realtime: f64) {
    let data = core::slice::from_raw_parts(data, length as usize).into();
    (*QUEUE.0.get()).push_back(Packet { data, source, destination, timeout, sent: realtime });
}

/// LHNET_Read from the loopback socket at `port`: the length of the first packet for it, 0 if there is none, or -1 if
/// it is longer than `maxlength` (it is lost then). Packets sent after `newest` don't count yet.
///
/// # Safety
/// `out` has `maxlength` bytes. No other thread is in this module.
#[no_mangle]
pub unsafe extern "C" fn xrs_lhnet_loop_read(out: *mut u8, maxlength: c_int, port: c_int, address: &mut Address, time: i64, newest: f64) -> c_int {
    let mut value = 0;
    (*QUEUE.0.get()).retain(|p| {
        if p.timeout < time {
            return false;
        }
        if newest < p.sent || value != 0 || p.destination != port {
            return true;
        }
        let length = p.data.len();
        if length <= maxlength as usize {
            address.clear(LOOP, p.source);
            core::ptr::copy_nonoverlapping(p.data.as_ptr(), out, length);
            value = length as c_int;
        } else {
            value = -1;
        }
        false
    });
    value
}

/// Throws all packets away (LHNET_Shutdown).
///
/// # Safety
/// No other thread is in this module.
#[no_mangle]
pub unsafe extern "C" fn xrs_lhnet_loop_clear() {
    *QUEUE.0.get() = VecDeque::new();
}
