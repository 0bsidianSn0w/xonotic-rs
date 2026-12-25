// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/protocol.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The numbers (STAT_*) of a client: which have changed, and sending them in old protocols

use super::engine::*;
use super::num::Out;
use super::types::MAX_CL_STATS;
use super::*;

pub(super) const HEALTH: usize = 0;
pub(super) const WEAPON: usize = 2;
pub(super) const AMMO: usize = 3;
pub(super) const ARMOR: usize = 4;
pub(super) const WEAPONFRAME: usize = 5;
pub(super) const SHELLS: usize = 6;
pub(super) const NAILS: usize = 7;
pub(super) const ROCKETS: usize = 8;
pub(super) const CELLS: usize = 9;
pub(super) const ACTIVEWEAPON: usize = 10;
pub(super) const TOTALSECRETS: usize = 11;
pub(super) const TOTALMONSTERS: usize = 12;
pub(super) const SECRETS: usize = 13;
pub(super) const MONSTERS: usize = 14;
pub(super) const ITEMS: usize = 15;
pub(super) const VIEWHEIGHT: usize = 16;
pub(super) const VIEWZOOM: usize = 21;
pub(super) const MOVEFLAGS: usize = 225;

pub(super) type Stats = [c_int; MAX_CL_STATS];

/// Protocol_UpdateClientStats: stores the stats of host_client, and a bit for each that has changed
pub(super) unsafe fn update(stats: &Stats) {
    let client = &mut *host();
    for (i, new) in stats.chunks_exact(8).enumerate() {
        let new: &[c_int; 8] = new.try_into().unwrap();
        let old: &mut [c_int; 8] = (&mut client.stats[i * 8..][..8]).try_into().unwrap();
        // as most are, most of the time
        if old == new {
            continue;
        }
        let mut changed = 0;
        for j in 0..8 {
            changed |= ((old[j] != new[j]) as u8) << j;
        }
        client.statsdeltabits[i] |= changed;
        *old = *new;
    }
}

/// Protocol_UpdateClientStats
///
/// # Safety
/// `stats` points to all stats, host_client is a client.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_updatestats(stats: *const Stats) {
    update(&*stats);
}

/// Protocol_WriteStatsReliable: for protocols without a place for stats among the entities. Only the few that
/// svc_clientdata doesn't have; secrets and monsters are also counted by messages that may get lost.
pub(super) unsafe fn write_reliable() {
    let client = &mut *host();
    if client.netconnection.is_null() {
        return;
    }
    let out = Out(&raw mut (*client.netconnection).message);
    for i in [TOTALSECRETS, TOTALMONSTERS, SECRETS, MONSTERS, VIEWHEIGHT, VIEWZOOM] {
        let bit = 1 << (i & 7);
        if client.statsdeltabits[i >> 3] & bit == 0 {
            continue;
        }
        client.statsdeltabits[i >> 3] -= bit;
        let value = client.stats[i];
        let short = sv.protocol == PROTOCOL_QUAKEWORLD && (0..256).contains(&value);
        out.byte(if sv.protocol == PROTOCOL_QUAKEWORLD && !short { QW_SVC_UPDATESTATLONG } else { SVC_UPDATESTAT });
        out.byte(i as c_int);
        if short {
            out.byte(value);
        } else {
            out.long(value);
        }
    }
}

const QW_SVC_UPDATESTATLONG: c_int = 38;

/// Protocol_WriteStatsReliable
///
/// # Safety
/// host_client is a client.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_writestats() {
    write_reliable();
}
