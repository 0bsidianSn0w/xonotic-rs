// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/clvm_cmds.c and csprogs.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Access to a program: its globals and parameters, the fields of its edicts, its strings and its errors; and the table
//! of what these modules use from the engine.

use crate::matrix::Matrix4x4;
pub(super) use crate::qcvm::*;
use crate::sys::{client_state_t, cvar_s, entity_render_t, frameblend_t, framegroupblend_t, model_t, msurface_t, prvm_edict_t, sizebuf_t, skeleton_t};
use core::ffi::{c_char, c_int, c_void};

pub const MAX_MODELS: usize = 8192;

/// xrs_clvm_env_t of engine/xrs_clvm.h
#[repr(C)]
pub struct Env {
    pub cl: *mut client_state_t,
    /// CLVM_prog, the client's own program (the menu's uses some of the builtins)
    pub prog: *mut Prog,
    /// cls.protocol, cls.servermovesequence, cl_message, host.realtime
    pub protocol: *const c_int,
    pub servermovesequence: *const u32,
    pub message: *mut sizebuf_t,
    pub realtime: *const f64,

    // r_refdef.scene
    pub numentities: *mut c_int,
    pub maxentities: *const c_int,
    pub entities: *const *mut *mut entity_render_t,
    /// r_refdef.view.matrix
    pub viewmatrix: *const Matrix4x4,
    pub pantscolormap: *const [[u8; 3]; 16],
    pub shirtcolormap: *const [[u8; 3]; 16],

    pub r_fullbright: *const cvar_s,
    pub r_lerpsprites: *const cvar_s,
    pub r_lerpmodels: *const cvar_s,
    pub developer_extra: *const cvar_s,
    pub nocullface: *const cvar_s,
    pub cl_noplayershadow: *const cvar_s,
    pub blowupfallenzombies: *const cvar_s,
    pub findradiusdistancetobox: *const cvar_s,
    pub supporttagscale: *const cvar_s,
    pub statehash: *const cvar_s,

    pub get_string: unsafe extern "C" fn(*mut Prog, c_int) -> *const c_char,
    pub set_tempstring: unsafe extern "C" fn(*mut Prog, *const c_char, usize) -> c_int,
    pub warning: unsafe extern "C" fn(*mut Prog, *const c_char, ...),
    pub dprintf: unsafe extern "C" fn(*const c_char, ...),
    /// PRVM_EDICT_NUM_ERROR: does not return
    pub edict_error: unsafe extern "C" fn(*mut Prog, u32, *const c_char, c_int) -> u32,
    pub host_error: unsafe extern "C" fn(*const c_char, ...) -> !,
    pub edict_alloc: unsafe extern "C" fn(*mut Prog) -> *mut prvm_edict_t,
    /// Mem_Realloc: pool, data, size
    pub realloc: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void,
    pub dirtytime: unsafe extern "C" fn() -> f64,
    pub read_short: unsafe extern "C" fn(*mut sizebuf_t) -> c_int,
    /// CSQC_RelinkAllEntities, CL_NewTempEntity, CL_UpdateRenderEntity
    pub relink: unsafe extern "C" fn(c_int),
    pub new_temp_entity: unsafe extern "C" fn(f64) -> *mut entity_render_t,
    pub update_render_entity: unsafe extern "C" fn(*mut entity_render_t),
    /// VM_FrameBlendFromFrameGroupBlend, VM_UpdateEdictSkeleton
    pub frameblend: unsafe extern "C" fn(*mut frameblend_t, *const framegroupblend_t, *const model_t, f64),
    pub update_skeleton: unsafe extern "C" fn(*mut Prog, *mut prvm_edict_t, *const model_t, *const frameblend_t),
    /// World_EntitiesInBox in cl.world
    pub entities_in_box: unsafe extern "C" fn(*const f32, *const f32, c_int, *mut *mut prvm_edict_t) -> c_int,
    /// CSQC_R_RecalcView
    pub recalc_view: unsafe extern "C" fn(),
    /// Mod_Mesh_AddSurface(Mod_Mesh_GetTexture(name, drawflags, TEXF_ALPHA, materialflags))
    pub mesh_surface: unsafe extern "C" fn(*mut model_t, *const c_char, c_int, c_int) -> *mut msurface_t,
}

extern "C" {
    static xrs_clvm_env: Env;
}

#[inline(always)]
pub fn env() -> &'static Env {
    // SAFETY: the engine's constant table
    unsafe { &*core::ptr::addr_of!(xrs_clvm_env) }
}

