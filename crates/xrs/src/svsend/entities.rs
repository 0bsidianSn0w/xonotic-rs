// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_send.c and sv_ents.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Which entities one client gets: by who they are for, what the client's position can see (PVS), and traces.

use super::edict::{execute, global, model_by_index, prog, Ed, V3};
use super::engine::*;
use super::num::*;
use super::prepare::{prepare_entity, Cull};
use super::see::can_see_box;
use super::stats::write_reliable;
use super::types::{Client, MAX_CLIENTNETWORKEYES, MAX_EDICTS};
use super::*;
use crate::sys::{entity_state_t, sizebuf_t};
use core::mem::MaybeUninit;
use core::ptr::null_mut;

const MAX_LEVELNETWORKEYES: usize = 512;
/// portals seen through portals
const MAX_EYE_RECURSION: c_int = 1;

/// CHECKPVSBIT
#[inline(always)]
unsafe fn in_pvs(pvs: *const u8, cluster: c_int) -> bool {
    cluster >= 0 && *pvs.add(cluster as usize >> 3) & (1 << (cluster & 7)) != 0
}

/// Is any part of the box in the client's PVS?
#[inline(always)]
unsafe fn touches_pvs(cull: &Cull) -> bool {
    let pvs = sv.writeentitiestoclient_pvs;
    if cull.numclusters < 0 {
        // too big for the list
        let world = sv.worldmodel;
        if !world.is_null() {
            if let Some(touching) = (*world).brush.BoxTouchingPVS {
                return touching(world, pvs, cull.mins.as_ptr(), cull.maxs.as_ptr()) != 0;
            }
        }
        return true;
    }
    for &c in &cull.clusters[..(cull.numclusters as usize).min(cull.clusters.len())] {
        if in_pvs(pvs, c) {
            return true;
        }
    }
    false
}

/// SV_MarkWriteEntityStateToClient: marks the state in sv.sententities if the client gets it. `s` is one of
/// sv.sendentities.
pub(super) unsafe fn mark(s: *mut entity_state_t, client: *mut Client) {
    let number = (*s).number as usize;
    let mark = sv.sententitiesmark;
    if number >= MAX_EDICTS || sv.sententitiesconsideration[number] == mark {
        return;
    }
    sv.sententitiesconsideration[number] = mark;
    sv.writeentitiestoclient_stats_totalentities += 1;
    let viewer = sv.writeentitiestoclient_cliententitynumber;
    let index = s.offset_from((&raw const sv.sendentities).cast()) as usize;

    if (*s).customizeentityforclient != 0 {
        *global::time() = sv.time as f32;
        *global::self_() = number as c_int;
        *global::other() = viewer;
        execute((*s).customizeentityforclient as c_int, c"customizeentityforclient: NULL function");
        if *global::at::<f32>(global::RETURN) == 0.0 {
            return;
        }
        let ent = Ed::of(number as c_int);
        if !prepare_entity(ent, s, number as c_int) {
            return;
        }
        Cull::remember(index, ent);
    }

    // a client always gets its own entity
    let s = &*s;
    if number as c_int != sv.writeentitiestoclient_cliententitynumber && !wanted(s, index, client) {
        return;
    }
    sv.writeentitiestoclient_stats_visibleentities += 1;
    sv.sententities[number] = sv.sententitiesmark;
}

#[inline(always)]
unsafe fn wanted(s: &entity_state_t, index: usize, client: *mut Client) -> bool {
    let viewer = sv.writeentitiestoclient_cliententitynumber;
    let effects = s.effects as u32;
    if s.nodrawtoclient as c_int == viewer || (s.drawonlytoclient != 0 && s.drawonlytoclient as c_int != viewer) || effects & EF_NODRAW != 0 {
        return false;
    }
    if s.modelindex == 0 && s.specialvisibilityradius == 0 {
        return false;
    }

    // held by a player: no question of visibility
    if s.viewmodelforclient != 0 {
        return s.viewmodelforclient as c_int == viewer;
    }
    // attached: seen if what it is attached to is
    if s.tagentity != 0 {
        let parent = s.tagentity as usize;
        // (the C looks behind the array for entities above MAX_EDICTS)
        if parent >= MAX_EDICTS || sv.sendentitiesindex[parent].is_null() {
            return false;
        }
        mark(sv.sendentitiesindex[parent], client);
        return sv.sententities[parent] == sv.sententitiesmark;
    }
    if effects & EF_NODEPTHTEST != 0 {
        return true;
    }
    // doors and lifts can be sent always: they need little traffic, except in old protocols
    let model = model_by_index(s.modelindex as c_int);
    let isbmodel = !model.is_null() && (*model).name[0] == b'*' as _;
    if isbmodel && sv_cullentities_nevercullbmodels.integer != 0 && !is_quake(sv.protocol) {
        return true;
    }
    visible(s, index, isbmodel, client)
}

