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

//! S_PaintAndSubmit: when the main thread mixes (recording, benchmarks, -simsound, sound modules without a thread),
//! how much, and where in the ring buffer. With SDL the audio thread mixes, and this ends early.

use super::convert::c_uint_f64;
use super::{Format, Printf};
use core::ffi::{c_int, c_uint, c_void};
use core::mem::{offset_of, size_of};

/// snd_ringbuffer_t
#[repr(C)]
pub struct RingBuffer {
    pub format: Format,
    pub ring: *mut u8,
    pub maxframes: c_uint,
    pub startframe: c_uint,
    pub endframe: c_uint,
}

/// xrs_snd_paint_t of snd_main.c
#[repr(C)]
pub struct Paint {
    pub printf: Printf,
    pub dprintf: Printf,
    /// SndSys_GetSoundTime
    pub sound_time: unsafe extern "C" fn() -> c_uint,
    /// SndSys_LockRenderBuffer, SndSys_UnlockRenderBuffer, SndSys_Submit
    pub lock: unsafe extern "C" fn() -> bool,
    pub unlock: unsafe extern "C" fn(),
    pub submit: unsafe extern "C" fn(),
    /// S_MixToBuffer
    pub mix: unsafe extern "C" fn(*mut c_void, c_uint),
    pub soundtime: *mut c_uint,
    pub extrasoundtime: *mut c_uint,
    pub usethreadedmixing: *mut bool,
    /// null in builds without video capture
    pub recording_sound: *mut bool,

    // state between calls
    pub soundtimehack: c_int,
    pub oldsoundtime: c_uint,

    // values for this call
    pub buffer: *mut RingBuffer,
    /// cl.mtime[0]
    pub demotime: f64,
    /// time since the sound was started
    pub realtime: f64,
    /// cls.capturevideo
    pub capture_frame: f64,
    pub capture_framerate: f64,
    pub capture_soundrate: c_int,
    /// cvar _snd_mixahead
    pub mixahead: f32,
    pub capture_realtime: bool,
    pub capture_active: bool,
    pub timedemo: bool,
    pub simsound: bool,
    pub threaded: bool,
    pub blocked: bool,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<RingBuffer>() == 32 && offset_of!(RingBuffer, ring) == 8 && offset_of!(RingBuffer, endframe) == 24);
    assert!(offset_of!(Paint, soundtimehack) == 88 && offset_of!(Paint, buffer) == 96 && offset_of!(Paint, mixahead) == 140 && offset_of!(Paint, blocked) == 149 && size_of::<Paint>() == 152);
};

/// `time` rounded up to a multiple of the render buffer size, to avoid modifying the current position in the buffer:
/// some modules write directly to a shared (DMA) buffer
fn whole_buffers(time: c_uint, maxframes: c_uint) -> c_uint {
    let time = time.wrapping_add(maxframes).wrapping_sub(1);
    time - time.checked_rem(maxframes).unwrap_or(0)
}

impl RingBuffer {
    fn frame_size(&self) -> usize {
        self.format.width as usize * self.format.channels as usize
    }
}

/// The frame to mix up to: ahead of what is playing, but not over what hasn't been played.
fn end_time(p: &Paint, soundtime: c_uint, paintedtime: c_uint, speed: c_uint, free: c_uint) -> c_uint {
    let ahead = p.mixahead * speed as f32;
    let ahead = if p.soundtimehack != 0 {
        ahead as f64
    } else {
        // after a long frame more
        let last = soundtime.wrapping_sub(p.oldsoundtime).wrapping_mul(3) as f64;
        let most = 0.3 * (speed as f32) as f64;
        let last = if last < most { last } else { most };
        if ahead as f64 > last { ahead as f64 } else { last }
    };
    soundtime.wrapping_add(c_uint_f64(ahead)).min(paintedtime.wrapping_add(free))
}