/// what of a program needs the table
pub trait Host {
    /// PRVM_G_STRING
    unsafe fn string(self, ofs: usize) -> *const c_char;
    unsafe fn edict_num(self, num: c_int, file: &'static str, line: u32) -> *mut prvm_edict_t;
}

impl Host for Vm {
    #[inline(always)]
    unsafe fn string(self, ofs: usize) -> *const c_char {
        (env().get_string)(self.0, self.int(ofs))
    }
    #[inline(always)]
    unsafe fn edict_num(self, num: c_int, file: &'static str, line: u32) -> *mut prvm_edict_t {
        let mut num = num as u32;
        if num >= (*self.0).max_edicts as u32 {
            num = bad_edict(self.0, num, file, line);
        }
        (*self.0).edicts.add(num as usize)
    }
}

#[cold]
#[inline(never)]
unsafe fn bad_edict(prog: *mut Prog, num: u32, file: &'static str, line: u32) -> u32 {
    (env().edict_error)(prog, num, file.as_ptr() as *const c_char, line as c_int)
}

/// CL_GetModelByIndex
#[inline(always)]
pub unsafe fn model_by_index(index: c_int) -> *mut model_t {
    let cl = env().cl;
    if index > 0 && (index as usize) < MAX_MODELS {
        *(&raw const (*cl).model_precache).cast::<*mut model_t>().add(index as usize)
    } else if index < 0 && (!index as usize) < MAX_MODELS {
        // from the program itself: -1 is the first
        *(&raw const (*cl).csqc_model_precache).cast::<*mut model_t>().add(!index as usize)
    } else {
        core::ptr::null_mut()
    }
}

/// CL_GetModelFromEdict, which always looks where the client's program has the field
#[inline(always)]
pub unsafe fn model_of(ed: *const prvm_edict_t) -> *mut model_t {
    if (*ed).free {
        return core::ptr::null_mut();
    }
    model_by_index(float_to_int(*field!(Vm(env().prog), ed, modelindex)))
}

/// VM_UpdateEdictSkeleton. Nearly no edict has a skeleton of the game's or changes its model, and then there is nothing
/// to do.
#[inline(always)]
pub unsafe fn update_skeleton(vm: Vm, ed: *mut prvm_edict_t, model: *const model_t) {
    let skeleton: *const skeleton_t = &raw const (*(*ed).priv_.server).skeleton;
    if (*skeleton).model == model && (*skeleton).relativetransforms.is_null() && (model.is_null() || (*model).num_bones == 0 || float_to_int(*field!(vm, ed, skeletonindex)) <= 0) {
        return;
    }
    (env().update_skeleton)(vm.0, ed, model, &raw const (*(*ed).priv_.server).frameblend as *const frameblend_t);
}

/// VM_GenerateFrameGroupBlend: which animations an edict has, and how much of each
#[inline(always)]
pub unsafe fn framegroupblend(vm: Vm, ed: *const prvm_edict_t) -> [framegroupblend_t; 4] {
    let lerp = [*field!(vm, ed, lerpfrac), *field!(vm, ed, lerpfrac3), *field!(vm, ed, lerpfrac4)];
    let g = |frame: *const f32, start: *const f32, lerp: f32| framegroupblend_t { frame: float_to_int(*frame), lerp, start: *start as f64 };
    [
        // what the others leave
        g(field!(vm, ed, frame), field!(vm, ed, frame1time), 1.0 - lerp[0] - lerp[1] - lerp[2]),
        g(field!(vm, ed, frame2), field!(vm, ed, frame2time), lerp[0]),
        g(field!(vm, ed, frame3), field!(vm, ed, frame3time), lerp[1]),
        g(field!(vm, ed, frame4), field!(vm, ed, frame4time), lerp[2]),
    ]
}

/// XRS_BLEND_FLAGS() of engine/xrs_ents.h, for xrs_frameblend
#[inline(always)]
pub unsafe fn blend_flags() -> c_int {
    on(env().r_lerpsprites) as c_int | (on(env().r_lerpmodels) as c_int) << 1 | (on(env().developer_extra) as c_int) << 2
}

/// The three calls that bring the animation of an edict up to date in its private part. Safe to leave out if they
/// were just done, but for the messages with developer_extra.
#[inline(always)]
pub unsafe fn update_animation(vm: Vm, ed: *mut prvm_edict_t, model: *const model_t) {
    let p = (*ed).priv_.server;
    (*p).framegroupblend = framegroupblend(vm, ed);
    (env().frameblend)((&raw mut (*p).frameblend).cast(), (&raw const (*p).framegroupblend).cast(), model, (*env().cl).time);
    update_skeleton(vm, ed, model);
}