/// Culling by the map
#[inline(always)]
unsafe fn visible(s: &entity_state_t, index: usize, isbmodel: bool, client: *mut Client) -> bool {
    let number = s.number as c_int;
    let cull = &*Cull::of(index, number);
    if sv_cullentities_pvs.integer != 0 && r_novis.integer == 0 && r_trippy.integer == 0 && !sv.writeentitiestoclient_pvs.is_null() && !touches_pvs(cull) {
        sv.writeentitiestoclient_stats_culled_pvs += 1;
        return false;
    }

    // or by lines to random points of its box
    let traces = sv_cullentities_trace.integer != 0
        && !isbmodel
        && !sv.worldmodel.is_null()
        && (*sv.worldmodel).brush.TraceLineOfSight.is_some()
        && r_trippy.integer == 0
        && ((*client).frags != -666 || sv_cullentities_trace_spectators.integer != 0);
    if !traces {
        return true;
    }
    let isplayer = number <= svs.maxclients;
    let samples = if isplayer {
        sv_cullentities_trace_samples_players.integer
    } else if s.specialvisibilityradius != 0 {
        sv_cullentities_trace_samples_extra.integer
    } else {
        sv_cullentities_trace_samples.integer
    };
    if samples <= 0 {
        return true;
    }
    let (jitter, enlarge, expand) = (sv_cullentities_trace_eyejitter.value, sv_cullentities_trace_enlarge.value, sv_cullentities_trace_expand.value);
    let mut seen = false;
    let mut i = 0;
    while !seen && i < sv.writeentitiestoclient_numeyes as usize {
        let eye = sv.writeentitiestoclient_eyes[i];
        seen = can_see_box(samples, jitter, enlarge, expand, &eye, &cull.mins, &cull.maxs);
        i += 1;
    }
    // it stays for a moment after it was last seen
    let until = &raw mut (*svs.clients.add(sv.writeentitiestoclient_clientnumber as usize)).visibletime[number as usize];
    if seen {
        let delay = if isplayer { sv_cullentities_trace_delay_players.value } else { sv_cullentities_trace_delay.value };
        *until = (realtime() + delay as f64) as f32;
    } else if realtime() as f32 > *until {
        sv.writeentitiestoclient_stats_culled_trace += 1;
        return false;
    }
    true
}

/// SV_AddCameraEyes: asks the portals in sight where they lead to, and looks from there too
pub(super) unsafe fn add_camera_eyes() {
    // (not cleared: 8 KB for every client, and most maps have no portals)
    let mut found = [MaybeUninit::<(c_int, V3)>::uninit(); MAX_LEVELNETWORKEYES];
    let mut count = 0;

    let mut e = 1;
    while e < (*prog()).num_edicts {
        let ed = Ed((*prog()).edicts.add(e as usize));
        #[cfg(target_arch = "x86_64")]
        {
            // the fields of an entity a few further on; past the last one this is an address of something else at most
            use core::arch::x86_64::{_mm_prefetch, _MM_HINT_T0};
            const AHEAD: c_int = 6;
            if e + AHEAD < (*prog()).num_edicts {
                _mm_prefetch::<_MM_HINT_T0>(Ed(ed.0.add(AHEAD as usize)).camera_transform().cast());
            }
        }
        if !ed.free() && *ed.camera_transform() != 0 {
            let eye = sv.writeentitiestoclient_eyes[0];
            *global::time() = sv.time as f32;
            *global::self_() = e;
            *global::other() = sv.writeentitiestoclient_cliententitynumber;
            *global::trace_endpos() = eye;
            *global::at::<V3>(global::PARM0) = eye;
            *global::at::<V3>(global::PARM1) = [0.0; 3];
            execute(*ed.camera_transform(), c"QC function e.camera_transform is missing");
            let through = *global::trace_endpos();
            if through != sv.writeentitiestoclient_eyes[0] {
                found[count].write((e, through));
                count += 1;
                if count >= MAX_LEVELNETWORKEYES {
                    break;
                }
            }
        }
        e += 1;
    }
    if count == 0 {
        return;
    }

    // goes round the cameras until none has been added for a whole round (or, as the count starts at 1 again after
    // adding one, not quite)
    // SAFETY: the first `count` have been written
    let cameras = core::slice::from_raw_parts_mut(found.as_mut_ptr().cast::<(c_int, V3)>(), count);
    let client = svs.clients.add(sv.writeentitiestoclient_clientnumber as usize);
    let mut levels = [0 as c_int; MAX_CLIENTNETWORKEYES];
    let (mut i, mut j) = (0, 0);
    while (sv.writeentitiestoclient_numeyes as usize) < MAX_CLIENTNETWORKEYES && i < count {
        if cameras[j].0 != 0 {
            let ed = Ed::of(cameras[j].0);
            let (mins, maxs) = (add(&*ed.origin(), &*ed.mins()), add(&*ed.origin(), &*ed.maxs()));
            let until = &raw mut (*client).visibletime[cameras[j].0 as usize];
            for k in 0..sv.writeentitiestoclient_numeyes as usize {
                if levels[k] > MAX_EYE_RECURSION {
                    continue;
                }
                if can_see_box(sv_cullentities_trace_samples_extra.integer, sv_cullentities_trace_eyejitter.value, sv_cullentities_trace_enlarge.value, sv_cullentities_trace_expand.value, &{ sv.writeentitiestoclient_eyes[k] }, &mins, &maxs) {
                    *until = (realtime() + sv_cullentities_trace_delay.value as f64) as f32;
                }
                if realtime() as f32 <= *until {
                    let n = sv.writeentitiestoclient_numeyes as usize;
                    levels[n] = levels[k] + 1;
                    sv.writeentitiestoclient_eyes[n] = cameras[j].1;
                    sv.writeentitiestoclient_numeyes += 1;
                    cameras[j].0 = 0;
                    i = 0;
                    break;
                }
            }
        }
        i += 1;
        j = (j + 1) % count;
    }
}

