// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/com_ents*.c, cl_ents*.c, sv_ents*.c, protocol.h, and parts of cl_main.c, cl_parse.c and prvm_cmds.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Networked entities: their states on the wire, the databases of past frames that updates are deltas against, and
//! what the client makes of them between two frames (interpolation, animation blending, attachment).
//!
//! - `read`, `write`: the fields of one entity state, in the DP1-4 (`E_*`) and DP5+ (`E5_*`) encodings
//! - `frame`: DP1-3 frames, `frame4`: DP4 frames, `frame5`: DP5-8 frames (what Xonotic speaks)
//! - `csqc`: which CSQC entities a client gets, and what was lost with a packet
//! - `quake`, `qw`: the NetQuake family and QuakeWorld encodings
//! - `lerp`: from a new state to the start and end of the next interpolation
//! - `render`: from a state to the matrix, box, animation blend and flags the renderer takes
//! - `angles`: angles to vectors and back
//!
//! Compatible bit for bit with the C, hence with public servers and clients: the bytes read and written, badread and
//! the values read past the end of a message, the databases, the order of the messages to the console. Everything
//! from the network is untrusted; entity numbers are checked before use. Where the C reads or writes outside its
//! arrays, a comment says what happens here.
//!
//! The engine keeps the globals, allocates, and calls QuakeC; engine/xrs_ents.h is the interface. Its error function
//! leaves by longjmp, so nothing in these modules holds anything to drop when calling back.

pub(crate) mod angles;
mod csqc;
mod frame;
mod frame4;
mod frame5;
mod lerp;
mod quake;
mod qw;
mod read;
mod render;
mod write;

pub use csqc::{xrs_entcsqc_lost, xrs_entcsqc_write, CsqcClient};
pub use frame::{xrs_entframe_ack, xrs_entframe_fetch, xrs_entframe_read, xrs_entframe_write};
pub use frame4::{xrs_entframe4_ack, xrs_entframe4_read, xrs_entframe4_reset, xrs_entframe4_write};
pub use frame5::{xrs_entframe5_ack, xrs_entframe5_lost, xrs_entframe5_read, xrs_entframe5_write, Database5, Send};
pub use lerp::{xrs_cl_lerp_player, xrs_cl_lerp_point};
pub use quake::{xrs_entquake_dead, xrs_entquake_read, xrs_entquake_write};
pub use qw::{xrs_entqw_player, xrs_entqw_read, QwSetup};
pub use render::{xrs_cl_viewmodel_state, xrs_ent_light_matrix, xrs_ent_link, xrs_ent_trail, xrs_ent_update_network, xrs_ent_update_render, xrs_frameblend, EntLink, EntTrail, RenderSetup};

use crate::msg::Protocol;
use crate::sys::{client_state_t, entity_frame_t, entity_persistent_t, entity_render_t, entity_state_t, entity_t, entityframe4_database_t, entityframe_database_t, entityframeqw_snapshot_t, frameblend_t, framegroupblend_t, matrix4x4_t, model_t, modtype_e, prvm_prog_t, sizebuf_t, skeleton_t};
use core::ffi::{c_char, c_int, c_uint};

// the engine's side of xrs_ents.h
extern "C" {
    /// Con_Printf, Con_DPrintf (shown with developer 1), Host_Error (does not return)
    fn xrs_ents_printf(fmt: *const c_char, ...);
    fn xrs_ents_dprintf(fmt: *const c_char, ...);
    fn xrs_ents_error(fmt: *const c_char, ...) -> !;
    /// CL_ExpandEntities: moves cl.entities
    fn xrs_ents_expand(num: c_int);
    /// the message of ENTITYSIZEPROFILING_END (developer_networkentities 2)
    fn xrs_ents_sent(size: c_int, num: c_int, flags: c_int);
    /// the skeleton of an entity with room for the bones; fails if the model has another number of bones
    fn xrs_ents_skeleton(number: c_int, modelindex: c_int, numbones: c_int) -> *mut skeleton_t;
    /// room for reference entity `number`, which may move the array; adds a state to the current commit
    fn EntityFrame4_GetReferenceEntity(d: *mut entityframe4_database_t, number: c_int) -> *mut entity_state_t;
    fn EntityFrame4_AddCommitEntity(d: *mut entityframe4_database_t, s: *const entity_state_t);
    /// EntityFrame5_ExpandEdicts: moves the arrays of the database
    fn xrs_ents_expand5(d: *mut Database5, newmax: c_int);
    /// Mod_Alias_GetTagMatrix: false if there is no such tag
    fn xrs_ents_tagmatrix(model: *const model_t, frameblend: *const frameblend_t, skeleton: *const skeleton_t, tagindex: c_int, out: *mut matrix4x4_t) -> bool;
    /// calls the entity's SendEntity; its result
    fn xrs_ents_sendentity(number: c_int, sendflags: c_int) -> bool;
}

const MAX_EDICTS: c_int = 32768;
const MAX_MODELS: usize = 8192;

const ACTIVE_NOT: u8 = 0;
const ACTIVE_NETWORK: u8 = 1;

