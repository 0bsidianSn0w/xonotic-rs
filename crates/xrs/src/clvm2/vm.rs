// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/clvm_cmds.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What these modules use from the engine: its table `xrs_clvm2_env`, and of a program what needs the engine (strings,
//! errors). The rest of the access to a program is in `qcvm`.

use super::view::{Fog, View};
use crate::clinput::mover::Mover;
use crate::matrix::Matrix4x4;
use crate::msg::Protocol;
use crate::progs::strings;
pub(super) use crate::qcvm::*;
use crate::sys::{client_state_t, cvar_s, dp_font_t, entity_render_t, model_t, particle_t, prvm_edict_t, rtlight_t, sfx_t, sizebuf_t, trace_t};
use core::ffi::{c_char, c_int, c_uint, c_void, CStr};

/// VM_TEMPSTRING_MAXSIZE and MAX_INPUTLINE
pub const TEXT: usize = 16384;
pub const MAX_MODELS: usize = 8192;
/// LIGHTFLAG_NORMALMODE | LIGHTFLAG_REALTIMEMODE
pub const LIGHTFLAGS: c_int = 1 | 2;

/// cachepic_t, which is the engine's
#[repr(C)]
pub struct Pic([u8; 0]);

/// dp_fonts_t
#[repr(C)]
pub struct Fonts {
    pub f: *mut dp_font_t,
    pub maxsize: c_int,
}

type ParticleBox = unsafe extern "C" fn(c_int, f32, *const f32, *const f32, *const f32, *const f32, *mut c_void, c_int, bool, bool, *mut f32, *mut f32, f32);
#[rustfmt::skip]
type NewParticle = unsafe extern "C" fn(
    *const f32, u16, c_int, c_int, c_int, f32, f32, f32, f32, f32, f32, f32, f32, f32, f32, f32, f32, f32, f32, f32, f32, bool, f32, f32, c_int, c_int, c_int, c_int, c_int, f32, f32, f32, f32, *mut f32,
) -> *mut particle_t;

/// xrs_clvm2_env_t of engine/xrs_clvm2.h
#[repr(C)]
pub struct Env {
    pub cl: *mut client_state_t,
    /// CLVM_prog
    pub prog: *mut Prog,
    /// cls.protocol, cl_message, cl_readstring
    pub protocol: *const Protocol,
    pub message: *mut sizebuf_t,
    pub readstring: *mut c_char,

    /// r_refdef.view and the two copies that a frame of the program starts with and leaves
    pub view: *mut View,
    pub original_view: *mut View,
    pub main_view: *mut View,
    pub fog: *mut Fog,
    /// r_refdef.scene
    pub numentities: *mut c_int,
    pub numlights: *mut c_int,
    pub lights: *mut *mut rtlight_t,
    pub templights: *mut rtlight_t,
    pub lightmapintensity: *const f32,
    pub ambientintensity: *const f32,
    pub gun_nobob: *mut Matrix4x4,
    pub gun_withbob: *mut Matrix4x4,

    /// vid.mode
    pub width: *const c_int,
    pub height: *const c_int,
    pub fonts: *const Fonts,
    pub drawn_color: *const Vec3,
    pub com_token: *const c_char,
    pub palette: *const [[u8; 3]; 256],
    pub image_width: *const c_int,
    pub image_height: *const c_int,
    pub consoleactive: *const c_int,
    pub key_dest: *const c_int,
    pub mouse: [*const f32; 2],
    pub windowmouse: [*const f32; 2],

    pub conwidth: *const cvar_s,
    pub conheight: *const cvar_s,
    pub lowres: *const cvar_s,
    pub drawworld: *const cvar_s,
    pub flipped: *const cvar_s,
    pub yshearing: *const cvar_s,
    pub viewmodel_scale: *const cvar_s,
    pub r_fullbright: *const cvar_s,
    pub extendtraceline: *const cvar_s,
    pub extendtracebox: *const cvar_s,
    pub extendmove: *const cvar_s,
    pub stepheight: *const cvar_s,
    pub swiminbmodels: *const cvar_s,
    pub ric_gunshot: *const cvar_s,
    pub readpicture_force: *const cvar_s,

