// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and EvilTypeGuy
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cmd.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Console commands and cvars (replaces the text handling and the lookups of engine/cmd.c and engine/cvar.c).

//! What happens to a command before it runs: $cvar, ${cvar function}, and in aliases the parameters $1, $2-, $* and
//! $#, are replaced by their values. The rules are explained in cmd.c at Cmd_PreprocessString.

use super::buffer::xrs_cbuf_insert_text;
use super::engine::{com_token, com_token_len, dpsnprintf, libc::strtol, Con_Printf};
use super::engine::warn_text;
use super::lookup;
use super::types::{Alias, CmdState, CF_PRIVATE, MAX_INPUTLINE};
use crate::msg::token::xrs_com_parsetoken_console;
use crate::vmstr::{bytes, find_either, number::digits, Out};
use core::ffi::c_char;
use core::ptr::{addr_of, addr_of_mut, null, null_mut};

/// which characters Cmd_QuoteString escapes: " and \ with a backslash, $ by doubling it
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Quoted {
    quote: bool,
    backslash: bool,
    dollar: bool,
}

impl Quoted {
    pub const ALL: Quoted = Quoted { quote: true, backslash: true, dollar: true };
    /// for values that are put between quotes
    const VALUE: Quoted = Quoted { quote: true, backslash: true, dollar: false };
    const DOLLAR: Quoted = Quoted { quote: false, backslash: false, dollar: true };

    /// index of the next character to escape, or the length
    #[inline(always)]
    fn next(self, s: &[u8]) -> usize {
        match self {
            Quoted::VALUE => find_either(s, b'"', b'\\'),
            Quoted::DOLLAR => find_either(s, b'$', b'$'),
            _ => s.iter().position(|c| match c {
                b'"' => self.quote,
                b'\\' => self.backslash,
                b'$' => self.dollar,
                _ => false,
            }),
        }
        .unwrap_or(s.len())
    }
}

/// Gives `s` with escapes to `put`, piece by piece, up to `max` characters. An escaped character that doesn't fit
/// whole ends it. False if something is missing.
#[inline]
pub(super) fn quote(mut s: &[u8], which: Quoted, mut max: usize, mut put: impl FnMut(&[u8])) -> bool {
    loop {
        let run = which.next(s);
        let n = run.min(max);
        put(&s[..n]);
        max -= n;
        if n < run {
            return false;
        }
        let Some(&c) = s.get(run) else { return true };
        if max < 2 {
            return false;
        }
        put(match c {
            b'"' => b"\\\"",
            b'\\' => b"\\\\",
            _ => b"$$",
        });
        max -= 2;
        s = &s[run + 1..];
    }
}

/// Cmd_QuoteString
///
/// # Safety
/// `out` has room for `outlen` bytes, `input` and `quoteset` are NUL-terminated and don't overlap it.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_quote_string(out: *mut c_char, outlen: usize, input: *const c_char, quoteset: *const c_char, putquotes: bool) -> bool {
    let q = putquotes as usize;
    if outlen <= 2 * q {
        if outlen > 0 {
            *out = 0;
        }
        return false;
    }
    let set = bytes(quoteset);
    let which = Quoted { quote: set.contains(&b'"'), backslash: set.contains(&b'\\'), dollar: set.contains(&b'$') };
    let mut to = Out::new(out, outlen);
    if putquotes {
        to.push(b'"');
    }
    let whole = quote(bytes(input), which, outlen - 1 - 2 * q, |s| to.extend(s));
    if putquotes {
        to.push(b'"');
    }
    to.finish();
    whole
}