const PROTOCOL_DARKPLACES5: Protocol = 4;
const PROTOCOL_DARKPLACES6: Protocol = 3;
const PROTOCOL_NEHAHRAMOVIE: Protocol = 10;
const PROTOCOL_QUAKE: Protocol = 11;
const PROTOCOL_NEHAHRABJP: Protocol = 13;

const SVC_UPDATESTAT: u8 = 3;
const SVC_UPDATESTATUBYTE: u8 = 51;
const SVC_ENTITIES: u8 = 57;
const SVC_CSQCENTITIES: u8 = 58;

// entity_state_t.flags (one byte) and entity_render_t.flags
const RENDER_STEP: c_int = 1;
const RENDER_GLOWTRAIL: c_int = 2;
const RENDER_VIEWMODEL: c_int = 4;
const RENDER_EXTERIORMODEL: c_int = 8;
const RENDER_LOWPRECISION: c_int = 16;
const RENDER_COLORMAPPED: c_int = 32;
const RENDER_COMPLEXANIMATION: c_int = 128;

// entity_state_t.effects
const EF_BRIGHTFIELD: c_int = 1;
const EF_MUZZLEFLASH: c_int = 2;
const EF_BRIGHTLIGHT: c_int = 4;
const EF_DIMLIGHT: c_int = 8;
const EF_NODRAW: c_int = 16;
const EF_ADDITIVE: c_int = 32;
const EF_BLUE: c_int = 64;
const EF_RED: c_int = 128;
const EF_NOGUNBOB: c_int = 256;
const EF_FULLBRIGHT: c_int = 512;
const EF_NOSHADOW: c_int = 4096;
const EF_NODEPTHTEST: c_int = 8192;
const EF_RESTARTANIM_BIT: c_int = 1048576;
const EF_TELEPORT_BIT: c_int = 2097152;

/// a cleared state. (`internaleffects` and the fields only a server fills are 0 as well.)
pub const DEFAULT: entity_state_t = entity_state_t {
    time: 0.0,
    netcenter: [0.0; 3],
    origin: [0.0; 3],
    angles: [0.0; 3],
    effects: 0,
    customizeentityforclient: 0,
    number: 0,
    modelindex: 0,
    frame: 0,
    tagentity: 0,
    specialvisibilityradius: 0,
    viewmodelforclient: 0,
    exteriormodelforclient: 0,
    nodrawtoclient: 0,
    drawonlytoclient: 0,
    traileffectnum: 0,
    light: [0; 4],
    active: ACTIVE_NOT,
    lightstyle: 0,
    lightpflags: 0,
    colormap: 0,
    skin: 0,
    alpha: 255,
    scale: 16,
    glowsize: 0,
    glowcolor: 254,
    flags: 0,
    internaleffects: 0,
    tagindex: 0,
    colormod: [32; 3],
    glowmod: [32; 3],
    framegroupblend: [framegroupblend_t { frame: 0, lerp: 0.0, start: 0.0 }; 4],
    skeletonobject: skeleton_t { model: core::ptr::null(), relativetransforms: core::ptr::null_mut() },
};

/// Whether an entity of the server's program has a SendEntity function, so that CSQC networks it.
///
/// # Safety
/// `prog` is the server's program, with an edict `num`.
#[inline(always)]
unsafe fn has_sendentity(prog: *const prvm_prog_t, num: c_int) -> bool {
    let ofs = (*prog).fieldoffsets.SendEntity;
    // the program always has the field (the engine adds it), so this is only a guard
    ofs >= 0 && *(*(*prog).edicts.offset(num as isize)).fields.ip.offset(ofs as isize) != 0
}

/// The states to send, from the C's array of pointers.
///
/// # Safety
/// `states` has `num` pointers to states that stay as they are for 'a.
#[inline(always)]
unsafe fn state_list<'a>(states: *const *const entity_state_t, num: c_int) -> &'a [&'a entity_state_t] {
    if num <= 0 {
        &[]
    } else {
        core::slice::from_raw_parts(states as *const &entity_state_t, num as usize)
    }
}

/// The console line about an update sent, if asked for (ENTITYSIZEPROFILING_START and _END).
#[inline(always)]
unsafe fn sent(developer: c_int, msg: &sizebuf_t, startsize: c_int, num: c_int, flags: c_uint) {
    if developer >= 2 {
        xrs_ents_sent(msg.cursize.wrapping_sub(startsize), num, flags as c_int);
    }
}

/// Makes room for a live entity up to number `num` in cl.entities, which may move.
///
/// # Safety
/// `cl` is the client's state.
#[inline(always)]
unsafe fn ensure_entity(cl: *mut client_state_t, num: c_int) {
    if (*cl).num_entities <= num {
        (*cl).num_entities = num + 1;
        if num >= (*cl).max_entities {
            xrs_ents_expand(num);
        }
    }
}

// the C's bound, min and max for floats: what they do with NaN is part of the result
#[inline(always)]
pub(crate) fn boundf(min: f32, num: f32, max: f32) -> f32 {
    if num >= min {
        if num < max {
            num
        } else {
            max
        }
    } else {
        min
    }
}
#[inline(always)]
pub(crate) fn boundd(min: f64, num: f64, max: f64) -> f64 {
    if num >= min {
        if num < max {
            num
        } else {
            max
        }
    } else {
        min
    }
}