/// Adds what can be seen from a point to the PVS, or starts a new one
#[inline(always)]
unsafe fn add_pvs(eye: V3, merge: bool) -> bool {
    let world = sv.worldmodel;
    if world.is_null() {
        return false;
    }
    let Some(fatpvs) = (*world).brush.FatPVS else { return false };
    fatpvs(world, eye.as_ptr(), 8.0, &raw mut sv.writeentitiestoclient_pvs, sv_mempool, merge);
    true
}

/// SV_WriteEntitiesToClient
pub(super) unsafe fn write_entities(client: *mut Client, clent: Ed, msg: *mut sizebuf_t, maxsize: c_int) {
    // no room for anything useful
    if (*msg).cursize + 25 > maxsize {
        return;
    }
    let clientnumber = client.offset_from(svs.clients) as c_int;
    sv.writeentitiestoclient_msg = msg;
    sv.writeentitiestoclient_clientnumber = clientnumber;
    sv.writeentitiestoclient_stats_culled_pvs = 0;
    sv.writeentitiestoclient_stats_culled_trace = 0;
    sv.writeentitiestoclient_stats_visibleentities = 0;
    sv.writeentitiestoclient_stats_totalentities = 0;
    sv.writeentitiestoclient_cliententitynumber = clent.num();
    sv.writeentitiestoclient_numeyes = 0;

    let camera = Ed::of((*client).clientcamera);
    let eye = add(&*camera.origin(), &*clent.view_ofs());
    if !add_pvs(eye, false) {
        sv.writeentitiestoclient_pvs = null_mut();
    }
    sv.writeentitiestoclient_eyes[0] = eye;
    sv.writeentitiestoclient_numeyes = 1;

    // where the client will be when it gets this, unless that is inside a wall
    if sv_cullentities_trace_prediction.integer != 0 {
        let time = boundf(0.0, (*host()).ping, sv_cullentities_trace_prediction_time.value);
        let predicted = ma(&eye, time, &*camera.velocity());
        if can_see_box(1, 0.0, 0.0, 0.0, &eye, &predicted, &predicted) {
            sv.writeentitiestoclient_eyes[1] = predicted;
            sv.writeentitiestoclient_numeyes = 2;
        }
    }
    add_camera_eyes();
    for i in 1..sv.writeentitiestoclient_numeyes as usize {
        add_pvs(sv.writeentitiestoclient_eyes[i], !sv.writeentitiestoclient_pvs.is_null());
    }

    sv.sententitiesmark = sv.sententitiesmark.wrapping_add(1);
    let states = (&raw mut sv.sendentities).cast::<entity_state_t>();
    let mut i = 0;
    while i < sv.numsendentities {
        mark(states.add(i as usize), client);
        i += 1;
    }

    let viewer = sv.writeentitiestoclient_cliententitynumber;
    let (mut count, mut csqccount) = (0, 0);
    for i in 0..sv.numsendentities.max(0) as usize {
        let s = &mut *states.add(i);
        if sv.sententities[s.number as usize & (MAX_EDICTS - 1)] != sv.sententitiesmark {
            continue;
        }
        if s.active == ACTIVE_NETWORK {
            if s.exteriormodelforclient != 0 {
                if s.exteriormodelforclient as c_int == viewer {
                    s.flags |= RENDER_EXTERIORMODEL;
                } else {
                    s.flags &= !RENDER_EXTERIORMODEL;
                }
            }
            sv.writeentitiestoclient_sendstates[count] = s;
            count += 1;
        } else if s.active == ACTIVE_SHARED {
            sv.writeentitiestoclient_csqcsendstates[csqccount] = s.number;
            csqccount += 1;
        } else {
            Con_Printf(c"entity %d is in sv.sendentities and marked, but not active, please breakpoint me\n".as_ptr(), s.number as c_int);
        }
    }

    if sv_cullentities_stats.integer != 0 {
        let (pvs, trace) = (sv.writeentitiestoclient_stats_culled_pvs, sv.writeentitiestoclient_stats_culled_trace);
        Con_Printf(
            c"client \"%s\" entities: %d total, %d visible, %d culled by: %d pvs %d trace\n".as_ptr(),
            (&raw const (*client).name).cast::<core::ffi::c_char>(),
            sv.writeentitiestoclient_stats_totalentities,
            sv.writeentitiestoclient_stats_visibleentities,
            pvs + trace,
            pvs,
            trace,
        );
    }
    write_frame(client, msg, maxsize, count as c_int, csqccount as c_int);
}

