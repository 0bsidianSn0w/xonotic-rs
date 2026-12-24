// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_parse.c and engine/cl_demo.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Engine functions this port calls. Many of them can leave by longjmp (Host_Error), and most change the client's state.
//!
//! With the difftest feature they link to clpxrs_* instead: the tests compile cl_parse.c and cl_demo.c twice (original
//! and with this port) against stand-ins that log every call, one set per copy.
#![allow(clippy::too_many_arguments)]

use crate::sys::{cvar_t, entity_render_t, entity_t, matrix4x4_s, model_s, sfx_s, sizebuf_t};
use core::ffi::{c_char, c_int, c_uint, c_void};

unsafe extern "C" {
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_Con_Printf")]
    pub fn Con_Printf(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_Con_DPrintf")]
    pub fn Con_DPrintf(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_Con_Print")]
    pub fn Con_Print(text: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_Con_DPrint")]
    pub fn Con_DPrint(text: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_Host_Error")]
    pub fn Host_Error(fmt: *const c_char, ...) -> !;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_dpsnprintf")]
    pub fn dpsnprintf(out: *mut c_char, size: usize, fmt: *const c_char, ...) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_rand")]
    pub fn rand() -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_MSG_WriteByte")]
    pub fn MSG_WriteByte(sb: *mut sizebuf_t, c: c_int);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_MSG_WriteString")]
    pub fn MSG_WriteString(sb: *mut sizebuf_t, s: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_InfoString_GetValue")]
    pub fn InfoString_GetValue(info: *const c_char, key: *const c_char, value: *mut c_char, size: usize) -> usize;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_InfoString_SetValue")]
    pub fn InfoString_SetValue(info: *mut c_char, size: usize, key: *const c_char, value: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_Protocol_EnumForNumber")]
    pub fn Protocol_EnumForNumber(n: c_int) -> c_uint;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_Protocol_NameForEnum")]
    pub fn Protocol_NameForEnum(p: c_uint) -> *const c_char;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_Cvar_SetQuick")]
    pub fn Cvar_SetQuick(var: *mut cvar_t, value: *const c_char);

    // files
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_OpenVirtualFile")]
    pub fn FS_OpenVirtualFile(name: *const c_char, quiet: bool) -> *mut c_void;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_Close")]
    pub fn FS_Close(file: *mut c_void) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_Read")]
    pub fn FS_Read(file: *mut c_void, to: *mut c_void, size: usize) -> i64;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_Write")]
    pub fn FS_Write(file: *mut c_void, data: *const c_void, size: usize) -> i64;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_Seek")]
    pub fn FS_Seek(file: *mut c_void, offset: i64, whence: c_int) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_Getc")]
    pub fn FS_Getc(file: *mut c_void) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_WriteFile")]
    pub fn FS_WriteFile(name: *const c_char, data: *const c_void, size: i64) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_CRCFile")]
    pub fn FS_CRCFile(name: *const c_char, size: *mut usize) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_FileExists")]
    pub fn FS_FileExists(name: *const c_char) -> *const c_char;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_FileExtension")]
    pub fn FS_FileExtension(name: *const c_char) -> *const c_char;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_Rescan")]
    pub fn FS_Rescan();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_FS_ChangeGameDirs")]
    pub fn FS_ChangeGameDirs(count: c_int, dirs: *mut *const c_char, failmissing: bool) -> bool;

    // sounds and music
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_S_StartSound")]
    pub fn S_StartSound(ent: c_int, channel: c_int, sfx: *mut sfx_s, origin: *mut f32, volume: f32, attenuation: f32) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_S_StartSound_StartPosition_Flags")]
    pub fn S_StartSound_StartPosition_Flags(ent: c_int, channel: c_int, sfx: *mut sfx_s, origin: *mut f32, volume: f32, attenuation: f32, start: f32, flags: c_int, speed: f32) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_S_StopSound")]
    pub fn S_StopSound(ent: c_int, channel: c_int);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_S_StaticSound")]
    pub fn S_StaticSound(sfx: *mut sfx_s, origin: *mut f32, volume: f32, attenuation: f32);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_S_PauseGameSounds")]
    pub fn S_PauseGameSounds(pause: bool);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_S_PrecacheSound")]
    pub fn S_PrecacheSound(name: *const c_char, complain: bool, levelsound: bool) -> *mut sfx_s;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CDAudio_Play")]
    pub fn CDAudio_Play(track: c_int, looping: bool);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CDAudio_Pause")]
    pub fn CDAudio_Pause();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CDAudio_Resume")]
    pub fn CDAudio_Resume();

    // effects, models and the screen
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_Mod_ForName")]
    pub fn Mod_ForName(name: *const c_char, crash: bool, checkdisk: bool, parent: *const c_char) -> *mut model_s;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_GetModelByIndex")]
    pub fn CL_GetModelByIndex(index: c_int) -> *mut model_s;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_ParticleEffect")]
    pub fn CL_ParticleEffect(effect: c_int, count: f32, mins: *const f32, maxs: *const f32, vmins: *const f32, vmaxs: *const f32, ent: *mut entity_t, color: c_int);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_ParticleTrail")]
    pub fn CL_ParticleTrail(effect: c_int, count: f32, mins: *const f32, maxs: *const f32, vmins: *const f32, vmaxs: *const f32, ent: *mut entity_t, color: c_int, dlight: bool, particles: bool, tintmins: *mut f32, tintmaxs: *mut f32, fade: f32);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_ParticleCube")]
    pub fn CL_ParticleCube(mins: *const f32, maxs: *const f32, dir: *const f32, count: c_int, color: c_int, gravity: f32, randomvel: f32);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_ParticleRain")]
    pub fn CL_ParticleRain(mins: *const f32, maxs: *const f32, dir: *const f32, count: c_int, color: c_int, kind: c_int);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_ParticleExplosion")]
    pub fn CL_ParticleExplosion(org: *const f32);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_ParticleExplosion2")]
    pub fn CL_ParticleExplosion2(org: *const f32, start: c_int, length: c_int);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_AllocLightFlash")]
    pub fn CL_AllocLightFlash(ent: *mut entity_render_t, matrix: *mut matrix4x4_s, radius: f32, red: f32, green: f32, blue: f32, decay: f32, lifetime: f32, cubemap: *mut c_char, style: c_int, shadow: c_int, corona: f32, coronasizescale: f32, ambientscale: f32, diffusescale: f32, specularscale: f32, flags: c_int);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_FindNonSolidLocation")]
    pub fn CL_FindNonSolidLocation(from: *const f32, to: *mut f32, radius: f32);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_Effect")]
    pub fn CL_Effect(org: *mut f32, model: *mut model_s, start: c_int, count: c_int, rate: f32);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_UpdateRenderEntity")]
    pub fn CL_UpdateRenderEntity(ent: *mut entity_render_t);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_ExpandEntities")]
    pub fn CL_ExpandEntities(num: c_int);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_Matrix4x4_CreateFromQuakeEntity")]
    pub fn Matrix4x4_CreateFromQuakeEntity(out: *mut matrix4x4_s, x: f64, y: f64, z: f64, pitch: f64, yaw: f64, roll: f64, scale: f64);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_Matrix4x4_CreateTranslate")]
    pub fn Matrix4x4_CreateTranslate(out: *mut matrix4x4_s, x: f64, y: f64, z: f64);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_SCR_CenterPrint")]
    pub fn SCR_CenterPrint(text: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_R_SetSkyBox")]
    pub fn R_SetSkyBox(sky: *const c_char) -> c_int;

    // the QuakeC of the client
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_VM_Event_Sound")]
    pub fn CL_VM_Event_Sound(sound: c_int, volume: f32, channel: c_int, attenuation: f32, ent: c_int, pos: *mut f32, flags: c_int, speed: f32) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_VM_Parse_TempEntity")]
    pub fn CL_VM_Parse_TempEntity() -> bool;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_VM_Parse_StuffCmd")]
    pub fn CL_VM_Parse_StuffCmd(text: *const c_char, len: usize);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_VM_Parse_CenterPrint")]
    pub fn CL_VM_Parse_CenterPrint(text: *const c_char, len: usize);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_VM_UpdateIntermissionState")]
    pub fn CL_VM_UpdateIntermissionState(kind: c_int);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CSQC_AddPrintText")]
    pub fn CSQC_AddPrintText(text: *const c_char, len: usize);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CSQC_UpdateNetworkTimes")]
    pub fn CSQC_UpdateNetworkTimes(new: f64, old: f64);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CSQC_ReadEntities")]
    pub fn CSQC_ReadEntities();

    // commands that other files parse
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_ParseParticleEffect")]
    pub fn CL_ParseParticleEffect();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_V_ParseDamage")]
    pub fn V_ParseDamage();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_SHOWLMP_decodehide")]
    pub fn SHOWLMP_decodehide();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_SHOWLMP_decodeshow")]
    pub fn SHOWLMP_decodeshow();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_EntityFrameQuake_ReadEntity")]
    pub fn EntityFrameQuake_ReadEntity(bits: c_int);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_EntityFrameQuake_ISeeDeadEntities")]
    pub fn EntityFrameQuake_ISeeDeadEntities();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_EntityFrame_CL_ReadFrame")]
    pub fn EntityFrame_CL_ReadFrame();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_EntityFrame4_CL_ReadFrame")]
    pub fn EntityFrame4_CL_ReadFrame();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_EntityFrame5_CL_ReadFrame")]
    pub fn EntityFrame5_CL_ReadFrame();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_EntityFrameQW_CL_ReadFrame")]
    pub fn EntityFrameQW_CL_ReadFrame(delta: bool);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_EntityStateQW_ReadPlayerUpdate")]
    pub fn EntityStateQW_ReadPlayerUpdate();

    // the client itself
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_KeepaliveMessage")]
    pub fn CL_KeepaliveMessage(readmessages: bool);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_UpdateMoveVars")]
    pub fn CL_UpdateMoveVars();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_WriteDemoMessage")]
    pub fn CL_WriteDemoMessage(message: *mut sizebuf_t);
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_ParseServerMessage")]
    pub fn CL_ParseServerMessage();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_NextDemo")]
    pub fn CL_NextDemo();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_Disconnect")]
    pub fn CL_Disconnect();
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_CL_DisconnectEx")]
    pub fn CL_DisconnectEx(kicked: bool, fmt: *const c_char, ...);

    // cl_parse.c and cl_demo.c, only there for this port
    /// Mem_Alloc, zeroed: for as long as the level (cls.levelmempool) or for ever (cls.permanentmempool)
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_alloc")]
    pub fn xrs_clcb_alloc(level: bool, size: usize) -> *mut c_void;
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_free")]
    pub fn xrs_clcb_free(p: *mut c_void);
    /// FS_Inflate into tempmempool; null if that fails
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_inflate")]
    pub fn xrs_clcb_inflate(data: *const u8, size: usize, out_size: *mut usize) -> *mut u8;
    /// CL_BeginDownloads
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_begin_downloads")]
    pub fn xrs_clcb_begin_downloads(aborted: bool);
    /// CL_SetSignonStage_WithMsg
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_signon_stage")]
    pub fn xrs_clcb_signon_stage(stage: c_int);
    /// CL_SignonReply
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_signon_reply")]
    pub fn xrs_clcb_signon_reply(stage: c_int);
    /// CL_ParseServerInfo: calls xrs_cl_parse_serverinfo and loads the level
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_serverinfo")]
    pub fn xrs_clcb_serverinfo();
    /// QW_CL_RequestNextDownload's last part for models: loads them and asks for the "prespawn"
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_qw_models_checked")]
    pub fn xrs_clcb_qw_models_checked();
    /// QW_CL_RequestNextDownload's last part for sounds: loads them and asks for the models
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_qw_sounds_checked")]
    pub fn xrs_clcb_qw_sounds_checked();
    /// CL_IPLog_Add
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_iplog_add")]
    pub fn xrs_clcb_iplog_add(address: *const c_char, name: *const c_char);
    /// World_Physics_Frame, in builds with ODE
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_world_physics")]
    pub fn xrs_clcb_world_physics();
    /// the "help" command
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_sellscreen")]
    pub fn xrs_clcb_sellscreen();
    /// Cbuf_Execute
    #[cfg_attr(feature = "difftest", link_name = "clpxrs_xrs_clcb_execute")]
    pub fn xrs_clcb_execute();
}
