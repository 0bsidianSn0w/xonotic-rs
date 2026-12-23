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

use super::particles::{Spawner, Theme};
pub(super) use crate::cltrace::c_int as float_to_int;
use crate::matrix::Matrix4x4;
use crate::sys::{client_state_t, cvar_s, entity_render_t, frameblend_t, framegroupblend_t, matrix4x4_t, model_t, msurface_t, prvm_edict_t, prvm_prog_s, sizebuf_t, skeleton_t};
use core::ffi::{c_char, c_int, c_void, CStr};

pub type Prog = prvm_prog_s;
pub type Vec3 = [f32; 3];

pub const OFS_RETURN: usize = 1;
pub const PARM0: usize = 4;
pub const PARM1: usize = 7;
pub const PARM2: usize = 10;
pub const PARM3: usize = 13;
pub const PARM4: usize = 16;
pub const PARM5: usize = 19;
pub const MAX_EDICTS: usize = 32768;
pub const MAX_MODELS: usize = 8192;

/// xrs_clvm_env_t of engine/xrs_clvm.h
#[repr(C)]
pub struct Env {
    pub cl: *mut client_state_t,
    /// CLVM_prog, the client's own program (the menu's uses some of the builtins)
    pub prog: *mut Prog,
    /// cls.protocol, cls.servermovesequence, cl_message, host.realtime
    pub protocol: *const c_int,
    pub servermovesequence: *const c_int,
    pub message: *mut sizebuf_t,
    pub realtime: *const f64,

    // r_refdef.scene
    pub numentities: *mut c_int,
    pub maxentities: *const c_int,
    pub entities: *const *mut *mut entity_render_t,
    // r_refdef.view
    pub viewmatrix: *const Matrix4x4,
    /// x, y, z, width, height, depth
    pub viewrect: *mut [c_int; 6],
    pub frustum: *mut [f32; 2],
    pub ortho: *mut [f32; 2],
    pub useperspective: *mut c_int,
    pub isoverlay: *mut bool,
    pub ismain: *const bool,
    pub quality: *mut f32,
    /// r_refdef: density, red, green, blue, alpha, start, end, height, fadedepth
    pub fog: *mut [f32; 9],
    /// vid.mode.width
    pub vidwidth: *const c_int,
    pub pantscolormap: *const [[u8; 3]; 16],
    pub shirtcolormap: *const [[u8; 3]; 16],
    pub spawner: *mut Spawner,

    pub vid_conwidth: *const cvar_s,
    pub vid_conheight: *const cvar_s,
    pub v_flipped: *const cvar_s,
    pub r_drawworld: *const cvar_s,
    pub r_fullbright: *const cvar_s,
    pub r_lerpsprites: *const cvar_s,
    pub r_lerpmodels: *const cvar_s,
    pub developer_extra: *const cvar_s,
    pub csqc_lowres: *const cvar_s,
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
    /// Con_Printf's warning if it had to cut: dp__strlcpy(dst, src, size, function, line)
    pub strlcpy: unsafe extern "C" fn(*mut c_char, *const c_char, usize, *const c_char, u32) -> usize,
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
    /// Mod_Alias_GetTagIndexForName
    pub tagindex: unsafe extern "C" fn(*const model_t, u32, *const c_char) -> c_int,
    /// World_EntitiesInBox in cl.world
    pub entities_in_box: unsafe extern "C" fn(*const f32, *const f32, c_int, *mut *mut prvm_edict_t) -> c_int,
    /// DrawQ_RecalcView, CSQC_R_RecalcView
    pub recalc_draw: unsafe extern "C" fn(),
    pub recalc_view: unsafe extern "C" fn(),
    pub invert_full: unsafe extern "C" fn(*mut matrix4x4_t, *const matrix4x4_t) -> c_int,
    /// CL_Mesh_UI, CL_Mesh_Scene
    pub mesh_ui: unsafe extern "C" fn() -> *mut model_t,
    pub mesh_scene: unsafe extern "C" fn() -> *mut model_t,
    /// Mod_Mesh_AddSurface(Mod_Mesh_GetTexture(name, drawflags, TEXF_ALPHA, materialflags))
    pub mesh_surface: unsafe extern "C" fn(*mut model_t, *const c_char, c_int, c_int) -> *mut msurface_t,
    /// VM_InitParticleSpawner
    pub spawner_init: unsafe extern "C" fn(*mut Prog, c_int),
    /// CL_NewParticle from a theme at `org` moving with `dir`, and its delayedspawn if there is one; false if there is
    /// no room
    pub new_particle: unsafe extern "C" fn(*const Theme, *const f32, *const f32, *const f32) -> bool,
}

