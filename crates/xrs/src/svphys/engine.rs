// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), bones_was_here, David Knapp (Cloudwalk) and dresk
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_phys.c (declarations) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What this port uses of the engine.
//!
//! With the difftest feature the names are svphys_R_*: the tests compile sv_phys.c twice (original and with this port),
//! each with an engine of its own.

use super::edict::Ed;
use crate::sys::{cvar_t, frameblend_t, framegroupblend_t, matrix4x4_t, model_t, prvm_prog_t, skeleton_t, trace_t};
use crate::world::World;
use core::ffi::{c_char, c_int, c_void};

unsafe extern "C" {
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_prvm_prog_list")]
    pub static mut prvm_prog_list: [prvm_prog_t; 3];
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_xrs_svphys_env")]
    pub static xrs_svphys_env: Env;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_collision_debug_tracelineasbox")]
    pub static mut collision_debug_tracelineasbox: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_collision_extendmovelength")]
    pub static mut collision_extendmovelength: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_collision_impactnudge")]
    pub static mut collision_impactnudge: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_areadebug")]
    pub static mut sv_areadebug: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_areagrid_link_SOLID_NOT")]
    pub static mut sv_areagrid_link_SOLID_NOT: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_debugmove")]
    pub static mut sv_debugmove: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_freezenonclients")]
    pub static mut sv_freezenonclients: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_consistentplayerprethink")]
    pub static mut sv_gameplayfix_consistentplayerprethink: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_delayprojectiles")]
    pub static mut sv_gameplayfix_delayprojectiles: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_downtracesupportsongroundflag")]
    pub static mut sv_gameplayfix_downtracesupportsongroundflag: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_easierwaterjump")]
    pub static mut sv_gameplayfix_easierwaterjump: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_fixedcheckwatertransition")]
    pub static mut sv_gameplayfix_fixedcheckwatertransition: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_gravityunaffectedbyticrate")]
    pub static mut sv_gameplayfix_gravityunaffectedbyticrate: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_grenadebouncedownslopes")]
    pub static mut sv_gameplayfix_grenadebouncedownslopes: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_impactbeforeonground")]
    pub static mut sv_gameplayfix_impactbeforeonground: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_multiplethinksperframe")]
    pub static mut sv_gameplayfix_multiplethinksperframe: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_noairborncorpse")]
    pub static mut sv_gameplayfix_noairborncorpse: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_noairborncorpse_allowsuspendeditems")]
    pub static mut sv_gameplayfix_noairborncorpse_allowsuspendeditems: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_nogravityonground")]
    pub static mut sv_gameplayfix_nogravityonground: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_nosquashentities")]
    pub static mut sv_gameplayfix_nosquashentities: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_nostepmoveonsteepslopes")]
    pub static mut sv_gameplayfix_nostepmoveonsteepslopes: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_nudgeoutofsolid")]
    pub static mut sv_gameplayfix_nudgeoutofsolid: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_nudgeoutofsolid_separation")]
    pub static mut sv_gameplayfix_nudgeoutofsolid_separation: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_slidemoveprojectiles")]
    pub static mut sv_gameplayfix_slidemoveprojectiles: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_stepdown")]
    pub static mut sv_gameplayfix_stepdown: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_stepmultipletimes")]
    pub static mut sv_gameplayfix_stepmultipletimes: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_swiminbmodels")]
    pub static mut sv_gameplayfix_swiminbmodels: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_unstickentities")]
    pub static mut sv_gameplayfix_unstickentities: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_unstickplayers")]
    pub static mut sv_gameplayfix_unstickplayers: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gameplayfix_upwardvelocityclearsongroundflag")]
    pub static mut sv_gameplayfix_upwardvelocityclearsongroundflag: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_gravity")]
    pub static mut sv_gravity: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_jumpstep")]
    pub static mut sv_jumpstep: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_legacy_bbox_expand")]
    pub static mut sv_legacy_bbox_expand: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_maxvelocity")]
    pub static mut sv_maxvelocity: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_nostep")]
    pub static mut sv_nostep: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_sound_land")]
    pub static mut sv_sound_land: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_sound_watersplash")]
    pub static mut sv_sound_watersplash: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_stepheight")]
    pub static mut sv_stepheight: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_sv_wallfriction")]
    pub static mut sv_wallfriction: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_Con_Printf")]
    pub fn Con_Printf(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_Con_DPrintf")]
    pub fn Con_DPrintf(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_rand")]
    pub fn rand() -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_PRVM_EDICT_NUM_ERROR")]
    pub fn PRVM_EDICT_NUM_ERROR(prog: *mut prvm_prog_t, n: u32, filename: *const c_char, fileline: c_int) -> u32;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_PRVM_GetString")]
    pub fn PRVM_GetString(prog: *mut c_void, num: c_int) -> *const c_char;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_PRVM_GarbageCollection")]
    pub fn PRVM_GarbageCollection(prog: *mut prvm_prog_t);
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_PRVM_ED_CanAlloc")]
    pub fn PRVM_ED_CanAlloc(prog: *mut prvm_prog_t, e: Ed) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_VM_GenerateFrameGroupBlend")]
    pub fn VM_GenerateFrameGroupBlend(prog: *mut prvm_prog_t, blend: *mut framegroupblend_t, ed: Ed);
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_VM_FrameBlendFromFrameGroupBlend")]
    pub fn VM_FrameBlendFromFrameGroupBlend(frameblend: *mut frameblend_t, blend: *const framegroupblend_t, model: *const model_t, curtime: f64);
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_VM_UpdateEdictSkeleton")]
    pub fn VM_UpdateEdictSkeleton(prog: *mut prvm_prog_t, ed: Ed, model: *const model_t, frameblend: *const frameblend_t);
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_VM_SetTraceGlobals")]
    pub fn VM_SetTraceGlobals(prog: *mut prvm_prog_t, trace: *const trace_t);
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_VM_changeyaw")]
    pub fn VM_changeyaw(prog: *mut prvm_prog_t);
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_SV_GetPitchSign")]
    pub fn SV_GetPitchSign(prog: *mut prvm_prog_t, ent: Ed) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_SV_StartSound")]
    pub fn SV_StartSound(ent: Ed, channel: c_int, sample: *const c_char, volume: c_int, attenuation: f32, reliable: bool, speed: f32);
    /// runs QuakeC
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_SV_PlayerPhysics")]
    pub fn SV_PlayerPhysics();
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_Mod_Q1BSP_NativeContentsFromSuperContents")]
    pub fn Mod_Q1BSP_NativeContentsFromSuperContents(supercontents: c_int) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_World_LinkEdict")]
    pub fn World_LinkEdict(world: *mut World, ent: Ed, mins: *const f32, maxs: *const f32, link_solid_not: bool);
    /// unstickresult_t
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_PHYS_NudgeOutOfSolid")]
    pub fn PHYS_NudgeOutOfSolid(prog: *mut prvm_prog_t, ent: Ed) -> c_int;
    /// unstickresult_t
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_PHYS_UnstickEntityReturnOffset")]
    pub fn PHYS_UnstickEntityReturnOffset(prog: *mut prvm_prog_t, ent: Ed, offset: *mut f32) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_PHYS_TestEntityPosition")]
    pub fn PHYS_TestEntityPosition(prog: *mut prvm_prog_t, ent: Ed, offset: *mut f32) -> bool;
    /// only for collision_debug_tracelineasbox
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_Collision_ClipToGenericEntity")]
    pub fn Collision_ClipToGenericEntity(trace: *mut trace_t, model: *mut model_t, frameblend: *const frameblend_t, skeleton: *const skeleton_t, bodymins: *const f32, bodymaxs: *const f32, bodysupercontents: c_int, matrix: *mut matrix4x4_t, inversematrix: *mut matrix4x4_t, start: *const f32, mins: *const f32, maxs: *const f32, end: *const f32, hit: c_int, skip: c_int, skipmaterial: c_int, extend: f32);
    /// only for collision_debug_tracelineasbox
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_Collision_ClipLineToGenericEntity")]
    pub fn Collision_ClipLineToGenericEntity(trace: *mut trace_t, model: *mut model_t, frameblend: *const frameblend_t, skeleton: *const skeleton_t, bodymins: *const f32, bodymaxs: *const f32, bodysupercontents: c_int, matrix: *mut matrix4x4_t, inversematrix: *mut matrix4x4_t, start: *const f32, end: *const f32, hit: c_int, skip: c_int, skipmaterial: c_int, extend: f32, hitsurfaces: bool);
    /// World_Physics_Frame, nothing if the engine is built without ODE
    #[cfg_attr(feature = "difftest", link_name = "svphys_R_xrs_svphys_odeframe")]
    pub fn xrs_svphys_odeframe();
}

/// xrs_svphys_env_t of sv_phys.c: where things are in the server's structs. The pointers never change, what they point
/// to does.
#[repr(C)]
pub struct Env {
    pub time: *mut f64,
    pub frametime: *const f64,
    pub world: *mut World,
    pub worldmodel: *const *mut model_t,
    pub models: *const *mut model_t,
    pub host_client: *mut Client,
    pub clients: *const Client,
    pub maxclients: *const c_int,
    client_size: usize,
    client_edict: usize,
    client_begun: usize,
    client_inputtimeout: usize,
    client_cmd: usize,
    client_cmdsize: usize,
    client_fixangle_set: usize,
    client_fixangle: usize,
}
// only addresses
unsafe impl Sync for Env {}

/// sv.time
#[inline(always)]
pub unsafe fn time() -> f64 {
    *xrs_svphys_env.time
}
/// sv.frametime
#[inline(always)]
pub unsafe fn frametime() -> f64 {
    *xrs_svphys_env.frametime
}
#[inline(always)]
pub unsafe fn maxclients() -> i32 {
    *xrs_svphys_env.maxclients
}
#[inline(always)]
pub unsafe fn extendmovelength() -> f32 {
    collision_extendmovelength.value
}

/// client_t *
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Client(*mut u8);

/// host_client, which callbacks may change
#[inline(always)]
pub unsafe fn host_client() -> Client {
    *xrs_svphys_env.host_client
}
pub unsafe fn set_host_client(c: Client) {
    *xrs_svphys_env.host_client = c;
}

#[allow(clippy::missing_safety_doc)]
impl Client {
    /// svs.clients
    pub unsafe fn first() -> Client {
        *xrs_svphys_env.clients
    }
    pub unsafe fn next(self) -> Client {
        Client(self.0.wrapping_add(xrs_svphys_env.client_size))
    }
    pub unsafe fn edict(self) -> Ed {
        *self.0.add(xrs_svphys_env.client_edict).cast()
    }
    pub unsafe fn begun(self) -> bool {
        *self.0.add(xrs_svphys_env.client_begun).cast()
    }
    /// clmovement_inputtimeout: above 0 while the client's moves are run when they arrive
    pub unsafe fn inputtimeout(self) -> *mut f32 {
        self.0.add(xrs_svphys_env.client_inputtimeout).cast()
    }
    pub unsafe fn clear_cmd(self) {
        self.0.add(xrs_svphys_env.client_cmd).write_bytes(0, xrs_svphys_env.client_cmdsize);
    }
    pub unsafe fn set_fixangle(self, angles: [f32; 3]) {
        *self.0.add(xrs_svphys_env.client_fixangle).cast() = angles;
        *self.0.add(xrs_svphys_env.client_fixangle_set).cast() = true;
    }
}