/// Cmd_GetDirectCvarValue: the value of a cvar, or of an alias parameter in an alias; null if there is none. Sets
/// `several` if it is the text of any number of parameters.
///
/// # Safety
/// `cmd` is an interpreter of the engine, `name` null or NUL-terminated. The result may point into `number`.
unsafe fn direct_value(cmd: &CmdState, name: *const c_char, in_alias: bool, several: &mut bool, number: &mut [u8; 24]) -> *const c_char {
    if name.is_null() || *name == 0 {
        return null();
    }
    // Every parameter starts with one of these or with the sign or the white space strtol skips.
    let c = *name as u8;
    if in_alias && !c.is_ascii_alphabetic() && c != b'_' {
        let text = bytes(name);
        if text == b"*" {
            *several = true;
            return cmd.args;
        }
        if text == b"#" {
            let mut buf = [0; 20];
            // (never negative)
            let d = digits(cmd.argc as u64, &mut buf);
            number[..d.len()].copy_from_slice(d);
            number[d.len()] = 0;
            return number.as_ptr() as *const c_char;
        }
        let mut end = null_mut();
        let mut n = strtol(name, &mut end, 10);
        let end = end as usize - name as usize;
        if text[text.len() - 1] == b'-' {
            // a number and the -, or only that
            if end == text.len() - 1 {
                let mut p = cmd.args;
                while n > 1 && xrs_com_parsetoken_console(&mut p, addr_of_mut!(com_token) as *mut c_char, addr_of_mut!(com_token_len)) {
                    n -= 1;
                }
                if !p.is_null() {
                    *several = true;
                    while matches!(*p as u8, b' ' | b'\t' | b'\r' | b'\n') {
                        p = p.add(1);
                    }
                    return p;
                }
            }
        } else if end == text.len() && n >= 0 && n < cmd.argc as _ {
            return cmd.argv(n as usize);
        }
    }
    let var = lookup::find(cmd.cvars, name, cmd.cvars_flagsmask);
    if var.is_null() || (*var).flags & CF_PRIVATE != 0 {
        return null();
    }
    (*var).string
}

/// what to do with a value
enum Mode {
    Quote,
    AsIs,
}

/// Cmd_GetCvarValue: adds the value of `var` (what follows the $, without braces) to `out`. False if the command must
/// not run.
///
/// # Safety
/// `cmd` is an interpreter of the engine, `alias` null or the alias being expanded.
unsafe fn expand(cmd: &CmdState, var: &[u8], alias: *const Alias, out: &mut Out) -> bool {
    /// under the command lock, as in the C
    static mut NAME: [u8; MAX_INPUTLINE] = [0; MAX_INPUTLINE];
    let in_alias = !alias.is_null();
    let alias_name = if in_alias { addr_of!((*alias).name) as *const c_char } else { null() };

    let var = &var[..var.len().min(MAX_INPUTLINE - 1)];
    let name = addr_of_mut!(NAME) as *mut u8;
    core::ptr::copy_nonoverlapping(var.as_ptr(), name, var.len());
    *name.add(var.len()) = 0;

    // behind the name: a function, ? and ! in any order, and spaces anywhere
    let (mut required, mut optional) = (false, false);
    let mut function = null();
    if let Some(space) = var.iter().position(|c| *c == b' ') {
        *name.add(space) = 0;
        let start = name.add(space + 1);
        let mut n = 0;
        for c in &var[space + 1..] {
            match c {
                b'?' => optional = true,
                b'!' => required = true,
                b' ' => {}
                _ => {
                    *start.add(n) = *c;
                    n += 1;
                }
            }
        }
        *start.add(n) = 0;
        if n > 0 {
            function = start as *const c_char;
        }
    }

    let name = name as *const c_char;
    let mut several = false;
    let (mut number, mut number2) = ([0; 24], [0; 24]);
    let value = if *name == b'$' as c_char {
        // the cvar that is named by another
        let inner = direct_value(cmd, name.add(1), in_alias, &mut false, &mut number);
        direct_value(cmd, inner, in_alias, &mut false, &mut number2)
    } else {
        direct_value(cmd, name, in_alias, &mut several, &mut number)
    };

    if value.is_null() {
        if required {
            if in_alias {
                Con_Printf(c"^1Error: Could not expand $%s in alias %s\n".as_ptr(), name, alias_name);
            } else {
                Con_Printf(c"^1Error: Could not expand $%s\n".as_ptr(), name);
            }
            return false;
        }
        if !optional {
            if in_alias {
                Con_Printf(warn_text!("Warning: Could not expand $%s in alias %s\n"), name, alias_name);
            } else {
                Con_Printf(warn_text!("Warning: Could not expand $%s\n"), name);
            }
            let mut text = bytes(name);
            if text.len() + 1 >= MAX_INPUTLINE {
                // the C formatted it into a buffer that is one too small for this, which is reported
                let mut buf = [0 as c_char; MAX_INPUTLINE];
                dpsnprintf(buf.as_mut_ptr(), buf.len(), c"$%s".as_ptr(), name);
                text = &text[..MAX_INPUTLINE - 2];
            }
            out.push(b'$');
            out.extend(text);
        }
        return true;
    }

    // all parameters at once are meant to be used outside of quotes
    let mode = if function.is_null() {
        if several { Mode::AsIs } else { Mode::Quote }
    } else {
        match bytes(function) {
            b"q" => Mode::Quote,
            b"asis" => Mode::AsIs,
            _ => {
                Con_Printf(c"Unknown variable function %s\n".as_ptr(), function);
                Mode::AsIs
            }
        }
    };
    match mode {
        // cut to the buffer the C quoted it in
        Mode::Quote => _ = quote(bytes(value), Quoted::VALUE, MAX_INPUTLINE - 1, |s| out.extend(s)),
        Mode::AsIs => out.extend(bytes(value)),
    }
    true
}

