// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/server.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The server's structs as server.h has them. Their sizes and offsets are checked here and in engine/xrs_svsend.h.

use super::edict::Ed;
use crate::netchan::address::Address;
use crate::netchan::channel::NetConn;
use crate::sys::{entity_state_t, model_t, sizebuf_t, usercmd_t};
use crate::world::World;
use core::ffi::{c_char, c_int, c_void};
use core::mem::{offset_of, size_of};

pub const MAX_EDICTS: usize = 32768;
pub const MAX_MODELS: usize = 8192;
pub const MAX_SOUNDS: usize = 4096;
pub const MAX_LIGHTSTYLES: usize = 256;
pub const MAX_PARTICLEEFFECTNAME: usize = 4096;
pub const MAX_CLIENTNETWORKEYES: usize = 16;
pub const MAX_CL_STATS: usize = 256;
pub const MAX_QPATH: usize = 128;
pub const NET_MAXMESSAGE: usize = 65536;
pub const NETGRAPH_PACKETS: usize = 256;
pub const NUM_SPAWN_PARMS: usize = 16;

pub type Name = [c_char; MAX_QPATH];

/// server_state_t
pub const SS_LOADING: c_int = 0;

/// server_floodaddress_t
#[repr(C)]
pub struct Flood {
    lasttime: f64,
    address: Address,
}

/// server_t
#[repr(C)]
pub struct Server {
    pub active: bool,
    pub paused: bool,
    pub pausedstart: f64,
    pub loadgame: bool,
    pub protocol: c_int,
    pub time: f64,
    pub frametime: f64,
    pub spawnframe: u32,
    perf: [f32; 11],
    perf_acc_offset_samples: c_int,
    lastcheck: c_int,
    lastchecktime: f64,
    pub csqc_progcrc: c_int,
    pub csqc_progsize: c_int,
    pub csqc_progname: Name,
    pub world: World,
    /// world_physics_t, the last part of world_t
    physics: [u64; 7],
    pub worldbasename: Name,
    pub worldname: Name,
    pub worldnamenoextension: Name,
    pub worldmodel: *mut model_t,
    pub model_precache: [Name; MAX_MODELS],
    pub models: [*mut model_t; MAX_MODELS],
    pub sound_precache: [Name; MAX_SOUNDS],
    pub lightstyles: [[c_char; 64]; MAX_LIGHTSTYLES],
    pub state: c_int,
    pub datagram: sizebuf_t,
    datagram_buf: [u8; NET_MAXMESSAGE],
    pub reliable_datagram: sizebuf_t,
    reliable_datagram_buf: [u8; NET_MAXMESSAGE],
    pub signon: sizebuf_t,
    signon_buf: [u8; NET_MAXMESSAGE],
    connectfloodaddresses: [Flood; 16],
    getstatusfloodaddresses: [Flood; 128],
    pub particleeffectnamesloaded: bool,
    pub particleeffectname: [Name; MAX_PARTICLEEFFECTNAME],
    pub writeentitiestoclient_stats_culled_pvs: c_int,
    pub writeentitiestoclient_stats_culled_trace: c_int,
    pub writeentitiestoclient_stats_visibleentities: c_int,
    pub writeentitiestoclient_stats_totalentities: c_int,
    pub writeentitiestoclient_cliententitynumber: c_int,
    pub writeentitiestoclient_clientnumber: c_int,
    pub writeentitiestoclient_msg: *mut sizebuf_t,
    pub writeentitiestoclient_eyes: [[f32; 3]; MAX_CLIENTNETWORKEYES],
    pub writeentitiestoclient_numeyes: c_int,
    pub writeentitiestoclient_pvs: *mut u8,
    pub writeentitiestoclient_sendstates: [*const entity_state_t; MAX_EDICTS],
    pub writeentitiestoclient_csqcsendstates: [u16; MAX_EDICTS],
    pub numsendentities: c_int,
    pub sendentities: [entity_state_t; MAX_EDICTS],
    pub sendentitiesindex: [*mut entity_state_t; MAX_EDICTS],
    pub sententitiesmark: c_int,
    pub sententities: [c_int; MAX_EDICTS],
    pub sententitiesconsideration: [c_int; MAX_EDICTS],
    pub csqcentityversion: [u8; MAX_EDICTS],
}