    pub set_enginestring: unsafe extern "C" fn(*mut Prog, *const c_char) -> c_int,
    pub warning: unsafe extern "C" fn(*mut Prog, *const c_char, ...),
    pub printf: unsafe extern "C" fn(*const c_char, ...),
    pub dprintf: unsafe extern "C" fn(*const c_char, ...),
    /// PRVM_EDICT_NUM_ERROR: does not return
    pub edict_error: unsafe extern "C" fn(*mut Prog, u32, *const c_char, c_int) -> u32,
    pub edict_free: unsafe extern "C" fn(*mut Prog, *mut prvm_edict_t),
    /// dp__strlcpy: to, from, size, function and line for the message
    pub strlcpy: unsafe extern "C" fn(*mut c_char, *const c_char, usize, *const c_char, c_uint) -> usize,
    pub snprintf: unsafe extern "C" fn(*mut c_char, usize, *const c_char, ...) -> c_int,
    pub parse_token: unsafe extern "C" fn(*mut *const c_char, bool) -> bool,
    pub dirtytime: unsafe extern "C" fn() -> f64,

    pub cachepic: unsafe extern "C" fn(*const c_char, c_uint) -> *mut Pic,
    pub pic_loaded: unsafe extern "C" fn(*mut Pic) -> bool,
    pub pic_width: unsafe extern "C" fn(*mut Pic) -> c_int,
    pub pic_height: unsafe extern "C" fn(*mut Pic) -> c_int,
    /// picname, width, height, pixels, textype, texflags
    pub newpic: unsafe extern "C" fn(*const c_char, c_int, c_int, *mut u8, c_int, c_int) -> *mut Pic,
    pub load_jpeg: unsafe extern "C" fn(*const u8, c_int, *mut c_int) -> *mut u8,
    pub free: unsafe extern "C" fn(*mut u8),
    /// x, y, pic, width, height, rgba, flags
    pub drawpic: unsafe extern "C" fn(f32, f32, *mut Pic, f32, f32, f32, f32, f32, f32, c_int),
    /// the same with org and angle after the size
    pub drawrotpic: unsafe extern "C" fn(f32, f32, *mut Pic, f32, f32, f32, f32, f32, f32, f32, f32, f32, c_int),
    /// x, y, pic, width, height, s t r g b a of the corners, flags
    pub drawsuperpic: unsafe extern "C" fn(f32, f32, *mut Pic, f32, f32, *const [[f32; 6]; 4], c_int),
    pub drawfill: unsafe extern "C" fn(f32, f32, f32, f32, f32, f32, f32, f32, c_int),
    /// x, y, text, maxlen, size, scale, rgba, flags, outcolor, ignorecolorcodes, font
    pub drawstring: unsafe extern "C" fn(f32, f32, *const c_char, usize, f32, f32, f32, f32, f32, f32, f32, f32, c_int, *mut c_int, bool, *const dp_font_t) -> f32,
    /// text, maxlen, size, scale, outcolor, ignorecolorcodes, font, maxwidth
    pub textwidth: unsafe extern "C" fn(*const c_char, *mut usize, f32, f32, f32, f32, *mut c_int, bool, *const dp_font_t, f32) -> f32,
    pub setcliparea: unsafe extern "C" fn(f32, f32, f32, f32),
    pub find_font: unsafe extern "C" fn(*const c_char, bool) -> *mut dp_font_t,
    /// override, file, font, scale, voffset
    pub load_font: unsafe extern "C" fn(bool, *const c_char, *mut dp_font_t, f32, f32),

