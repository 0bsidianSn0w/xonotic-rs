// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Blub\0, David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/console.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Where the text goes on the screen: Con_DrawNotify, Con_DrawNotifyRect and the text part of Con_DrawConsole.

use super::buffer::{line, shown, xrs_conbuffer_fixtimes, ConBuffer};
use super::wrap::{Area, FontEnv, Wrap};
use super::{CON_MASK_CHAT, CON_MASK_DEVELOPER, CON_MASK_HIDENOTIFY, CON_MASK_INPUT};
use crate::msg::write::c_int_f64;
use crate::sys::dp_font_t;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null_mut;

extern "C" {
    /// DrawQ_String in white, with color codes; `color` null or the color to start with (-1: default) and to leave
    pub(super) fn xrs_con_drawstring(x: f32, y: f32, text: *const c_char, len: usize, size: f32, color: *mut c_int, font: *const dp_font_t) -> f32;
}

/// con_text_info_t: a block of text being drawn
struct Block<'a> {
    wrap: &'a Wrap,
    /// 0 = left, 0.5 = center, 1 = right
    alignment: f32,
    x: f32,
    y: f32,
    ymin: f32,
    ymax: f32,
    /// in front of continued lines
    continuation: &'static CStr,
}

impl Block<'_> {
    /// Con_DisplayLineFunc for each line on the screen: draws it if it is inside, and moves down
    unsafe fn draw(&mut self, l: *const super::buffer::LineInfo) -> c_int {
        let wrap = self.wrap;
        let (font, size, width) = (wrap.font, wrap.size, wrap.width);
        let mut color: c_int = -1;
        wrap.each(l, |text, len, used, continued| {
            let y = self.y;
            if !((y as f64) < self.ymin as f64 - 0.001 || y as f64 > (self.ymax - size) as f64 + 0.001) {
                let mut x = c_int_f64((self.x + (width - used) * self.alignment) as f64);
                if continued && !self.continuation.is_empty() {
                    x = c_int_f64(xrs_con_drawstring(x as f32, y, self.continuation.as_ptr(), self.continuation.count_bytes(), size, null_mut(), font) as f64);
                }
                if len > 0 {
                    xrs_con_drawstring(x as f32, y, text, len, size, &mut color, font);
                }
            }
            self.y += size;
        })
    }
}

/// xrs_connotify_t of console.c: the cvars of the notify and chat areas, and where the input line goes
#[repr(C)]
pub struct Notify {
    con: *mut ConBuffer,
    notifyfont: *const dp_font_t,
    chatfont: *const dp_font_t,
    /// cl.time
    time: f64,
    env: FontEnv,
    conwidth: f32,
    conheight: f32,
    notify: f32,
    notifytime: f32,
    notifysize: f32,
    notifyalign: f32,
    chattime: f32,
    chatsize: f32,
    chatwidth: f32,
    chatrect_x: f32,
    chatrect_y: f32,
    /// number of chat lines
    chat: c_int,
    chatpos: c_int,
    chatrect: c_int,
    /// in: y is where the text starts. Out: the position of the input line
    x: f32,
    y: f32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Notify>() == 136);

/// a rectangle of the last lines that fit the masks
struct Rect {
    must: u32,
    mustnot: u32,
    /// in seconds, 0: any
    maxage: f32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    align_x: f32,
    align_y: f32,
}

/// Con_DrawNotifyRect: returns how many lines on the screen it used
unsafe fn rect(n: &Notify, area: Area, size: f32, r: Rect) -> c_int {
    let maxlines = c_int_f64((r.height / size + 0.01).floor() as f64);
    let oldest = n.time - r.maxage as f64;
    let old = |l: *const super::buffer::LineInfo| r.maxage != 0.0 && (*l).addtime < oldest;
    let continuation = if area == Area::Chat { c"^3 ... " } else { c"" };
    let font = if area == Area::Chat { n.chatfont } else { n.notifyfont };
    let wrap = Wrap::new(area, &n.env, font, size, r.width, continuation.as_ptr());

    // find the first line to draw: backwards, adding up the wrapped lines. Times never decrease along the buffer
    // (FixTimes shifts all of them when time goes back), so all lines before one that is too old are too old.
    let mut lines: c_int = 0;
    let mut skip: c_int = 0;
    let mut first = (*n.con).lines_count;
    let mut i = first - 1;
    while i >= 0 {
        let l = line(n.con, i);
        if old(l) {
            break;
        }
        if shown((*l).mask, r.must, r.mustnot) {
            first = i;
            let sum = lines.wrapping_add(wrap.count(l));
            if sum >= maxlines {
                skip = sum.wrapping_sub(maxlines);
                lines = maxlines;
                break;
            }
            lines = sum;
        }
        i -= 1;
    }

    let y = r.y + r.align_y * (r.height - lines as f32 * size) - skip as f32 * size;
    let mut block = Block { wrap: &wrap, alignment: r.align_x, x: r.x, y, ymin: r.y, ymax: r.y + r.height, continuation };
    // drawing may print (a font that can't be loaded), so the count is read again
    let mut i = first;
    while i < (*n.con).lines_count {
        let l = line(n.con, i);
        if shown((*l).mask, r.must, r.mustnot) && !old(l) {
            block.draw(l);
        }
        i += 1;
    }
    lines
}