/// S_PaintAndSubmit. Returns the milliseconds of sound in the buffer, or -1 if it didn't mix.
///
/// # Safety
/// `p` as snd_main.c sets it up
#[no_mangle]
pub unsafe extern "C" fn xrs_snd_paint(p: *mut Paint) -> i64 {
    let p = &mut *p;
    // the audio thread changes the frame numbers as well
    let rb = p.buffer;
    let format = (*rb).format;
    let maxframes = (*rb).maxframes;
    let speed = format.speed as f64;

    // Update sound time
    let mut threaded = false;
    let hack;
    let mut newsoundtime;
    if p.timedemo {
        // SUPER NASTY HACK to mix non-realtime sound for more reliable benchmarking
        hack = 1;
        newsoundtime = c_uint_f64(p.demotime * speed);
    } else if p.capture_soundrate != 0 && !p.capture_realtime {
        // SUPER NASTY HACK to record non-realtime sound
        hack = 2;
        newsoundtime = c_uint_f64(p.capture_frame * speed / p.capture_framerate);
    } else if p.simsound {
        hack = 3;
        newsoundtime = c_uint_f64(p.realtime * speed);
    } else {
        threaded = p.threaded && p.capture_soundrate == 0;
        hack = 0;
        newsoundtime = 0;
    }
    *p.usethreadedmixing = threaded;
    if hack == 0 {
        newsoundtime = (p.sound_time)();
    }

    // if the soundtimehack state changes we need to reset the soundtime
    if p.soundtimehack != hack {
        *p.soundtime = newsoundtime;
        (*rb).endframe = newsoundtime;
        (*rb).startframe = newsoundtime;
        // Mute the contents of the submission buffer
        if p.simsound || (p.lock)() {
            core::ptr::write_bytes((*rb).ring, if format.width == 1 { 0x80 } else { 0 }, maxframes as usize * (*rb).frame_size());
            if !p.simsound {
                (p.unlock)();
            }
        }
    }
    p.soundtimehack = hack;

    // mixing is always required here when capturing, even if output is muted
    // (capture doesn't use threaded/callback mode)
    if hack == 0 && p.blocked && !p.capture_active {
        return -1;
    }
    if threaded {
        return -1; // the audio thread will mix its own data
    }

    newsoundtime = newsoundtime.wrapping_add(*p.extrasoundtime);
    let old = *p.soundtime;
    let recording = p.capture_soundrate != 0;
    if newsoundtime < old {
        if !p.recording_sound.is_null() && recording != *p.recording_sound {
            // add some time to extrasoundtime make newsoundtime higher
            let additionaltime = whole_buffers(old - newsoundtime, maxframes);
            *p.extrasoundtime = (*p.extrasoundtime).wrapping_add(additionaltime);
            newsoundtime = newsoundtime.wrapping_add(additionaltime);
            (p.dprintf)(c"S_PaintAndSubmit: new extra sound time = %u\n".as_ptr(), *p.extrasoundtime);
        } else if hack == 0 {
            (p.printf)(c"S_PaintAndSubmit: WARNING: newsoundtime < soundtime (%u < %u)\n".as_ptr(), newsoundtime, old);
        }
    }
    let soundtime = newsoundtime;
    *p.soundtime = soundtime;
    if !p.recording_sound.is_null() {
        *p.recording_sound = recording;
    }

    if !p.simsound && !(p.lock)() {
        // If the lock failed, stop here
        (p.dprintf)(c">> S_PaintAndSubmit: SndSys_LockRenderBuffer() failed\n".as_ptr());
        return -1;
    }

    // Check to make sure that we haven't overshot
    let mut paintedtime = (*rb).endframe.max(soundtime);
    // mix ahead of current position
    let used = (*rb).endframe.wrapping_sub((*rb).startframe);
    let endtime = end_time(p, soundtime, paintedtime, format.speed, maxframes.wrapping_sub(used));
    while paintedtime < endtime && maxframes != 0 {
        // up to the end of the ring buffer (in case of wrapping)
        let start = paintedtime % maxframes;
        let frames = (endtime - paintedtime).min(maxframes - start);
        (p.mix)((*rb).ring.add(start as usize * (*rb).frame_size()) as *mut c_void, frames);
        paintedtime += frames;
        (*rb).endframe = paintedtime;
    }
    if !p.simsound {
        (p.unlock)();
    }

    // Remove outdated samples from the ring buffer, if any
    if (*rb).startframe < soundtime {
        (*rb).startframe = soundtime;
    }
    if p.simsound {
        (*rb).startframe = (*rb).endframe;
    } else {
        (p.submit)();
    }
    p.oldsoundtime = soundtime;
    (*rb).endframe.wrapping_sub((*rb).startframe).wrapping_mul(1000).checked_div(format.speed).unwrap_or(0) as i64
}

/// S_Startup: the extra time that keeps the sound time from decreasing when the sound module has already run.
#[no_mangle]
pub extern "C" fn xrs_snd_extra_time(oldpaintedtime: c_uint, maxframes: c_uint) -> c_uint {
    whole_buffers(oldpaintedtime, maxframes)
}
