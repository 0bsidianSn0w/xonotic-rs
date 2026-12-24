// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/snd_main.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Starting sounds (SND_PickChannel, S_PlaySfxOnChannel, S_StartSound_StartPosition_Flags) and finding the channel of
//! an entity.

use super::convert::{c_int, c_int_f64};
use super::{Channel, Sfx, Sound, AMBIENTS, DYNAMIC, FLAG_FORCELOOP, FLAG_FULLVOLUME, FLAG_LOCALSOUND, FLAG_PAUSED};
use core::ffi::{c_int, c_uint};
use core::sync::atomic::{AtomicPtr, Ordering};

/// IS_CHAN_SINGLE: entity channels that play one sound at a time; the others are automatic
fn is_single(entchannel: c_int) -> bool {
    (1..=127).contains(&entchannel)
}

/// index of the first channel in `range` that belongs to this entity and entity channel (playing or not)
///
/// # Safety
/// `channels`: at least `range.end` channels
unsafe fn find(channels: *const Channel, mut range: core::ops::Range<usize>, entnum: c_int, entchannel: c_int) -> Option<usize> {
    range.find(|&i| {
        let ch = channels.add(i);
        (*ch).entnum == entnum && (*ch).entchannel == entchannel
    })
}

impl Sound {
    /// SND_PickChannel: the channel for a new sound of this entity, already stopped, or None if all are taken by
    /// sounds that may not be replaced.
    unsafe fn pick(&self, entnum: c_int, entchannel: c_int) -> Option<usize> {
        // entity channels try to replace the existing sound on the channel
        if is_single(entchannel) {
            if let Some(i) = find(self.channels, AMBIENTS..AMBIENTS + DYNAMIC, entnum, entchannel) {
                // always override sound from same entity
                (self.stop)(i as c_uint, true, false);
                return Some(i);
            }
        }

        // there was no channel to override, so look for the first empty one, or else the one that ends first
        let mut first_to_die = None;
        let mut first_life_left = c_int::MAX;
        let from_view = self.is_view(entnum);
        for i in 0..DYNAMIC {
            let index = AMBIENTS + i;
            if (*self.playing)[i / 64] >> (i % 64) & 1 == 0 {
                return Some(index);
            }
            let ch = self.channels.add(index);
            let sfx = Sound::sfx(ch);
            if sfx.is_null() {
                return Some(index);
            }
            // don't let monster sounds override player sounds
            if !from_view && self.is_view((*ch).entnum) {
                continue;
            }
            // don't override looped sounds
            if (*ch).flags & FLAG_FORCELOOP != 0 || (*sfx).loopstart < (*sfx).total_length {
                continue;
            }
            let life_left = c_int_f64((*sfx).total_length as f64 - (*ch).position);
            if life_left < first_life_left {
                first_life_left = life_left;
                first_to_die = Some(index);
            }
        }
        if let Some(i) = first_to_die {
            (self.stop)(i as c_uint, true, false);
        }
        first_to_die
    }

    /// S_PlaySfxOnChannel
    #[allow(clippy::too_many_arguments)]
    unsafe fn play(&self, sfx: *mut Sfx, index: usize, flags: c_uint, origin: [f32; 3], fvol: f32, attenuation: f32, isstatic: bool, entnum: c_int, entchannel: c_int, startpos: c_int, fspeed: f32) {
        let looped = (*sfx).loopstart < (*sfx).total_length;
        if (if looped || flags & FLAG_FORCELOOP != 0 { self.start_looping } else { self.start_nonlooping }) == 0 {
            return;
        }

        // Initialize the channel
        // a crash was reported on an in-use channel, so check here...
        let ch = self.channels.add(index);
        if !Sound::sfx(ch).is_null() {
            (self.printf)(c"S_PlaySfxOnChannel(%s): channel %i already in use??  Clearing.\n".as_ptr(), (*sfx).name.as_ptr(), index as c_int);
            (self.stop)(index as c_uint, true, false);
        }
        // We MUST set sfx LAST because otherwise we could crash a threaded mixer
        // (otherwise we'd have to call SndSys_LockRenderBuffer here)
        core::ptr::write_bytes(ch, 0, 1);
        (*ch).origin = origin;
        (*ch).flags = flags;
        (*ch).position = startpos as f64; // start of the sound
        (*ch).entnum = entnum;
        (*ch).entchannel = entchannel;
        if isstatic {
            if !looped && self.quake_protocol {
                (self.dprintf)(c"Quake compatibility warning: Static sound \"%s\" is not looped\n".as_ptr(), (*sfx).name.as_ptr());
            }
            (*ch).distfade = attenuation / (64.0 * self.soundradius);
        } else {
            (*ch).distfade = attenuation / self.soundradius;
        }
        (*ch).basevolume = fvol;
        (*ch).basespeed = fspeed;
        self.spatialize(ch, isstatic, sfx);

        if let Some(i) = index.checked_sub(AMBIENTS).filter(|&i| i < DYNAMIC) {
            (*self.playing)[i / 64] |= 1 << (i % 64);
        }
        // finally, set the sfx pointer, so the channel becomes valid for playback and will be noticed by the mixer
        AtomicPtr::from_ptr(&raw mut (*ch).sfx).store(sfx, Ordering::Release);
    }

