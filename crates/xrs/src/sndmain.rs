// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2003-2005 Mathieu Olivier
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/snd_main.c, engine/snd_mem.c, engine/snd_wav.c and engine/snd_ogg.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Sound channels and sound files: engine/snd_main.c, snd_mem.c, snd_wav.c and snd_ogg.c. The mixing loops are
//! sndmix.rs. SDL, libvorbis, files, memory, locks and cvars stay in the engine, which calls in here with a `Sound`:
//! its tables, the functions needed from it, and the cvar values of the moment.
//!
//! Exact: the same values in every channel, the same channel for a new sound, the same calls of the random generator.
//!
//! Threads: the audio thread mixes from `channels` while the main thread changes them, and only stopping a channel
//! takes the lock (S_StopChannel, in C). So channels are read and written through raw pointers, never borrowed, and
//! a started channel gets its `sfx` last. Nothing here locks or allocates on its own.

/// starting sounds: which channel, from where
pub mod channels;
/// C's conversions of floats to integers
mod convert;
/// speaker layouts
pub mod layout;
/// S_LoadSound: which files to try
pub mod load;
/// Ogg Vorbis: tags, the decoded buffer of a stream
pub mod ogg;
/// S_PaintAndSubmit: how much to mix, and to where in the ring buffer
pub mod paint;
/// the list of known sounds by name
pub mod sfxlist;
/// volume of a channel at each speaker
pub mod spatial;
/// what S_Update does with every channel
pub mod update;
/// WAV files
pub mod wav;

use core::ffi::{c_char, c_int, c_uint, c_void};
use core::mem::{offset_of, size_of};

/// SND_LISTENERS
pub const LISTENERS: usize = 8;
/// NUM_AMBIENTS: channels 0 to 3 are the ambient sounds of the map
pub const AMBIENTS: usize = 4;
/// MAX_DYNAMIC_CHANNELS: entity sounds, after the ambient ones
pub const DYNAMIC: usize = 512;
/// where the static sounds of the map start
pub const STATICS: usize = AMBIENTS + DYNAMIC;
/// MAX_EDICTS: entity numbers from here on are CSQC's
pub const MAX_EDICTS: c_int = 32768;
/// words of the set of dynamic channels that may be playing
pub const PLAYING_WORDS: usize = DYNAMIC / 64;

pub const FLAG_FORCELOOP: c_uint = 1 << 1;
pub const FLAG_LOCALSOUND: c_uint = 1 << 2;
pub const FLAG_PAUSED: c_uint = 1 << 3;
pub const FLAG_FULLVOLUME: c_uint = 1 << 4;

/// snd_format_t
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Format {
    pub speed: c_uint,
    pub width: u16,
    pub channels: u16,
}

/// sfx_t
#[repr(C)]
pub struct Sfx {
    pub name: [c_char; 128],
    pub next: *mut Sfx,
    pub memsize: usize,
    pub format: Format,
    pub flags: c_uint,
    pub loopstart: c_uint,
    pub total_length: c_uint,
    pub fetcher: *const c_void,
    pub fetcher_data: *mut c_void,
    pub volume_mult: f32,
    pub volume_peak: f32,
}

/// channel_t
#[repr(C)]
pub struct Channel {
    pub sfx: *mut Sfx,
    pub basevolume: f32,
    pub flags: c_uint,
    pub entnum: c_int,
    pub entchannel: c_int,
    pub origin: [f32; 3],
    pub distfade: f32,
    pub fetcher_data: *mut c_void,
    pub prologic_invert: c_int,
    pub basespeed: f32,
    pub mixspeed: f32,
    pub volume: [f32; LISTENERS],
    pub position: f64,
}

/// listener_t
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Listener {
    pub channel_unswapped: c_int,
    pub yawangle: f32,
    pub dotscale: f32,
    pub dotbias: f32,
    pub ambientvolume: f32,
}

/// speakerlayout_t
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SpeakerLayout {
    pub name: *const c_char,
    pub channels: c_uint,
    pub listeners: [Listener; LISTENERS],
}