/// server_static_t
#[repr(C)]
pub struct ServerStatic {
    pub maxclients: c_int,
    maxclients_next: c_int,
    pub clients: *mut Client,
    pub serverflags: c_int,
    changelevel_issued: bool,
    serverinfo: [c_char; 1280],
    pub csqc_progdata: *mut u8,
    pub csqc_progsize_deflated: usize,
    pub csqc_progdata_deflated: *mut u8,
    pub threaded: bool,
    threadstop: bool,
    threadmutex: *mut c_void,
    thread: *mut c_void,
}

/// csqcentityframedb_t
#[repr(C)]
pub struct CsqcFrame {
    pub framenum: c_int,
    pub num: c_int,
    entno: [u16; 256],
    sendflags: [c_int; 256],
}

/// client_t
#[repr(C)]
pub struct Client {
    pub active: bool,
    pub clientconnectcalled: bool,
    pub prespawned: bool,
    pub spawned: bool,
    pub begun: bool,
    pub sendsignon: c_int,
    pub rate: c_int,
    pub rate_burstsize: c_int,
    pub connecttime: f64,
    pub keepalivetime: f64,
    pub netconnection: *mut NetConn,
    pub movesequence: u32,
    pub movement_count: [i8; NETGRAPH_PACKETS],
    pub movement_highestsequence_seen: u32,
    pub cmd: usercmd_t,
    pub wishdir: [f32; 3],
    pub edict: Ed,
    pub ping: f32,
    pub clmovement_disabletimeout: f64,
    pub clmovement_inputtimeout: f32,
    pub spawn_parms: [f32; NUM_SPAWN_PARMS],
    pub name: Name,
    pub old_name: Name,
    pub colors: c_int,
    pub old_colors: c_int,
    pub frags: c_int,
    pub old_frags: c_int,
    pub playermodel: Name,
    pub old_model: Name,
    pub playerskin: Name,
    pub old_skin: Name,
    pub netaddress: Name,
    pub visibletime: [f32; MAX_EDICTS],
    pub csqcnumedicts: c_int,
    pub csqcentityscope: [u8; MAX_EDICTS],
    pub csqcentitysendflags: [u32; MAX_EDICTS],
    pub csqcentityframehistory: [CsqcFrame; 256],
    pub csqcentityframehistory_next: c_int,
    pub csqcentityframe_lastreset: c_int,
    pub nametime: f32,
    pub latestframenum: c_int,
    pub weaponmodel: Name,
    pub weaponmodelindex: c_int,
    pub clientcamera: c_int,
    pub entitydatabase: *mut c_void,
    pub entitydatabase4: *mut c_void,
    pub entitydatabase5: *mut crate::clents::Database5,
    pub statsdeltabits: [u8; MAX_CL_STATS / 8],
    pub stats: [c_int; MAX_CL_STATS],
    pub unreliablemsg_data: [u8; NET_MAXMESSAGE],
    pub unreliablemsg: sizebuf_t,
    pub unreliablemsg_splitpoints: c_int,
    pub unreliablemsg_splitpoint: [c_int; NET_MAXMESSAGE / 16],
    pub download_file: *mut c_void,
    pub download_expectedposition: c_int,
    pub download_started: bool,
    pub download_name: Name,
    pub download_deflate: bool,
    pub fixangle_angles_set: bool,
    pub fixangle_angles: [f32; 3],
    pub sv_demo_file: *mut c_void,
    pub num_skippedentityframes: c_int,
    pub lastmovesequence: u32,
}

