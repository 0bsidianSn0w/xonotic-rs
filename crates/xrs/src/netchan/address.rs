// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/lhnet.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Network addresses, to and from text (LHNETADDRESS_*). A name that is no numeric IPv4 address is looked up by the
//! system's resolver, which lhnet.c asks (also for numeric IPv6). The answers are remembered.
//!
//! The engine keeps a sockaddr in `storage`. Its family field differs between systems (BSDs have a length byte
//! first), the port and address offsets don't: lhnet.c asserts them.

use super::engine::xrs_lhnet_resolve;
use super::text::{atoi, cstr, decimal, is_space, until_nul, Print};
use core::ffi::{c_char, c_int};

/// lhnetaddress_t
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Address {
    pub kind: c_int,
    pub port: c_int,
    /// sockaddr_in or sockaddr_in6, zero for a loopback address
    pub storage: [u8; 256],
}

/// lhnetaddresstype_t
pub const NONE: c_int = 0;
pub const LOOP: c_int = 1;
pub const INET4: c_int = 2;
pub const INET6: c_int = 3;

/// sizeof(lhnetaddressnative_t) minus the two integers: what the C clears of `storage`
const NATIVE: usize = 28;

/// where the family is in a sockaddr: 16 bits, or a byte behind a length byte
#[cfg(not(any(target_vendor = "apple", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly")))]
const FAMILY: core::ops::Range<usize> = 0..2;
#[cfg(any(target_vendor = "apple", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
const FAMILY: core::ops::Range<usize> = 1..2;
const PORT: core::ops::Range<usize> = 2..4;
const IP4: core::ops::Range<usize> = 4..8;
const IP6: core::ops::Range<usize> = 8..24;

impl Address {
    pub(super) fn clear(&mut self, kind: c_int, port: c_int) {
        self.kind = kind;
        self.port = port;
        self.storage[..NATIVE].fill(0);
    }

    /// an address of the internet kinds: family and port in the sockaddr too
    fn internet(&mut self, kind: c_int, port: c_int, family: c_int) {
        self.clear(kind, port);
        if FAMILY.len() == 1 {
            self.storage[FAMILY.start] = family as u8;
        } else {
            self.storage[..2].copy_from_slice(&(family as u16).to_ne_bytes());
        }
        self.storage[PORT].copy_from_slice(&(port as u16).to_be_bytes());
    }

    /// LHNETADDRESS_GetPort
    pub fn port(&self) -> c_int {
        self.port
    }

    /// LHNETADDRESS_SetPort
    pub fn set_port(&mut self, port: c_int) {
        self.port = port;
        if matches!(self.kind, INET4 | INET6) {
            self.storage[PORT].copy_from_slice(&(port as u16).to_be_bytes());
        }
    }

    /// LHNETADDRESS_Compare(a, b) == 0. An address without a kind equals nothing, itself included.
    #[inline]
    pub fn same(&self, other: &Address) -> bool {
        let ip = match self.kind {
            LOOP => 0..0,
            INET4 => IP4,
            INET6 => IP6,
            _ => return false,
        };
        self.port == other.port
            && self.kind == other.kind
            && (self.kind == LOOP || self.storage[FAMILY] == other.storage[FAMILY])
            && self.storage[ip.clone()] == other.storage[ip]
    }

    /// LHNETADDRESS_ToString; the C's minimum buffer sizes decide whether there is any text
    pub fn print(&self, out: &mut [u8], port: bool) -> c_int {
        if out.is_empty() {
            return 0;
        }
        out[0] = 0;
        let size = out.len();
        let mut p = Print::new(out);
        match self.kind {
            LOOP if size >= if port { 12 } else { 6 } => {
                p.put(b"local");
            }
            INET4 if size >= if port { 22 } else { 16 } => {
                for (i, &b) in self.storage[IP4].iter().enumerate() {
                    if i != 0 {
                        p.put(b".");
                    }
                    p.int(b as i64, 0);
                }
            }
            INET6 if size >= if port { 88 } else { 80 } => {
                if port {
                    p.put(b"[");
                }
                for (i, b) in self.storage[IP6].chunks_exact(2).enumerate() {
                    if i != 0 {
                        p.put(b":");
                    }
                    p.hex(b[0] as u64 * 256 + b[1] as u64);
                }
                if port {
                    p.put(b"]");
                }
            }
            _ => return 0,
        }
        if port {
            p.put(b":").int(self.port as i64, 0);
        }
        p.finish()
    }
}

/// what `parse` made of the text
pub enum Parsed<'a> {
    /// no address
    Bad,
    Loop(c_int),
    Ip4([u8; 4], c_int),
    /// a name or IPv6 address, and the port
    Name(&'a [u8], c_int),
}

/// sscanf(name, "%d.%d.%d.%d"): missing numbers are 0; None if the first is missing, or one is no byte
fn dotted(name: &[u8]) -> Option<[u8; 4]> {
    let mut ip = [0u8; 4];
    let mut s = name;
    for (i, out) in ip.iter_mut().enumerate() {
        if i != 0 {
            match s.split_first() {
                Some((b'.', rest)) => s = rest,
                _ => break,
            }
        }
        s = &s[s.iter().take_while(|&&c| is_space(c)).count()..];
        let Some((n, len)) = decimal(s) else {
            if i == 0 {
                return None;
            }
            break;
        };
        *out = u8::try_from(n as c_int).ok()?;
        s = &s[len..];
    }
    Some(ip)
}