/// Writes the chosen entities in the encoding the client has a database for
unsafe fn write_frame(client: *mut Client, msg: *mut sizebuf_t, maxsize: c_int, count: c_int, csqccount: c_int) {
    let states = (&raw const sv.writeentitiestoclient_sendstates).cast::<*const entity_state_t>();
    let numbers = (&raw const sv.writeentitiestoclient_csqcsendstates).cast::<u16>();
    let viewentnum = client.offset_from(svs.clients) as c_int + 1;
    let database5 = (*client).entitydatabase5;
    let mut need_empty = false;
    if database5.is_null() {
        EntityFrameCSQC_WriteFrame(msg, maxsize, csqccount, numbers, 0);
    } else {
        need_empty = EntityFrameCSQC_WriteFrame(msg, maxsize, csqccount, numbers, (*database5).latestframenum.wrapping_add(1));
    }

    // not too many frames may be left out, and none when there was a new move: the client's prediction waits for it
    if (*client).num_skippedentityframes >= 16 || (*client).movesequence != (*client).lastmovesequence {
        need_empty = true;
    }
    (*client).lastmovesequence = (*client).movesequence;

    let success;
    if !(*client).entitydatabase5.is_null() {
        success = EntityFrame5_WriteFrame(msg, maxsize, (*client).entitydatabase5, count, states, viewentnum, (*client).movesequence, need_empty);
    } else {
        if !(*client).entitydatabase4.is_null() {
            success = EntityFrame4_WriteFrame(msg, maxsize, (*client).entitydatabase4, count, states);
        } else if !(*client).entitydatabase.is_null() {
            success = EntityFrame_WriteFrame(msg, maxsize, (*client).entitydatabase, count, states, viewentnum);
        } else {
            success = EntityFrameQuake_WriteFrame(msg, maxsize, count, states);
        }
        write_reliable();
    }
    (*client).num_skippedentityframes = if success { 0 } else { (*client).num_skippedentityframes + 1 };
}

/// SV_WriteEntitiesToClient
///
/// # Safety
/// `client` is one of svs.clients, `clent` its entity, `msg` a buffer to write to; SV_PrepareEntitiesForSending has run.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_writeentities(client: *mut Client, clent: Ed, msg: *mut sizebuf_t, maxsize: c_int) {
    write_entities(client, clent, msg, maxsize);
}

/// SV_MarkWriteEntityStateToClient
///
/// # Safety
/// As `xrs_svsend_writeentities`; `s` is one of sv.sendentities.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_markentity(s: *mut entity_state_t, client: *mut Client) {
    mark(s, client);
}

/// SV_AddCameraEyes
///
/// # Safety
/// Called from SV_WriteEntitiesToClient.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_addcameraeyes() {
    add_camera_eyes();
}
