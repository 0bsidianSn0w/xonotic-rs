// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), bones_was_here, David Knapp (Cloudwalk) and dresk
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_phys.c of DarkPlaces; the original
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
use super::math::{int, V3};
use crate::sys::{edict_engineprivate_s, model_t, prvm_edict_t, prvm_prog_t};
use core::ffi::{c_int, CStr};
use core::mem::size_of;
use core::ptr::null_mut;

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
#[allow(clippy::missing_safety_doc)]
impl Ed {
    fields! {
        f32: bouncefactor bouncestop clipgroup dphitcontentsmask fixangle flags frame gravity ideal_yaw ltime modelindex movetype nextthink
             solid waterlevel watertype;
        V3: absmax absmin angles avelocity maxs mins oldorigin origin punchangle v_angle velocity view_ofs;
        // strings, entities, functions
        c_int: aiment blocked classname contentstransition enemy goalentity groundentity movetypesteplandevent owner think touch;
    }

    /// flags as the C uses them
    #[inline(always)]
    pub unsafe fn int_flags(self) -> i32 {
        int(*self.flags())
    }
    #[inline(always)]
    pub unsafe fn on_ground(self) -> bool {
        self.int_flags() & super::FL_ONGROUND != 0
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
    /// PRVM_EDICT_NUM, PRVM_PROG_TO_EDICT. `line` is the caller's in the C, for the error message.
    #[inline(always)]
    pub unsafe fn of(n: c_int, line: c_int) -> Ed {
        let i = if (n as u32) < (*prog()).max_edicts as u32 { n as u32 } else { bad_number(n, line) };
        Ed((*prog()).edicts.add(i as usize))
    }
    #[inline(always)]
    pub unsafe fn world() -> Ed {
        Ed((*prog()).edicts)
    }
    #[inline(always)]
    pub unsafe fn is_world(self) -> bool {
        self == Ed::world()
    }
    /// PRVM_NEXT_EDICT
    #[inline(always)]
    pub fn next(self) -> Ed {
        Ed(self.0.wrapping_add(1))
    }
    /// the class name for a message
    pub unsafe fn classname_str(self) -> *const core::ffi::c_char {
        PRVM_GetString(prog().cast(), *self.classname())
    }
    /// SV_GetModelFromEdict
    #[inline(always)]
    pub unsafe fn model(self) -> *mut model_t {
        if self.free() { null_mut() } else { model_by_index(int(*self.modelindex())) }
    }
}

#[cold]
unsafe fn bad_number(n: c_int, line: c_int) -> u32 {
    PRVM_EDICT_NUM_ERROR(prog(), n as u32, c"sv_phys.c".as_ptr(), line)
}

/// SV_GetModelByIndex
#[inline(always)]
pub unsafe fn model_by_index(i: i32) -> *mut model_t {
    if i > 0 && i < super::MAX_MODELS { *xrs_svphys_env.models.add(i as usize) } else { null_mut() }
}

/// The program's globals
#[allow(clippy::missing_safety_doc)]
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
        f32: force_retouch frametime time trace_allsolid trace_dphitcontents trace_dphitq3surfaceflags trace_dpstartcontents trace_fraction
             trace_inopen trace_inwater trace_plane_dist trace_startsolid;
        V3: trace_endpos trace_plane_normal;
        c_int: other self_ trace_dphittexturename trace_ent;
    }

    /// pr_comp.h
    pub const RETURN: c_int = 1;
    pub const PARM0: c_int = 4;
    pub const PARM1: c_int = 7;

    /// PRVM_G_FLOAT, PRVM_G_VECTOR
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

/// self and other while touch functions run: put back afterwards
pub struct SelfOther(c_int, c_int);
impl SelfOther {
    #[inline(always)]
    pub unsafe fn save() -> SelfOther {
        SelfOther(*global::self_(), *global::other())
    }
    #[inline(always)]
    pub unsafe fn restore(&self) {
        *global::self_() = self.0;
        *global::other() = self.1;
    }
}