/// Con_Printf, Con_DPrintf
pub type Printf = unsafe extern "C" fn(*const c_char, ...);

/// xrs_snd_t of snd_main.c
#[repr(C)]
pub struct Sound {
    // engine functions
    pub printf: Printf,
    pub dprintf: Printf,
    /// S_StopChannel(channel, lockmutex, freesfx)
    pub stop: unsafe extern "C" fn(c_uint, bool, bool),
    /// moves a channel's origin along with its entity; may set entnum to MAX_EDICTS
    pub follow: unsafe extern "C" fn(*mut Channel),
    /// is the listener shut off from this point?
    pub occluded: unsafe extern "C" fn(*const f32) -> bool,
    /// cvar snd_channel%dvolume for entity channels outside 0 to 7
    pub channel_volume: unsafe extern "C" fn(c_int) -> f32,
    /// lhrandom(0, max)
    pub random: unsafe extern "C" fn(f32) -> f64,

    // tables
    pub channels: *mut Channel,
    pub total_channels: *const c_uint,
    /// a bit for every dynamic channel that may have an sfx. Only the main thread starts sounds and changes this, so
    /// a clear bit is certain, while a set bit can be out of date (the mixer has stopped the sound).
    pub playing: *mut [u64; PLAYING_WORDS],
    pub layout: *const SpeakerLayout,
    pub listener_origin: *const [f32; 3],
    pub spatial: *mut spatial::Spatial,
    /// cvar values by kind of entity (CSQC, world, player, other) and entity channel, then for all by entity channel
    pub volumes: [[*const f32; 8]; 5],

    // values for this call (S_XrsValues)
    pub staticvolume: f32,
    pub volume: f32,
    pub maxchannelvolume: f32,
    pub mastervolume: f32,
    pub soundradius: f32,
    pub attenuation_exponent: f32,
    pub attenuation_decibel: f32,
    pub frontangle: f32,
    pub prologic: c_int,
    pub occlusion: c_int,
    pub viewentity: c_int,
    /// CL_VM_GetViewEntity()
    pub viewentity_csqc: c_int,
    pub maxclients: c_int,
    /// connected and cl_gameplayfix_soundsmovewithentities
    pub follows: bool,

    // more values, only for starting a sound (S_XrsStartValues)
    pub quake_protocol: bool,
    pub start_looping: c_int,
    pub start_nonlooping: c_int,
    pub random_time: f32,
    /// snd_identicalsoundrandomization_tics times the server's last tic, 0 if not connected
    pub random_tics: f32,
}

// snd_main.c checks the same numbers
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<Sfx>() == 192 && offset_of!(Sfx, format) == 144 && offset_of!(Sfx, total_length) == 160);
    assert!(offset_of!(Sfx, fetcher) == 168 && offset_of!(Sfx, volume_peak) == 188);
    assert!(size_of::<Channel>() == 104 && offset_of!(Channel, origin) == 24 && offset_of!(Channel, volume) == 60 && offset_of!(Channel, position) == 96);
    assert!(size_of::<SpeakerLayout>() == 176 && size_of::<Listener>() == 20 && offset_of!(SpeakerLayout, listeners) == 12);
    assert!(offset_of!(Sound, volumes) == 104 && offset_of!(Sound, staticvolume) == 424 && offset_of!(Sound, follows) == 476 && offset_of!(Sound, random_tics) == 492 && size_of::<Sound>() == 496);
};

impl Sound {
    #[inline(always)]
    fn is_view(&self, entnum: c_int) -> bool {
        entnum == self.viewentity || entnum == self.viewentity_csqc
    }

    /// `sfx` of a channel. The mixer clears it when a sound ends, so read it once and use that value.
    ///
    /// # Safety
    /// `ch` valid
    #[inline(always)]
    unsafe fn sfx(ch: *const Channel) -> *mut Sfx {
        core::ptr::read_volatile(&raw const (*ch).sfx)
    }
}
