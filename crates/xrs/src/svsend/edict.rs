// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/progsvm.h, sv_main.c and sv_phys.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Entities and globals of the server's program: the PRVM_serveredict* and PRVM_serverglobal* macros.
//!
//! An accessor gives the address of the field as it is now. It is only good until the next call into QuakeC.

use super::engine::*;
use super::types::MAX_MODELS;
use super::num::int;
use crate::sys::{edict_engineprivate_s, model_t, prvm_edict_t, prvm_prog_t};
use core::ffi::{c_char, c_int, CStr};
use core::mem::size_of;
use core::ptr::null_mut;

pub type V3 = [f32; 3];

/// SVVM_prog
#[inline(always)]
pub fn prog() -> *mut prvm_prog_t {
    (&raw mut prvm_prog_list).cast()
}

/// `prvm_edict_t *`
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ed(pub *mut prvm_edict_t);

macro_rules! fields {
    ($($ty:ty: $($name:ident)*;)*) => { $($(
        #[inline(always)]
        pub unsafe fn $name(self) -> *mut $ty {
            (*self.0).fields.fp.offset((*prog()).fieldoffsets.$name as isize).cast()
        }
    )*)* };
}

/// Every method needs an edict of the server's program (free ones have fields too).
#[allow(clippy::missing_safety_doc, non_snake_case)]
impl Ed {
    fields! {
        f32: SendFlags Version alpha ammo_cells ammo_nails ammo_rockets ammo_shells armorvalue button0 button10 button11 button12 button13
             button14 button15 button16 button2 button3 button4 button5 button6 button7 button8 button9 buttonchat buttonuse clientcolors
             colormap currentammo cursor_active disableclientprediction dmg_save dmg_take effects fixangle flags frags frame frame1time
             frame2 frame2time frame3 frame3time frame4 frame4time fullbright glow_color glow_size glow_trail gravity health idealpitch
             impulse items items2 lerpfrac lerpfrac3 lerpfrac4 light_lev modelflags modelindex movetype pflags ping ping_movementloss
             ping_packetloss renderamt scale sendcomplexanimation skeletonindex skin solid sounds style tag_index teleport_time
             traileffectnum viewzoom waterlevel weapon weaponframe;
        V3: angles color colormod cursor_screen cursor_trace_endpos cursor_trace_start glowmod maxs mins movedir movement origin punchangle
            punchvector v_angle velocity view_ofs;
        // strings, entities, functions
        c_int: SendEntity camera_transform clientcamera cursor_trace_ent customizeentityforclient dmg_inflictor drawonlytoclient
               exteriormodeltoclient message model netname nodrawtoclient playermodel playerskin tag_entity viewmodelforclient weaponmodel;
    }

    #[inline(always)]
    pub unsafe fn free(self) -> bool {
        (*self.0).free
    }
    /// ent->priv.server
    #[inline(always)]
    pub unsafe fn private(self) -> *mut edict_engineprivate_s {
        (*self.0).priv_.server
    }
    /// PRVM_EDICT_TO_PROG, PRVM_NUM_FOR_EDICT
    #[inline(always)]
    pub unsafe fn num(self) -> c_int {
        ((self.0 as isize).wrapping_sub((*prog()).edicts as isize) / size_of::<prvm_edict_t>() as isize) as c_int
    }
    /// PRVM_EDICT_NUM, PRVM_PROG_TO_EDICT: ends the frame if there is no such edict
    #[inline(always)]
    pub unsafe fn of(n: c_int) -> Ed {
        let i = if (n as u32) < (*prog()).max_edicts as u32 { n as u32 } else { bad_number(n) };
        Ed((*prog()).edicts.add(i as usize))
    }
    #[inline(always)]
    pub unsafe fn world() -> Ed {
        Ed((*prog()).edicts)
    }
    /// SV_GetModelFromEdict
    #[inline(always)]
    pub unsafe fn model_of(self) -> *mut model_t {
        if self.0.is_null() || self.free() { null_mut() } else { model_by_index(int(*self.modelindex())) }
    }
    /// the middle of its box in the world, summed up in double as in the C's `origin + 0.5 * (mins + maxs)`
    #[inline(always)]
    pub unsafe fn middle(self, i: usize) -> f32 {
        ((*self.origin())[i] as f64 + 0.5 * ((*self.mins())[i] + (*self.maxs())[i]) as f64) as f32
    }
}

#[cold]
unsafe fn bad_number(n: c_int) -> u32 {
    PRVM_EDICT_NUM_ERROR(prog(), n as u32, c"svsend".as_ptr(), 0)
}

/// SV_GetModelByIndex
#[inline(always)]
pub unsafe fn model_by_index(i: c_int) -> *mut model_t {
    if i > 0 && i < MAX_MODELS as c_int { sv.models[i as usize] } else { null_mut() }
}

/// PRVM_GetString, with the program's constant strings looked up here
#[inline(always)]
pub unsafe fn string(num: c_int) -> *const c_char {
    let p = prog();
    if num >= 0 && num < (*p).stringssize { (*p).strings.offset(num as isize) } else { PRVM_GetString(p.cast(), num) }
}

/// The program's globals
#[allow(clippy::missing_safety_doc, non_snake_case)]
pub mod global {
    use super::*;

    macro_rules! globals {
        ($($ty:ty: $($name:ident)*;)*) => { $($(
            #[inline(always)]
            pub unsafe fn $name() -> *mut $ty {
                at((*prog()).globaloffsets.$name)
            }
        )*)* };
    }
    globals! {
        f32: found_secrets frametime killed_monsters serverflags time total_monsters total_secrets;
        V3: trace_endpos;
        [f32; super::super::types::NUM_SPAWN_PARMS]: parm1;
        c_int: SV_InitCmd other self_;
    }

    /// pr_comp.h
    pub const RETURN: c_int = 1;
    pub const PARM0: c_int = 4;
    pub const PARM1: c_int = 7;

    /// PRVM_G_FLOAT, PRVM_G_VECTOR, PRVM_G_INT
    #[inline(always)]
    pub unsafe fn at<T>(ofs: c_int) -> *mut T {
        (*prog()).globals.fp.offset(ofs as isize).cast()
    }
}

/// Runs a function of the program. Afterwards everything may have changed.
#[inline(always)]
pub unsafe fn execute(func: c_int, missing: &CStr) {
    if let Some(f) = (*prog()).ExecuteProgram {
        f(prog(), func as u32, missing.as_ptr());
    }
}

/// Sets self and the time, and runs a function of the program.
#[inline(always)]
pub unsafe fn execute_for(ent: c_int, func: c_int, missing: &CStr) {
    *global::time() = sv.time as f32;
    *global::self_() = ent;
    execute(func, missing);
}
