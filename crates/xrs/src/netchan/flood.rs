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

//! The server answers connects and status queries from one address only every so often (NetConn_PreventFlood). The
//! lists hold the last askers; ports don't count.

use super::address::{Address, NONE};

/// server_floodaddress_t
#[repr(C)]
pub struct Flood {
    /// 0: free
    pub lasttime: f64,
    pub address: Address,
}

fn without_port(address: &Address) -> Address {
    let mut a = *address;
    a.set_port(0);
    a
}

/// NetConn_PreventFlood: true if this address was here less than `floodtime` seconds ago. If not, it is noted in its
/// own slot or the oldest one. `renew` keeps it out until it was quiet for that long.
fn prevent(peer: &Address, list: &mut [Flood], floodtime: f64, renew: bool, realtime: f64) -> bool {
    let peer = without_port(peer);
    let mut oldest = 0;
    let mut oldesttime = list[0].lasttime;
    for (i, f) in list.iter_mut().enumerate() {
        // (the last one of equally old ones)
        if oldesttime >= f.lasttime {
            oldesttime = f.lasttime;
            oldest = i;
        }
        if f.lasttime != 0.0 && peer.same(&f.address) {
            if realtime < f.lasttime + floodtime {
                if renew {
                    f.lasttime = realtime;
                }
                return true;
            }
            oldest = i;
            break;
        }
    }
    list[oldest] = Flood { lasttime: realtime, address: peer };
    false
}

/// # Safety
/// `list` has `length` items, at least one.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_prevent_flood(peer: &Address, list: *mut Flood, length: usize, floodtime: f64, renew: bool, realtime: f64) -> bool {
    prevent(peer, core::slice::from_raw_parts_mut(list, length), floodtime, renew, realtime)
}

/// NetConn_ClearFlood: forgets this address
///
/// # Safety
/// `list` has `length` items.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_clear_flood(peer: &Address, list: *mut Flood, length: usize) {
    let peer = without_port(peer);
    for f in core::slice::from_raw_parts_mut(list, length) {
        if f.lasttime != 0.0 && peer.same(&f.address) {
            f.address.kind = NONE;
            f.lasttime = 0.0;
        }
    }
}