    /// DrawQ_RecalcView
    pub recalc_2d: unsafe extern "C" fn(),
    /// Matrix4x4_QuakeToDuke3D: in, out, angle
    pub shear: unsafe extern "C" fn(*const Matrix4x4, *mut Matrix4x4, f64),
    /// CL_MeshEntities_Scene_Clear, CL_MeshEntities_Scene_FinalizeRenderEntity
    pub scene_clear: unsafe extern "C" fn(),
    pub scene_finalize: unsafe extern "C" fn(),
    pub update_view_entities: unsafe extern "C" fn(),
    pub update_shading: unsafe extern "C" fn(),
    /// R_RenderView: fbo, depth and color texture, x, y, width, height
    pub render_view: unsafe extern "C" fn(c_int, *mut c_void, *mut c_void, c_int, c_int, c_int, c_int),
    /// R_RTLight_Update: light, isstatic, matrix, color, style, cubemap, shadow, corona, coronasizescale, ambient, diffuse and specular scale, flags
    pub light_update: unsafe extern "C" fn(*mut rtlight_t, c_int, *mut Matrix4x4, *mut f32, c_int, *const c_char, c_int, f32, f32, f32, f32, f32, c_int),
    /// CL_GetTagMatrix
    pub tag_matrix: unsafe extern "C" fn(*mut Prog, *mut Matrix4x4, *mut prvm_edict_t, c_int, *mut f32) -> c_int,
    /// V_CalcRefdefUsing: matrix, viewangles, teleported, onground, jump, viewheight, dead, velocity
    pub calcrefdef: unsafe extern "C" fn(*const Matrix4x4, *const f32, bool, bool, bool, f32, bool, *const f32),

    pub link_edict: unsafe extern "C" fn(*mut prvm_edict_t),
    /// Mod_ForName: name, crash, checkdisk, parentname
    pub model_for_name: unsafe extern "C" fn(*const c_char, bool, bool, *const c_char) -> *mut model_t,
    pub update_render_entity: unsafe extern "C" fn(*mut entity_render_t),
    /// CL_ClientMovement_PlayerMove_Frame
    pub playermove: unsafe extern "C" fn(*mut Mover),
    /// see src/cltrace.rs
    pub trace: unsafe extern "C" fn(*mut trace_t, c_int, *const f32, *const f32, *const f32, *const f32, c_int, *mut prvm_edict_t, c_int, c_int, c_int, f32, bool, bool, *mut c_int, bool, bool),
    /// CL_GenericHitSuperContentsMask
    pub hitmask: unsafe extern "C" fn(*const prvm_edict_t) -> c_int,
    /// Mod_Q1BSP_NativeContentsFromSuperContents
    pub native_contents: unsafe extern "C" fn(c_int) -> c_int,
    /// R_CompleteLightPoint: ambient, diffuse, direction, point, flags, lightmapintensity, ambientintensity
    pub lightpoint: unsafe extern "C" fn(*mut f32, *mut f32, *mut f32, *const f32, c_int, f32, f32),
    pub sort_frags: unsafe extern "C" fn(),
    pub sorted_player: unsafe extern "C" fn(c_int) -> c_int,

    /// CL_VM_GetEntitySoundOrigin
    pub sound_origin: unsafe extern "C" fn(c_int, *mut f32) -> bool,
    pub find_sound: unsafe extern "C" fn(*const c_char) -> *mut sfx_t,
    /// S_StartSound: entity, channel, sound, origin, volume, attenuation
    pub start_sound: unsafe extern "C" fn(c_int, c_int, *mut sfx_t, *mut f32, f32, f32) -> c_int,
    /// the same with position, flags, speed
    pub start_sound_at: unsafe extern "C" fn(c_int, c_int, *mut sfx_t, *mut f32, f32, f32, f32, c_int, f32) -> c_int,
    /// CL_FindNonSolidLocation: in, out, radius
    pub nonsolid: unsafe extern "C" fn(*const f32, *mut f32, f32),
    /// CL_ParticleEffect: effect, count, origin from and to, velocity from and to, entity, color
    pub effect: unsafe extern "C" fn(c_int, f32, *const f32, *const f32, *const f32, *const f32, *mut c_void, c_int),
    /// CL_ParticleTrail, CL_ParticleBox: then spawndlight, spawnparticles, tint from and to, fade
    pub trail: ParticleBox,
    pub particle_box: ParticleBox,
    pub explosion: unsafe extern "C" fn(*const f32),
    pub explosion2: unsafe extern "C" fn(*const f32, c_int, c_int),
    /// CL_AllocLightFlash: entity, matrix, radius, rgb, decay, lifetime, cubemap, style, shadow, corona, coronasizescale, ambient, diffuse and specular scale, flags
    pub lightflash: unsafe extern "C" fn(*mut c_void, *mut Matrix4x4, f32, f32, f32, f32, f32, f32, *mut c_char, c_int, c_int, f32, f32, f32, f32, f32, c_int),
    /// CL_NewBeam: entity, start, end, model, lightning
    pub beam: unsafe extern "C" fn(c_int, *mut f32, *mut f32, *mut model_t, c_int),
    /// CL_NewParticle, see clvm2/theme.rs
    pub new_particle: NewParticle,
}

