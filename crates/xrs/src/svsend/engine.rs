// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/server.h and other headers of DarkPlaces; the original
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
//! With the difftest feature the names are svsend_R_*: the tests compile the server's files twice (original and with
//! this port), each with an engine of its own.

use super::edict::Ed;
use super::types::{Client, Server, ServerStatic};
use crate::clents::Database5;
use crate::netchan::channel::NetConn;
use crate::sys::{cvar_t, entity_state_t, mempool_t, model_t, prvm_prog_t, sizebuf_t, trace_t, usercmd_t};
use core::ffi::{c_char, c_int, c_uint, c_void};

/// MAX_INPUTLINE
pub const READSTRING: usize = 16384;

unsafe extern "C" {
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_prvm_prog_list")]
    pub static mut prvm_prog_list: [prvm_prog_t; 3];
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv")]
    pub static mut sv: Server;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_svs")]
    pub static mut svs: ServerStatic;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_host_client")]
    pub static mut host_client: *mut Client;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_message")]
    pub static mut sv_message: sizebuf_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_readstring")]
    pub static mut sv_readstring: [c_char; READSTRING];
    /// the moves of the message being read
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_readmoves")]
    pub static mut sv_readmoves: [usercmd_t; 128];
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_numreadmoves")]
    pub static mut sv_numreadmoves: c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_mempool")]
    pub static sv_mempool: *mut mempool_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_tempmempool")]
    pub static tempmempool: *mut mempool_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_cmd_serverfromclient")]
    pub static cmd_serverfromclient: *mut crate::cmdcvar::types::CmdState;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_gamemode")]
    pub static gamemode: c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_engineversion")]
    pub static engineversion: [c_char; 128];
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_com_token")]
    pub static mut com_token: [c_char; 16384];
    /// where host.realtime is
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_xrs_svsend_realtime")]
    pub static xrs_svsend_realtime: *const f64;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_rand")]
    pub fn rand() -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Con_Printf")]
    pub fn Con_Printf(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Con_DPrintf")]
    pub fn Con_DPrintf(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Con_Print")]
    pub fn Con_Print(text: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Con_DPrint")]
    pub fn Con_DPrint(text: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Com_HexDumpToConsole")]
    pub fn Com_HexDumpToConsole(data: *const u8, size: c_int);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Sys_Error")]
    pub fn Sys_Error(fmt: *const c_char, ...) -> !;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_dpsnprintf")]
    pub fn dpsnprintf(buffer: *mut c_char, size: usize, fmt: *const c_char, ...) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_dp__strlcpy")]
    pub fn dp__strlcpy(dst: *mut c_char, src: *const c_char, size: usize, func: *const c_char, line: c_uint) -> usize;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_COM_ParseToken_Simple")]
    pub fn COM_ParseToken_Simple(data: *mut *const c_char, returnnewline: bool, parsebackslash: bool, parsecomments: bool) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Cvar_SetValueQuick")]
    pub fn Cvar_SetValueQuick(var: *mut cvar_t, value: f32);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Cmd_ExecuteString")]
    pub fn Cmd_ExecuteString(cmd: *mut crate::cmdcvar::types::CmdState, text: *const c_char, len: usize, source: core::ffi::c_uint, lock: bool);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R__Mem_Alloc")]
    pub fn _Mem_Alloc(pool: *mut mempool_t, data: *mut c_void, size: usize, alignment: usize, file: *const c_char, line: c_int) -> *mut c_void;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R__Mem_Free")]
    pub fn _Mem_Free(data: *mut c_void, file: *const c_char, line: c_int);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_PRVM_EDICT_NUM_ERROR")]
    pub fn PRVM_EDICT_NUM_ERROR(prog: *mut prvm_prog_t, n: c_uint, file: *const c_char, line: c_int) -> c_uint;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_PRVM_GetString")]
    pub fn PRVM_GetString(prog: *mut c_void, num: c_int) -> *const c_char;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_PRVM_SetEngineString")]
    pub fn PRVM_SetEngineString(prog: *mut prvm_prog_t, s: *const c_char) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_PRVM_SetTempString")]
    pub fn PRVM_SetTempString(prog: *mut prvm_prog_t, s: *const c_char, len: usize) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_PRVM_ED_ClearEdict")]
    pub fn PRVM_ED_ClearEdict(prog: *mut prvm_prog_t, ed: Ed);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_SV_EntitiesInBox")]
    pub fn SV_EntitiesInBox(mins: *const f32, maxs: *const f32, max: c_int, list: *mut Ed) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_SV_TraceLine")]
    pub fn SV_TraceLine(start: *const f32, end: *const f32, kind: c_int, pass: Ed, hit: c_int, skip: c_int, skipmaterial: c_int, extend: f32) -> trace_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_SV_GenericHitSuperContentsMask")]
    pub fn SV_GenericHitSuperContentsMask(pass: Ed) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_SV_CheckVelocity")]
    pub fn SV_CheckVelocity(ed: Ed);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_SV_Physics_ClientMove")]
    pub fn SV_Physics_ClientMove();
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_SV_Name")]
    pub fn SV_Name(clientnum: c_int);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_SV_ClientCommands")]
    pub fn SV_ClientCommands(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_VM_SV_UpdateCustomStats")]
    pub fn VM_SV_UpdateCustomStats(client: *mut Client, ed: Ed, msg: *mut sizebuf_t, stats: *mut c_int);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame_AllocDatabase")]
    pub fn EntityFrame_AllocDatabase(pool: *mut mempool_t) -> *mut c_void;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame4_AllocDatabase")]
    pub fn EntityFrame4_AllocDatabase(pool: *mut mempool_t) -> *mut c_void;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame5_AllocDatabase")]
    pub fn EntityFrame5_AllocDatabase(pool: *mut mempool_t) -> *mut Database5;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame_FreeDatabase")]
    pub fn EntityFrame_FreeDatabase(d: *mut c_void);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame4_FreeDatabase")]
    pub fn EntityFrame4_FreeDatabase(d: *mut c_void);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame5_FreeDatabase")]
    pub fn EntityFrame5_FreeDatabase(d: *mut Database5);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame_AckFrame")]
    pub fn EntityFrame_AckFrame(d: *mut c_void, framenum: c_int);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame4_AckFrame")]
    pub fn EntityFrame4_AckFrame(d: *mut c_void, framenum: c_int, servermode: c_int) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame5_AckFrame")]
    pub fn EntityFrame5_AckFrame(d: *mut Database5, framenum: c_int);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame5_LostFrame")]
    pub fn EntityFrame5_LostFrame(d: *mut Database5, framenum: c_int);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrameCSQC_LostFrame")]
    pub fn EntityFrameCSQC_LostFrame(client: *mut Client, framenum: c_int);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrameCSQC_WriteFrame")]
    pub fn EntityFrameCSQC_WriteFrame(msg: *mut sizebuf_t, maxsize: c_int, count: c_int, numbers: *const u16, framenum: c_int) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrameQuake_WriteFrame")]
    pub fn EntityFrameQuake_WriteFrame(msg: *mut sizebuf_t, maxsize: c_int, count: c_int, states: *const *const entity_state_t) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame_WriteFrame")]
    pub fn EntityFrame_WriteFrame(msg: *mut sizebuf_t, maxsize: c_int, d: *mut c_void, count: c_int, states: *const *const entity_state_t, viewentnum: c_int) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame4_WriteFrame")]
    pub fn EntityFrame4_WriteFrame(msg: *mut sizebuf_t, maxsize: c_int, d: *mut c_void, count: c_int, states: *const *const entity_state_t) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_EntityFrame5_WriteFrame")]
    pub fn EntityFrame5_WriteFrame(msg: *mut sizebuf_t, maxsize: c_int, d: *mut Database5, count: c_int, states: *const *const entity_state_t, viewentnum: c_int, movesequence: c_uint, need_empty: bool) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_NetConn_CanSend")]
    pub fn NetConn_CanSend(conn: *mut NetConn) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_NetConn_SendUnreliableMessage")]
    pub fn NetConn_SendUnreliableMessage(conn: *mut NetConn, data: *mut sizebuf_t, protocol: c_int, rate: c_int, burstsize: c_int, suppressreliables: bool) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_NetConn_Close")]
    pub fn NetConn_Close(conn: *mut NetConn);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_NetConn_Heartbeat")]
    pub fn NetConn_Heartbeat(priority: c_int);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Protocol_NumberForEnum")]
    pub fn Protocol_NumberForEnum(protocol: c_int) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_SV_WriteDemoMessage")]
    pub fn SV_WriteDemoMessage(client: *mut Client, msg: *mut sizebuf_t, clienttoserver: bool);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_SV_StopDemoRecording")]
    pub fn SV_StopDemoRecording(client: *mut Client);
    /// sv_autodemo_perclient: starts a demo with a name of its own
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_xrs_svsend_autodemo")]
    pub fn xrs_svsend_autodemo(client: *mut Client);
    /// writes csprogs.dat into the client's demo
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_xrs_svsend_demoprogs")]
    pub fn xrs_svsend_demoprogs(client: *mut Client);
    /// the messages about a new client: its address, and who it is if that is known
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_xrs_svsend_connected")]
    pub fn xrs_svsend_connected(client: *mut Client);
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Curl_SendRequirements")]
    pub fn Curl_SendRequirements();
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Mod_ForName")]
    pub fn Mod_ForName(name: *const c_char, crash: bool, checkdisk: bool, parentname: *const c_char) -> *mut model_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_Mod_FindName")]
    pub fn Mod_FindName(name: *const c_char, parentname: *const c_char) -> *mut model_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_FS_Read")]
    pub fn FS_Read(file: *mut c_void, buffer: *mut c_void, size: usize) -> i64;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_FS_Seek")]
    pub fn FS_Seek(file: *mut c_void, offset: i64, whence: c_int) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_FS_Tell")]
    pub fn FS_Tell(file: *mut c_void) -> i64;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_FS_FileSize")]
    pub fn FS_FileSize(file: *mut c_void) -> i64;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_FS_Close")]
    pub fn FS_Close(file: *mut c_void) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_FS_LoadFile")]
    pub fn FS_LoadFile(path: *const c_char, pool: *mut mempool_t, quiet: bool, size: *mut i64) -> *mut u8;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_collision_extendmovelength")]
    pub static mut collision_extendmovelength: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_coop")]
    pub static mut coop: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_deathmatch")]
    pub static mut deathmatch: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_developer")]
    pub static mut developer: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_developer_networkentities")]
    pub static mut developer_networkentities: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_developer_networking")]
    pub static mut developer_networking: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_fraglimit")]
    pub static mut fraglimit: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_host_isclient")]
    pub static mut host_isclient: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_host_limitlocal")]
    pub static mut host_limitlocal: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_host_timescale")]
    pub static mut host_timescale: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_net_burstreserve")]
    pub static mut net_burstreserve: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_net_connecttimeout")]
    pub static mut net_connecttimeout: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_net_usesizelimit")]
    pub static mut net_usesizelimit: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_r_novis")]
    pub static mut r_novis: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_r_trippy")]
    pub static mut r_trippy: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_accelerate")]
    pub static mut sv_accelerate: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_airaccel_qw")]
    pub static mut sv_airaccel_qw: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_airaccel_qw_stretchfactor")]
    pub static mut sv_airaccel_qw_stretchfactor: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_airaccel_sideways_friction")]
    pub static mut sv_airaccel_sideways_friction: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_airaccelerate")]
    pub static mut sv_airaccelerate: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_aircontrol")]
    pub static mut sv_aircontrol: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_aircontrol_penalty")]
    pub static mut sv_aircontrol_penalty: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_aircontrol_power")]
    pub static mut sv_aircontrol_power: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_airspeedlimit_nonqw")]
    pub static mut sv_airspeedlimit_nonqw: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_airstopaccelerate")]
    pub static mut sv_airstopaccelerate: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_airstrafeaccel_qw")]
    pub static mut sv_airstrafeaccel_qw: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_airstrafeaccelerate")]
    pub static mut sv_airstrafeaccelerate: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_autodemo_perclient")]
    pub static mut sv_autodemo_perclient: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_clmovement_enable")]
    pub static mut sv_clmovement_enable: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_clmovement_inputtimeout")]
    pub static mut sv_clmovement_inputtimeout: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_clmovement_minping")]
    pub static mut sv_clmovement_minping: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_clmovement_minping_disabletime")]
    pub static mut sv_clmovement_minping_disabletime: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_nevercullbmodels")]
    pub static mut sv_cullentities_nevercullbmodels: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_pvs")]
    pub static mut sv_cullentities_pvs: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_stats")]
    pub static mut sv_cullentities_stats: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace")]
    pub static mut sv_cullentities_trace: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_delay")]
    pub static mut sv_cullentities_trace_delay: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_delay_players")]
    pub static mut sv_cullentities_trace_delay_players: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_enlarge")]
    pub static mut sv_cullentities_trace_enlarge: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_entityocclusion")]
    pub static mut sv_cullentities_trace_entityocclusion: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_expand")]
    pub static mut sv_cullentities_trace_expand: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_eyejitter")]
    pub static mut sv_cullentities_trace_eyejitter: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_prediction")]
    pub static mut sv_cullentities_trace_prediction: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_prediction_time")]
    pub static mut sv_cullentities_trace_prediction_time: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_samples")]
    pub static mut sv_cullentities_trace_samples: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_samples_extra")]
    pub static mut sv_cullentities_trace_samples_extra: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_samples_players")]
    pub static mut sv_cullentities_trace_samples_players: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_cullentities_trace_spectators")]
    pub static mut sv_cullentities_trace_spectators: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_echobprint")]
    pub static mut sv_echobprint: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_edgefriction")]
    pub static mut sv_edgefriction: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_friction")]
    pub static mut sv_friction: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_gameplayfix_gravityunaffectedbyticrate")]
    pub static mut sv_gameplayfix_gravityunaffectedbyticrate: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_gameplayfix_nogravityonground")]
    pub static mut sv_gameplayfix_nogravityonground: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_gameplayfix_q2airaccelerate")]
    pub static mut sv_gameplayfix_q2airaccelerate: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_gravity")]
    pub static mut sv_gravity: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_idealpitchscale")]
    pub static mut sv_idealpitchscale: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_jumpvelocity")]
    pub static mut sv_jumpvelocity: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_maxairspeed")]
    pub static mut sv_maxairspeed: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_maxairstrafespeed")]
    pub static mut sv_maxairstrafespeed: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_maxrate")]
    pub static mut sv_maxrate: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_maxspeed")]
    pub static mut sv_maxspeed: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_onlycsqcnetworking")]
    pub static mut sv_onlycsqcnetworking: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_playerphysicsqc")]
    pub static mut sv_playerphysicsqc: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_qcstats")]
    pub static mut sv_qcstats: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_rollangle")]
    pub static mut sv_rollangle: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_rollspeed")]
    pub static mut sv_rollspeed: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_stepheight")]
    pub static mut sv_stepheight: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_stopspeed")]
    pub static mut sv_stopspeed: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_warsowbunny_accel")]
    pub static mut sv_warsowbunny_accel: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_warsowbunny_airforwardaccel")]
    pub static mut sv_warsowbunny_airforwardaccel: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_warsowbunny_backtosideratio")]
    pub static mut sv_warsowbunny_backtosideratio: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_warsowbunny_topspeed")]
    pub static mut sv_warsowbunny_topspeed: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_warsowbunny_turnaccel")]
    pub static mut sv_warsowbunny_turnaccel: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_wateraccelerate")]
    pub static mut sv_wateraccelerate: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sv_waterfriction")]
    pub static mut sv_waterfriction: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_sys_ticrate")]
    pub static mut sys_ticrate: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "svsend_R_timelimit")]
    pub static mut timelimit: cvar_t;
}

/// the client being served, which most of the code here means; callbacks may change it
#[inline(always)]
pub unsafe fn host() -> *mut Client {
    host_client
}

/// host.realtime
#[inline(always)]
pub unsafe fn realtime() -> f64 {
    *xrs_svsend_realtime
}

/// dp_strlcpy into a whole array; `func` is the C function, for the message if the text is cut
#[inline(always)]
pub unsafe fn strlcpy<const N: usize>(dst: *mut [c_char; N], src: *const c_char, func: &core::ffi::CStr) {
    dp__strlcpy(dst.cast(), src, N, func.as_ptr(), 0);
}

/// Mem_Free
pub unsafe fn free<T>(data: *mut T) {
    _Mem_Free(data.cast(), c"svsend".as_ptr(), 0);
}