/// may follow a $ without braces
static NAME_CHAR: [bool; 256] = {
    let mut t = [false; 256];
    let mut c = 0;
    while c < 256 {
        t[c] = matches!(c as u8, b'#' | b'*' | b'_' | b'-' | b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z');
        c += 1;
    }
    t
};

/// Cmd_PreprocessString: `text` with everything expanded, cut to `size`. Returns its length, 0 if the command must not
/// run.
///
/// # Safety
/// `cmd` is an interpreter of the engine, `text` NUL-terminated, `out` has room for `size` bytes and doesn't overlap
/// `text` or any cvar or argument, `alias` is null or the alias being expanded.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_preprocess(cmd: *const CmdState, text: *const c_char, out: *mut c_char, size: u32, alias: *const Alias) -> usize {
    if size == 0 {
        return 0;
    }
    let cmd = &*cmd;
    let mut out = Out::new(out, size as usize);
    let mut rest = bytes(text);
    loop {
        let run = find_either(rest, b'$', b'$').unwrap_or(rest.len());
        out.extend(&rest[..run]);
        if run == rest.len() || out.full() {
            break;
        }
        rest = &rest[run + 1..];
        match rest.first() {
            Some(b'$') => {
                out.push(b'$');
                rest = &rest[1..];
            }
            Some(b'{') => match rest.iter().position(|c| *c == b'}') {
                Some(end) => {
                    if !expand(cmd, &rest[1..end], alias, &mut out) {
                        return 0;
                    }
                    rest = &rest[end + 1..];
                }
                None => {
                    out.push(b'$');
                    out.extend(rest);
                    break;
                }
            },
            Some(_) => {
                let end = rest.iter().position(|c| !NAME_CHAR[*c as usize]).unwrap_or(rest.len());
                if !expand(cmd, &rest[..end], alias, &mut out) {
                    return 0;
                }
                rest = &rest[end..];
            }
            None => {
                if alias.is_null() {
                    Con_Printf(warn_text!("Warning: Could not expand $\n"));
                } else {
                    Con_Printf(warn_text!("Warning: Could not expand $ in alias %s\n"), addr_of!((*alias).name) as *const c_char);
                }
                out.push(b'$');
                break;
            }
        }
    }
    out.finish()
}

/// Cmd_ExecuteAlias: puts the commands of an alias in front of the command buffer
///
/// # Safety
/// `cmd` is an interpreter of the engine that holds the parameters, `alias` one of its aliases.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_execute_alias(cmd: *mut CmdState, alias: *const Alias) {
    /// under the command lock, as in the C
    static mut BUFFERS: [[c_char; MAX_INPUTLINE]; 2] = [[0; MAX_INPUTLINE]; 2];
    let expanded = addr_of_mut!(BUFFERS[0]) as *mut c_char;
    let n = xrs_cmd_preprocess(cmd, (*alias).value, expanded, MAX_INPUTLINE as u32 - 2, alias);
    if n == 0 {
        return;
    }
    // The text is expanded again when it runs. Parameters with a $ in them must survive that.
    let text = core::slice::from_raw_parts(expanded as *const u8, n);
    if find_either(text, b'$', b'$').is_none() {
        xrs_cbuf_insert_text(cmd, expanded);
        return;
    }
    let quoted = addr_of_mut!(BUFFERS[1]) as *mut c_char;
    let mut out = Out::new(quoted, MAX_INPUTLINE);
    quote(text, Quoted::DOLLAR, MAX_INPUTLINE - 1, |s| out.extend(s));
    out.finish();
    xrs_cbuf_insert_text(cmd, quoted);
}