/// where the C has them
const _: () = {
    if size_of::<usize>() == 8 {
        assert!(size_of::<Server>() == 9723432);
        assert!(offset_of!(Server, active) == 0);
        assert!(offset_of!(Server, paused) == 1);
        assert!(offset_of!(Server, pausedstart) == 8);
        assert!(offset_of!(Server, loadgame) == 16);
        assert!(offset_of!(Server, protocol) == 20);
        assert!(offset_of!(Server, time) == 24);
        assert!(offset_of!(Server, frametime) == 32);
        assert!(offset_of!(Server, spawnframe) == 40);
        assert!(offset_of!(Server, perf_acc_offset_samples) == 88);
        assert!(offset_of!(Server, lastcheck) == 92);
        assert!(offset_of!(Server, lastchecktime) == 96);
        assert!(offset_of!(Server, csqc_progcrc) == 104);
        assert!(offset_of!(Server, csqc_progsize) == 108);
        assert!(offset_of!(Server, csqc_progname) == 112);
        assert!(offset_of!(Server, world) == 240);
        assert!(offset_of!(Server, worldbasename) == 393776);
        assert!(offset_of!(Server, worldname) == 393904);
        assert!(offset_of!(Server, worldnamenoextension) == 394032);
        assert!(offset_of!(Server, worldmodel) == 394160);
        assert!(offset_of!(Server, model_precache) == 394168);
        assert!(offset_of!(Server, models) == 1442744);
        assert!(offset_of!(Server, sound_precache) == 1508280);
        assert!(offset_of!(Server, lightstyles) == 2032568);
        assert!(offset_of!(Server, state) == 2048952);
        assert!(offset_of!(Server, datagram) == 2048960);
        assert!(offset_of!(Server, datagram_buf) == 2048992);
        assert!(offset_of!(Server, reliable_datagram) == 2114528);
        assert!(offset_of!(Server, reliable_datagram_buf) == 2114560);
        assert!(offset_of!(Server, signon) == 2180096);
        assert!(offset_of!(Server, signon_buf) == 2180128);
        assert!(offset_of!(Server, connectfloodaddresses) == 2245664);
        assert!(offset_of!(Server, getstatusfloodaddresses) == 2250016);
        assert!(offset_of!(Server, particleeffectnamesloaded) == 2284832);
        assert!(offset_of!(Server, particleeffectname) == 2284833);
        assert!(offset_of!(Server, writeentitiestoclient_stats_culled_pvs) == 2809124);
        assert!(offset_of!(Server, writeentitiestoclient_stats_culled_trace) == 2809128);
        assert!(offset_of!(Server, writeentitiestoclient_stats_visibleentities) == 2809132);
        assert!(offset_of!(Server, writeentitiestoclient_stats_totalentities) == 2809136);
        assert!(offset_of!(Server, writeentitiestoclient_cliententitynumber) == 2809140);
        assert!(offset_of!(Server, writeentitiestoclient_clientnumber) == 2809144);
        assert!(offset_of!(Server, writeentitiestoclient_msg) == 2809152);
        assert!(offset_of!(Server, writeentitiestoclient_eyes) == 2809160);
        assert!(offset_of!(Server, writeentitiestoclient_numeyes) == 2809352);
        assert!(offset_of!(Server, writeentitiestoclient_pvs) == 2809360);
        assert!(offset_of!(Server, writeentitiestoclient_sendstates) == 2809368);
        assert!(offset_of!(Server, writeentitiestoclient_csqcsendstates) == 3071512);
        assert!(offset_of!(Server, numsendentities) == 3137048);
        assert!(offset_of!(Server, sendentities) == 3137056);
        assert!(offset_of!(Server, sendentitiesindex) == 9166368);
        assert!(offset_of!(Server, sententitiesmark) == 9428512);
        assert!(offset_of!(Server, sententities) == 9428516);
        assert!(offset_of!(Server, sententitiesconsideration) == 9559588);
        assert!(offset_of!(Server, csqcentityversion) == 9690660);
        assert!(size_of::<ServerStatic>() == 1352);
        assert!(offset_of!(ServerStatic, maxclients) == 0);
        assert!(offset_of!(ServerStatic, maxclients_next) == 4);
        assert!(offset_of!(ServerStatic, clients) == 8);
        assert!(offset_of!(ServerStatic, serverflags) == 16);
        assert!(offset_of!(ServerStatic, changelevel_issued) == 20);
        assert!(offset_of!(ServerStatic, serverinfo) == 21);
        assert!(offset_of!(ServerStatic, csqc_progdata) == 1304);
        assert!(offset_of!(ServerStatic, csqc_progsize_deflated) == 1312);
        assert!(offset_of!(ServerStatic, csqc_progdata_deflated) == 1320);
        assert!(offset_of!(ServerStatic, threaded) == 1328);
        assert!(offset_of!(ServerStatic, threadstop) == 1329);
        assert!(offset_of!(ServerStatic, threadmutex) == 1336);
        assert!(offset_of!(ServerStatic, thread) == 1344);
        assert!(size_of::<Client>() == 775024);
        assert!(offset_of!(Client, active) == 0);
        assert!(offset_of!(Client, clientconnectcalled) == 1);
        assert!(offset_of!(Client, prespawned) == 2);
        assert!(offset_of!(Client, spawned) == 3);
        assert!(offset_of!(Client, begun) == 4);
        assert!(offset_of!(Client, sendsignon) == 8);
        assert!(offset_of!(Client, rate) == 12);
        assert!(offset_of!(Client, rate_burstsize) == 16);
        assert!(offset_of!(Client, connecttime) == 24);
        assert!(offset_of!(Client, keepalivetime) == 32);
        assert!(offset_of!(Client, netconnection) == 40);
        assert!(offset_of!(Client, movesequence) == 48);
        assert!(offset_of!(Client, movement_count) == 52);
        assert!(offset_of!(Client, movement_highestsequence_seen) == 308);
        assert!(offset_of!(Client, cmd) == 312);
        assert!(offset_of!(Client, wishdir) == 456);
        assert!(offset_of!(Client, edict) == 472);
        assert!(offset_of!(Client, ping) == 480);
        assert!(offset_of!(Client, clmovement_disabletimeout) == 488);
        assert!(offset_of!(Client, clmovement_inputtimeout) == 496);
        assert!(offset_of!(Client, spawn_parms) == 500);
        assert!(offset_of!(Client, name) == 564);
        assert!(offset_of!(Client, old_name) == 692);
        assert!(offset_of!(Client, colors) == 820);
        assert!(offset_of!(Client, old_colors) == 824);
        assert!(offset_of!(Client, frags) == 828);
        assert!(offset_of!(Client, old_frags) == 832);
        assert!(offset_of!(Client, playermodel) == 836);
        assert!(offset_of!(Client, old_model) == 964);
        assert!(offset_of!(Client, playerskin) == 1092);
        assert!(offset_of!(Client, old_skin) == 1220);
        assert!(offset_of!(Client, netaddress) == 1348);
        assert!(offset_of!(Client, visibletime) == 1476);
        assert!(offset_of!(Client, csqcnumedicts) == 132548);
        assert!(offset_of!(Client, csqcentityscope) == 132552);
        assert!(offset_of!(Client, csqcentitysendflags) == 165320);
        assert!(offset_of!(Client, csqcentityframehistory) == 296392);
        assert!(offset_of!(Client, csqcentityframehistory_next) == 691656);
        assert!(offset_of!(Client, csqcentityframe_lastreset) == 691660);
        assert!(offset_of!(Client, nametime) == 691664);
        assert!(offset_of!(Client, latestframenum) == 691668);
        assert!(offset_of!(Client, weaponmodel) == 691672);
        assert!(offset_of!(Client, weaponmodelindex) == 691800);
        assert!(offset_of!(Client, clientcamera) == 691804);
        assert!(offset_of!(Client, entitydatabase) == 691808);
        assert!(offset_of!(Client, entitydatabase4) == 691816);
        assert!(offset_of!(Client, entitydatabase5) == 691824);
        assert!(offset_of!(Client, statsdeltabits) == 691832);
        assert!(offset_of!(Client, stats) == 691864);
        assert!(offset_of!(Client, unreliablemsg_data) == 692888);
        assert!(offset_of!(Client, unreliablemsg) == 758424);
        assert!(offset_of!(Client, unreliablemsg_splitpoints) == 758456);
        assert!(offset_of!(Client, unreliablemsg_splitpoint) == 758460);
        assert!(offset_of!(Client, download_file) == 774848);
        assert!(offset_of!(Client, download_expectedposition) == 774856);
        assert!(offset_of!(Client, download_started) == 774860);
        assert!(offset_of!(Client, download_name) == 774861);
        assert!(offset_of!(Client, download_deflate) == 774989);
        assert!(offset_of!(Client, fixangle_angles_set) == 774990);
        assert!(offset_of!(Client, fixangle_angles) == 774992);
        assert!(offset_of!(Client, sv_demo_file) == 775008);
        assert!(offset_of!(Client, num_skippedentityframes) == 775016);
        assert!(offset_of!(Client, lastmovesequence) == 775020);
    }
};