extern "C" {
    static xrs_clvm2_env: Env;
}

#[inline(always)]
pub fn env() -> &'static Env {
    // SAFETY: the engine's constant table
    unsafe { &*core::ptr::addr_of!(xrs_clvm2_env) }
}

/// what of a program needs the table, or its strings
pub trait Host {
    /// PRVM_G_STRING
    unsafe fn string(self, ofs: usize) -> *const c_char;
    /// PRVM_G_STRING for a file or picture: VM_CheckEmptyString
    unsafe fn filename(self, ofs: usize) -> *const c_char;
    /// PRVM_SetTempString: `s` has `len` bytes and one more, which is the terminator
    unsafe fn tempstring(self, s: *const c_char, len: usize) -> c_int;
    unsafe fn edict_num(self, num: c_int, file: &'static str, line: u32) -> *mut prvm_edict_t;
}

impl Host for Vm {
    #[inline(always)]
    unsafe fn string(self, ofs: usize) -> *const c_char {
        strings::get_string(self.0, self.int(ofs))
    }
    #[inline(always)]
    unsafe fn filename(self, ofs: usize) -> *const c_char {
        let s = self.string(ofs);
        self.check_filename(s);
        s
    }
    #[inline(always)]
    unsafe fn tempstring(self, s: *const c_char, len: usize) -> c_int {
        let num = strings::xrs_progs_settempstring(self.0, s, len);
        if num < 0 {
            out_of_tempstrings(self, len);
        }
        num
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

impl Vm {
    /// VM_CheckEmptyString: an error if the string is empty or starts with white space
    #[inline(always)]
    pub(super) unsafe fn check_filename(self, s: *const c_char) {
        if matches!(*s as u8, 0 | b' ' | b'\t' | b'\r' | b'\n') {
            self.error()(c"%s: Bad string".as_ptr(), (*self.0).name);
        }
    }
    /// takes the time since `start` out of what the profiler counts for CSQC_UpdateView
    pub(super) unsafe fn dont_count(self, start: f64) {
        let mut t = (env().dirtytime)() - start;
        if !(0.0..1800.0).contains(&t) && !t.is_nan() {
            t = 0.0;
        }
        (*(*self.0).functions.offset((*self.0).funcoffsets.CSQC_UpdateView as isize)).totaltime -= t;
    }
}

#[cold]
#[inline(never)]
unsafe fn bad_edict(prog: *mut Prog, num: u32, file: &'static str, line: u32) -> u32 {
    (env().edict_error)(prog, num, file.as_ptr() as *const c_char, line as c_int)
}

/// as in PRVM_SetTempString
#[cold]
#[inline(never)]
unsafe fn out_of_tempstrings(vm: Vm, len: usize) -> ! {
    let text = c"PRVM_SetTempString %s: ran out of tempstring memory!  (refusing to grow tempstring buffer over 256MB, cursize %i, new tempstring size %lu)\n";
    vm.error()(text.as_ptr(), (*vm.0).name, (*vm.0).tempstringsbuf.cursize, (len + 1) as core::ffi::c_ulong)
}

/// dp_strlcpy in the C function `func`; a cut text is reported with line 0
#[inline(always)]
pub unsafe fn strlcpy(dst: *mut c_char, src: *const c_char, size: usize, func: &CStr) -> usize {
    (env().strlcpy)(dst, src, size, func.as_ptr(), 0)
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

/// Matrix4x4_CreateTranslate
#[inline(always)]
pub fn translation(o: Vec3) -> Matrix4x4 {
    Matrix4x4 { m: [[1.0, 0.0, 0.0, o[0]], [0.0, 1.0, 0.0, o[1]], [0.0, 0.0, 1.0, o[2]], [0.0, 0.0, 0.0, 1.0]] }
}

pub fn length2(v: Vec3) -> f32 {
    v[0] * v[0] + v[1] * v[1] + v[2] * v[2]
}