    /// the part of S_StartSound_StartPosition_Flags for changevolume_sfx: changes a playing sound
    unsafe fn change(&self, index: usize, fvol: f32, attenuation: f32, flags: c_int, fspeed: f32) {
        let ch = self.channels.add(index);
        (*ch).basevolume = fvol;
        (*ch).basespeed = fspeed;
        // goes on as long as either set of flags could have more, looking at the new ones
        let mut i: c_int = 1;
        while i > 0 && (i <= flags || i <= (*ch).flags as c_int) {
            let bit = i as c_uint;
            if (flags as c_uint ^ (*ch).flags) & bit & (FLAG_FORCELOOP | FLAG_LOCALSOUND | FLAG_PAUSED | FLAG_FULLVOLUME) != 0 {
                (*ch).flags ^= bit;
            }
            i = i.wrapping_shl(1);
        }
        (*ch).distfade = attenuation / self.soundradius;
        self.spatialize(ch, false, Sound::sfx(ch));
    }

    /// Where to start a sound that would start at 0. If an identical sound has also been started this frame, offset
    /// the pos a bit to keep it from just making the first one louder.
    unsafe fn offset(&self, target: usize, sfx: *const Sfx, fspeed: f32) -> c_int {
        for w in 0..super::PLAYING_WORDS {
            let mut bits = (*self.playing)[w];
            while bits != 0 {
                let index = AMBIENTS + w * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let ch = self.channels.add(index);
                if index == target || Sound::sfx(ch) as *const Sfx != sfx || (*ch).position != 0.0 || (*ch).basespeed != fspeed {
                    continue;
                }
                // calculate max offset
                let maxtime = self.random_time;
                let ticsdelta = self.random_tics;
                let maxdelta = if ticsdelta == 0.0 || ticsdelta.abs() > maxtime.abs() { maxtime } else { ticsdelta.abs() * if maxtime > 0.0 { 1.0 } else { -1.0 } };
                // use negative pos offset to delay this sound effect
                return c_int_f64((self.random)(maxdelta * (*sfx).format.speed as f32));
            }
        }
        0
    }
}

/// S_StartSound_StartPosition_Flags after its checks: the channel, or -1. `change`: `sfx` is changevolume_sfx.
///
/// # Safety
/// `s` as snd_main.c sets it up, `sfx` valid, `origin` 3 floats
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_snd_start(s: *const Sound, entnum: c_int, entchannel: c_int, sfx: *mut Sfx, origin: *const [f32; 3], fvol: f32, attenuation: f32, startposition: f32, flags: c_int, fspeed: f32, change: bool) -> c_int {
    let s = &*s;
    if change {
        if !is_single(entchannel) {
            return -1;
        }
        let Some(i) = find(s.channels, AMBIENTS..AMBIENTS + DYNAMIC, entnum, entchannel) else { return -1 };
        s.change(i, fvol, attenuation, flags, fspeed);
        return i as c_int;
    }
    let Some(target) = s.pick(entnum, entchannel) else { return -1 };
    let mut startpos = c_int(startposition * (*sfx).format.speed as f32);
    if startpos == 0 {
        startpos = s.offset(target, sfx, fspeed);
    }
    s.play(sfx, target, flags as c_uint, *origin, fvol, attenuation, false, entnum, entchannel, startpos, fspeed);
    target as c_int
}

/// S_StaticSound after its checks: plays a sound of the map on channel `index`.
///
/// # Safety
/// as `xrs_snd_start`, `index` less than MAX_CHANNELS
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_start_static(s: *const Sound, index: c_uint, sfx: *mut Sfx, origin: *const [f32; 3], fvol: f32, attenuation: f32) {
    (*s).play(sfx, index as usize, FLAG_FORCELOOP, *origin, fvol, attenuation, true, 0, 0, 0, 1.0);
}

/// The first of `count` channels that belongs to this entity and entity channel, or -1.
///
/// # Safety
/// `channels`: `count` channels
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_find_channel(channels: *const Channel, count: c_uint, entnum: c_int, entchannel: c_int) -> c_int {
    find(channels, 0..count as usize, entnum, entchannel).map_or(-1, |i| i as c_int)
}

/// S_GetChannelPosition: in seconds, or -1 if nothing plays. Not accurate, the mixer is ahead of what is heard.
///
/// # Safety
/// `ch` valid
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_position(ch: *const Channel) -> f32 {
    let sfx = Sound::sfx(ch);
    if sfx.is_null() {
        return -1.0;
    }
    ((*ch).position / (*sfx).format.speed as f64) as f32
}