/// Con_DrawNotify up to the input line: the last lines over the game, and the chat area if there is one
///
/// # Safety
/// `n` is valid with its pointers, con_mutex held.
#[no_mangle]
pub unsafe extern "C" fn xrs_con_drawnotify(n: &mut Notify) {
    xrs_conbuffer_fixtimes(n.con, n.time);
    let top = n.y;
    let chat = n.chat;
    let (mut notifystart, mut chatstart) = (top, 0.0);
    if chat != 0 || n.chatrect == 0 {
        if n.chatpos == 0 {
            // chat, input line, notify
            chatstart = top;
            notifystart = top + chat.wrapping_add(1) as f32 * n.chatsize;
        } else if n.chatpos > 0 {
            // notify, chatpos - 1 empty lines, chat, input
            chatstart = top + (n.notify + (n.chatpos - 1) as f32) * n.notifysize;
        } else {
            // notify, space, chat, input, -chatpos - 1 empty lines
            chatstart = n.conheight - n.chatpos.wrapping_neg().wrapping_sub(1).wrapping_add(chat).wrapping_add(1) as f32 * n.chatsize;
        }
    }

    let r = Rect {
        must: 0,
        mustnot: CON_MASK_INPUT | CON_MASK_HIDENOTIFY | if chat != 0 { CON_MASK_CHAT } else { 0 } | CON_MASK_DEVELOPER,
        maxage: n.notifytime,
        x: 0.0,
        y: notifystart,
        width: n.conwidth,
        height: n.notify * n.notifysize,
        align_x: n.notifyalign,
        align_y: 0.0,
    };
    let used = rect(n, Area::Notify, n.notifysize, r);
    n.x = 0.0;
    n.y = notifystart + n.notifysize * used as f32;
    if n.chatrect != 0 {
        n.x = n.chatrect_x * n.conwidth;
        n.y = n.chatrect_y * n.conheight;
    } else if chat != 0 {
        n.y = chatstart;
    }
    if chat != 0 {
        let height = chat as f32 * n.chatsize;
        let r = Rect { must: CON_MASK_CHAT, mustnot: CON_MASK_INPUT, maxage: n.chattime, x: n.x, y: n.y, width: n.conwidth * n.chatwidth, height, align_x: 0.0, align_y: 1.0 };
        rect(n, Area::Chat, n.chatsize, r);
        n.y += height;
    }
}

/// xrs_condraw_t of console.c: the open console
#[repr(C)]
pub struct Console {
    con: *mut ConBuffer,
    font: *const dp_font_t,
    /// con_backscroll: lines up from the bottom
    backscroll: *mut c_int,
    env: FontEnv,
    conwidth: f32,
    textsize: f32,
    /// con_vislines
    vislines: c_int,
    mustnot: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Console>() == 80);

/// Con_LineHeight: the wrapped height of a line, worked out once
unsafe fn height(wrap: &Wrap, l: *mut super::buffer::LineInfo) -> c_int {
    if (*l).height == -1 {
        (*l).height = wrap.count(l);
    }
    (*l).height
}

/// Con_LastVisibleLine: the last visible line and how much of it is shown, from con_backscroll
unsafe fn last_visible(c: &Console, wrap: &Wrap) -> (c_int, c_int) {
    if *c.backscroll < 0 {
        *c.backscroll = 0;
    }
    let back = *c.backscroll;
    let mut seen: c_int = 0;
    let mut last = 0;
    let mut i = (*c.con).lines_count - 1;
    while i >= 0 {
        let l = line(c.con, i);
        if shown((*l).mask, 0, c.mustnot) {
            let h = height(wrap, l);
            last = i;
            if seen.wrapping_add(h) > back && seen <= back {
                return (last, seen.wrapping_add(h).wrapping_sub(back));
            }
            seen = seen.wrapping_add(h);
        }
        i -= 1;
    }
    // scrolled past the top: scroll so that one line is visible
    *c.backscroll = seen.wrapping_sub(1);
    (last, 1)
}

/// The text of Con_DrawConsole, from the bottom up
///
/// # Safety
/// `c` is valid with its pointers, con_mutex held.
#[no_mangle]
pub unsafe extern "C" fn xrs_con_drawconsole(c: &Console) {
    if (*c.con).lines_count <= 0 {
        return;
    }
    let size = c.textsize;
    let wrap = Wrap::new(Area::Console, &c.env, c.font, size, c.conwidth, c"".as_ptr());
    let ymax = c.vislines as f32 - 2.0 * size;
    let (last, shown_of_last) = last_visible(c, &wrap);
    let mut y = ymax - size;
    if shown_of_last != 0 {
        y += (*line(c.con, last)).height.wrapping_sub(shown_of_last) as f32 * size;
    }
    let mut i = last;
    loop {
        let l = line(c.con, i);
        if shown((*l).mask, 0, c.mustnot) {
            let top = y - height(&wrap, l).wrapping_sub(1) as f32 * size;
            let mut block = Block { wrap: &wrap, alignment: 0.0, x: 0.0, y: top, ymin: 0.0, ymax, continuation: c"" };
            y -= block.draw(l) as f32 * size;
        }
        if i == 0 || y < 0.0 {
            break;
        }
        i -= 1;
    }
}