extern "C" {
    static xrs_clvm_env: Env;
}

#[inline(always)]
pub fn env() -> &'static Env {
    // SAFETY: the engine's constant table
    unsafe { &*core::ptr::addr_of!(xrs_clvm_env) }
}

/// cvar->integer != 0
///
/// # Safety
/// one of the cvars in `Env`
#[inline(always)]
pub unsafe fn on(cvar: *const cvar_s) -> bool {
    (*cvar).integer != 0
}

/// A program while one of its builtins runs. All of its functions read or write where the program's offsets say, so
/// they are unsafe: the program is loaded.
#[derive(Clone, Copy)]
pub struct Vm(pub *mut Prog);

/// a pointer to a field of an edict (PRVM_clientedictfloat and the like): `field!(vm, ed, origin)`
macro_rules! field {
    ($vm:expr, $ed:expr, $name:ident) => {
        (*$ed).fields.fp.offset((*$vm.0).fieldoffsets.$name as isize)
    };
}
/// a pointer to a named global (PRVM_clientglobalfloat and the like)
macro_rules! global {
    ($vm:expr, $name:ident) => {
        (*$vm.0).globals.fp.offset((*$vm.0).globaloffsets.$name as isize)
    };
}
/// PRVM_EDICT_NUM: the edict of a number from the program, which may be bad
macro_rules! edict {
    ($vm:expr, $num:expr) => {
        $vm.edict_num($num, concat!(file!(), "\0"), line!())
    };
}
/// VM_SAFEPARMCOUNT, VM_SAFEPARMCOUNTRANGE
macro_rules! parms {
    ($vm:expr, $name:literal, $n:literal) => {
        if (*$vm.0).argc != $n {
            $vm.error()(concat!($name, " wrong parameter count %i (", $n, " expected ) !\0").as_ptr() as *const core::ffi::c_char, (*$vm.0).argc);
        }
    };
    ($vm:expr, $name:literal, $min:literal, $max:literal) => {
        if (*$vm.0).argc < $min || (*$vm.0).argc > $max {
            $vm.error()(concat!($name, " wrong parameter count %i (", $min, " to ", $max, " expected ) !\0").as_ptr() as *const core::ffi::c_char, (*$vm.0).argc);
        }
    };
}
/// VM_Warning
macro_rules! warning {
    ($vm:expr, $text:literal $(, $arg:expr)*) => {
        (env().warning)($vm.0, $text.as_ptr() $(, $arg)*)
    };
}
pub(super) use {edict, field, global, parms, warning};