/// The text part of LHNETADDRESS_FromString: "local", "1.2.3.4", a name, each with ":port" or not, "[v6]:port", or a
/// bare IPv6 address (more than one colon, no port). Port 0 or none means `defaultport`.
pub fn parse(s: &[u8], defaultport: c_int) -> Parsed<'_> {
    let mut name = s;
    let mut port = 0;
    let mut v6 = false;
    if s.first() == Some(&b'[') {
        let Some(end) = s.iter().position(|&c| c == b']') else { return Parsed::Bad };
        match s.get(end + 1) {
            Some(b':') => port = atoi(&s[end + 2..]),
            Some(_) => return Parsed::Bad,
            None => {}
        }
        v6 = true;
        name = &s[1..end];
    } else if let Some(colon) = s.iter().position(|&c| c == b':') {
        if s[colon + 1..].contains(&b':') {
            v6 = true;
        } else {
            name = &s[..colon];
            port = atoi(&s[colon + 1..]);
        }
    }
    name = &name[..name.len().min(127)];
    if port == 0 {
        port = defaultport;
    }
    if name == b"local" {
        return Parsed::Loop(port);
    }
    if !v6 {
        if let Some(ip) = dotted(name) {
            return Parsed::Ip4(ip, port);
        }
    }
    Parsed::Name(name, port)
}

/// LHNETADDRESS_FromPort for the three kinds
///
/// # Safety
/// `address` is valid; `family4` and `family6` are AF_INET and AF_INET6.
#[no_mangle]
pub unsafe extern "C" fn xrs_lhnet_from_port(address: &mut Address, kind: c_int, port: c_int, family4: c_int, family6: c_int) -> c_int {
    match kind {
        LOOP => address.clear(LOOP, port),
        INET4 => address.internet(INET4, port, family4),
        INET6 => address.internet(INET6, port, family6),
        _ => return 0,
    }
    1
}

/// struct namecache_s of lhnet.c: a name that was looked up
#[repr(C)]
pub struct Name {
    /// the start of an Address; of kind NONE if there is no such name
    address: [u8; 8 + NATIVE],
    expires: f64,
    /// (a longer name is stored cut, and so never found)
    name: [u8; 64],
}

/// answers of the resolver are used for 12 hours, also that there is none
const EXPIRES: f64 = 12.0 * 3600.0;

/// LHNETADDRESS_FromString: 1, or 0 if it is no address, which is then of kind NONE
///
/// # Safety
/// `string` is NUL-terminated and not empty, `family4` is AF_INET, `names` and `position` are lhnet.c's.
#[no_mangle]
pub unsafe extern "C" fn xrs_lhnet_from_string(address: &mut Address, string: *const c_char, defaultport: c_int, family4: c_int, names: &mut [Name; 64], position: &mut c_int, realtime: f64) -> c_int {
    address.clear(NONE, 0);
    let (name, port) = match parse(cstr(string), defaultport) {
        Parsed::Bad => return 0,
        Parsed::Loop(port) => {
            address.kind = LOOP;
            address.port = port;
            return 1;
        }
        Parsed::Ip4(ip, port) => {
            address.internet(INET4, port, family4);
            address.storage[IP4].copy_from_slice(&ip);
            return 1;
        }
        Parsed::Name(name, port) => (name, port),
    };

    if let Some(known) = names.iter().find(|n| until_nul(&n.name) == name).filter(|n| realtime < n.expires) {
        core::ptr::copy_nonoverlapping(known.address.as_ptr(), address as *mut Address as *mut u8, known.address.len());
        address.set_port(port);
        return matches!(address.kind, INET4 | INET6) as c_int;
    }

    let mut terminated = [0u8; 128];
    terminated[..name.len()].copy_from_slice(name);
    let entry = &mut names[*position as usize];
    let n = name.len().min(63);
    entry.name[..n].copy_from_slice(&name[..n]);
    entry.name[n] = 0;
    entry.expires = realtime + EXPIRES;
    // this can take seconds
    let found = xrs_lhnet_resolve(address, terminated.as_ptr() as *const c_char, port);
    if found {
        core::ptr::copy_nonoverlapping(address as *const Address as *const u8, entry.address.as_mut_ptr(), entry.address.len());
    } else {
        entry.address[..4].copy_from_slice(&NONE.to_ne_bytes());
    }
    *position = (*position + 1) % names.len() as c_int;
    found as c_int
}

/// LHNETADDRESS_SetPort: whether it is of a kind with a port
#[no_mangle]
pub extern "C" fn xrs_lhnet_set_port(address: &mut Address, port: c_int) -> c_int {
    address.set_port(port);
    matches!(address.kind, LOOP | INET4 | INET6) as c_int
}

/// LHNETADDRESS_Compare: 0 the same, -1 only the port differs, otherwise 1
#[no_mangle]
pub extern "C" fn xrs_lhnet_compare(a: &Address, b: &Address) -> c_int {
    if a.same(b) {
        return 0;
    }
    if a.port != b.port && (Address { port: b.port, ..*a }).same(b) { -1 } else { 1 }
}

/// LHNETADDRESS_ToString
///
/// # Safety
/// `string` has `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_lhnet_to_string(address: &Address, string: *mut u8, size: c_int, includeport: c_int) -> c_int {
    address.print(core::slice::from_raw_parts_mut(string, size.max(0) as usize), includeport != 0)
}
