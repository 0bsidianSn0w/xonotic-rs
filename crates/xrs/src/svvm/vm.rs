// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/svvm_cmds.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The table of what the server's builtins use from the engine. The rest is as for the common builtins (vmcmds/vm.rs).

pub(super) use crate::vmcmds::vm::*;
use crate::sys::{cvar_s, model_t, prvm_edict_t};
use core::ffi::{c_int, c_uchar};

/// customstat_t: a field that is sent to the clients
#[repr(C)]
pub struct CustomStat {
    /// 0 unused, 1 string, 2 number as an integer, 8 number as it is
    pub kind: c_uchar,
    pub field: c_int,
}

/// xrs_svvm_env_t of engine/xrs_svvm.h
#[repr(C)]
pub struct Server {
    /// sv.models, sv.time
    pub models: *const *mut model_t,
    pub time: *const f64,
    pub customstats: *const CustomStat,
    pub customstats_last: *const c_int,

    pub blowupfallenzombies: *const cvar_s,
    pub findradiusdistancetobox: *const cvar_s,
    pub supporttagscale: *const cvar_s,
    pub viewmodel_scale: *const cvar_s,

    pub entities_in_box: unsafe extern "C" fn(*const f32, *const f32, c_int, *mut *mut prvm_edict_t) -> c_int,
    /// SV_GetPitchSign
    pub pitchsign: unsafe extern "C" fn(*mut Prog, *mut prvm_edict_t) -> c_int,
}

extern "C" {
    static xrs_svvm_env: Server;
}

#[inline(always)]
pub fn server() -> &'static Server {
    // SAFETY: the engine's constant table
    unsafe { &*core::ptr::addr_of!(xrs_svvm_env) }
}

const MAX_MODELS: c_int = 8192;

/// SV_GetModelByIndex
#[inline(always)]
pub unsafe fn model_by_index(index: c_int) -> *mut model_t {
    if index > 0 && index < MAX_MODELS {
        *server().models.add(index as usize)
    } else {
        core::ptr::null_mut()
    }
}

/// SV_GetModelFromEdict
#[inline(always)]
pub unsafe fn model_of(vm: Vm, ed: *const prvm_edict_t) -> *mut model_t {
    if (*ed).free {
        return core::ptr::null_mut();
    }
    model_by_index(float_to_int(*field!(vm, ed, modelindex)))
}

/// The three calls that bring the animation of an edict up to date in its private part. Safe to leave out if they
/// were just done, but for the messages with developer_extra.
#[inline(always)]
pub unsafe fn update_animation(vm: Vm, ed: *mut prvm_edict_t, model: *const model_t) {
    let p = (*ed).priv_.server;
    (*p).framegroupblend = framegroupblend(vm, ed);
    let blend = &raw mut (*p).frameblend;
    (env().frameblend)(blend.cast(), (&raw const (*p).framegroupblend).cast(), model, *server().time);
    if !skeleton_is_current(vm, ed, model) {
        (env().update_skeleton)(vm.0, ed, model, blend.cast());
    }
}