impl Vm {
    /// PRVM_G_FLOAT
    #[inline(always)]
    pub unsafe fn float(self, ofs: usize) -> f32 {
        *(*self.0).globals.fp.add(ofs)
    }
    /// (int)PRVM_G_FLOAT
    #[inline(always)]
    pub unsafe fn float_int(self, ofs: usize) -> c_int {
        float_to_int(self.float(ofs))
    }
    #[inline(always)]
    pub unsafe fn int(self, ofs: usize) -> c_int {
        *(*self.0).globals.ip.add(ofs)
    }
    #[inline(always)]
    pub unsafe fn vector(self, ofs: usize) -> Vec3 {
        get3((*self.0).globals.fp.add(ofs))
    }
    #[inline(always)]
    pub unsafe fn string(self, ofs: usize) -> *const c_char {
        (env().get_string)(self.0, self.int(ofs))
    }
    #[inline(always)]
    pub unsafe fn return_float(self, v: f32) {
        *(*self.0).globals.fp.add(OFS_RETURN) = v;
    }
    #[inline(always)]
    pub unsafe fn return_int(self, v: c_int) {
        *(*self.0).globals.ip.add(OFS_RETURN) = v;
    }
    #[inline(always)]
    pub unsafe fn return_vector(self, v: Vec3) {
        set3((*self.0).globals.fp.add(OFS_RETURN), v);
    }
    #[inline(always)]
    pub unsafe fn argc(self) -> c_int {
        (*self.0).argc
    }
    /// prog->error_cmd, which does not return
    #[inline(always)]
    pub unsafe fn error(self) -> unsafe extern "C" fn(*const c_char, ...) -> ! {
        match (*self.0).error_cmd {
            Some(f) => f,
            // every program has one
            None => std::process::abort(),
        }
    }
    #[inline(always)]
    pub unsafe fn edict_num(self, num: c_int, file: &'static str, line: u32) -> *mut prvm_edict_t {
        let mut num = num as u32;
        if num >= (*self.0).max_edicts as u32 {
            num = bad_edict(self.0, num, file, line);
        }
        (*self.0).edicts.add(num as usize)
    }
    /// PRVM_NUM_FOR_EDICT
    #[inline(always)]
    pub unsafe fn num_for(self, ed: *const prvm_edict_t) -> c_int {
        ed.offset_from((*self.0).edicts) as c_int
    }
    /// calls a function of the program with an edict as `self`, which it then has as before
    #[inline(always)]
    pub unsafe fn call_with_self(self, ed: *mut prvm_edict_t, function: c_int, error: &'static CStr) {
        let before = *global!(self, self_).cast::<c_int>();
        *global!(self, self_).cast::<c_int>() = self.num_for(ed);
        self.execute(function, error);
        *global!(self, self_).cast::<c_int>() = before;
    }
    /// prog->ExecuteProgram
    #[inline(always)]
    pub unsafe fn execute(self, function: c_int, error: &'static CStr) {
        if let Some(f) = (*self.0).ExecuteProgram {
            f(self.0, function as u32, error.as_ptr());
        }
    }
    /// v_forward, v_right and v_up as the columns of a matrix that go forward, left and up
    #[inline(always)]
    pub unsafe fn directions(self) -> [Vec3; 3] {
        [get3(global!(self, v_forward)), get3(global!(self, v_right)).map(|x| -x), get3(global!(self, v_up))]
    }
    /// v_forward, v_right and v_up from a matrix; its origin
    #[inline(always)]
    pub unsafe fn set_directions(self, m: &Matrix4x4) -> Vec3 {
        let [forward, left, up, origin] = columns(m);
        set3(global!(self, v_forward), forward);
        set3(global!(self, v_right), left.map(|x| -x));
        set3(global!(self, v_up), up);
        origin
    }
}

#[cold]
#[inline(never)]
unsafe fn bad_edict(prog: *mut Prog, num: u32, file: &'static str, line: u32) -> u32 {
    (env().edict_error)(prog, num, file.as_ptr() as *const c_char, line as c_int)
}

/// # Safety
/// `p` points to three floats
#[inline(always)]
pub unsafe fn get3(p: *const f32) -> Vec3 {
    [*p, *p.add(1), *p.add(2)]
}
/// # Safety
/// `p` points to three floats
#[inline(always)]
pub unsafe fn set3(p: *mut f32, v: Vec3) {
    *p = v[0];
    *p.add(1) = v[1];
    *p.add(2) = v[2];
}

/// Matrix4x4_ToVectors: forward, left, up, origin
#[inline(always)]
pub fn columns(m: &Matrix4x4) -> [Vec3; 4] {
    core::array::from_fn(|c| [m.m[0][c], m.m[1][c], m.m[2][c]])
}
/// Matrix4x4_FromVectors
#[inline(always)]
pub fn from_columns([x, y, z]: [Vec3; 3], t: Vec3) -> Matrix4x4 {
    let row = |i: usize| [x[i], y[i], z[i], t[i]];
    Matrix4x4 { m: [row(0), row(1), row(2), [0.0, 0.0, 0.0, 1.0]] }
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

/// reads the cache line at `p` ahead of time; `p` may be anything
#[inline(always)]
pub fn prefetch<T>(p: *const T) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: a hint, which can't fault
    unsafe {
        core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(p as *const i8)
    };
    #[cfg(not(target_arch = "x86_64"))]
    let _ = p;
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
