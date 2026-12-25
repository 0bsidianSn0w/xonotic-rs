// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/netconn.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Our sockets: opening and choosing them, and every packet in or out (NetConn_Read, NetConn_Write), with the fake
//! packet loss and the log of developer_networking.

use super::address::{Address, INET4, INET6, LOOP};
use super::engine::*;
use super::slist::chars;
use super::state::{address_text, net, resolve, Net, Socket, Sockets};
use core::ffi::{c_char, c_int, c_void};

/// Whether net_fakeloss_* drops a packet of this socket. Only the client's sockets lose any.
#[cold]
unsafe fn lost(net: &Net, socket: *mut Socket, percent: c_int) -> bool {
    net.cl_sockets.iter().any(|s| s == socket && rand() % 100 < percent)
}

/// NetConn_Read
///
/// # Safety
/// `socket` is open, `data` has `maxlength` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_read(socket: *mut Socket, data: *mut u8, maxlength: c_int, peer: *mut Address) -> c_int {
    let net = net();
    let length = xrs_net_lhnet_read(socket, data, maxlength, peer);
    if length == 0 {
        return 0;
    }
    if net.net_fakeloss_receive.integer() != 0 && lost(net, socket, net.net_fakeloss_receive.integer()) {
        return 0;
    }
    if net.developer_networking.integer() != 0 {
        let ours = address_text(&*socket);
        if length > 0 {
            let theirs = address_text(&*peer);
            Con_Printf(c"LHNET_Read(%p (%s), %p, %i, %p) = %i from %s:\n".as_ptr(), socket, chars(&ours), data, maxlength, peer, length, chars(&theirs));
            Com_HexDumpToConsole(data, length);
        } else {
            Con_Printf(c"LHNET_Read(%p (%s), %p, %i, %p) = %i\n".as_ptr(), socket, chars(&ours), data, maxlength, peer, length);
        }
    }
    length
}

/// NetConn_Write
///
/// # Safety
/// `socket` is open, `data` has `length` bytes.
#[inline]
pub unsafe fn write(socket: *mut c_void, data: *const u8, length: c_int, peer: *const Address) -> c_int {
    let net = net();
    let socket = socket as *mut Socket;
    if net.net_fakeloss_send.integer() != 0 && lost(net, socket, net.net_fakeloss_send.integer()) {
        return length;
    }
    let ret = xrs_net_lhnet_write(socket, data, length, peer);
    if net.developer_networking.integer() != 0 {
        log_write(socket, data, length, peer, ret);
    }
    ret
}

#[cold]
unsafe fn log_write(socket: *mut Socket, data: *const u8, length: c_int, peer: *const Address, ret: c_int) {
    let (ours, theirs) = (address_text(&*socket), address_text(&*peer));
    let error = if ret == length { c"" } else { c" (ERROR)" };
    Con_Printf(c"LHNET_Write(%p (%s), %p, %i, %p (%s)) = %i%s\n".as_ptr(), socket, chars(&ours), data, length, peer, chars(&theirs), length, error.as_ptr());
    Com_HexDumpToConsole(data, length);
}

/// a packet of these bytes
pub unsafe fn write_bytes(socket: *mut Socket, data: &[u8], peer: &Address) {
    write(socket as *mut c_void, data.as_ptr(), data.len() as c_int, peer);
}

/// # Safety
/// As `write`.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_write(socket: *mut c_void, data: *const u8, length: c_int, peer: *const Address) -> c_int {
    write(socket, data, length, peer)
}

/// The address to listen on: `name`, or any of this kind if it is empty. None if it can't be parsed.
unsafe fn local_address(name: *const c_char, kind: c_int, port: c_int) -> Option<Address> {
    if !name.is_null() && *name != 0 {
        return resolve(name, port);
    }
    let mut address = Address { kind: 0, port: 0, storage: [0; 256] };
    LHNETADDRESS_FromPort(&mut address, kind, port);
    Some(address)
}

/// NetConn_OpenClientPort
unsafe fn open_client_port(net: &Net, name: *const c_char, kind: c_int, port: c_int) {
    let Some(mut address) = local_address(name, kind, port) else {
        Con_Printf(c"^1Client unable to parse address %s\n".as_ptr(), name);
        return;
    };
    let socket = LHNET_OpenSocket_Connectionless(&mut address);
    if socket.is_null() {
        Con_Printf(c"^1Client failed to open a socket on address %s\n".as_ptr(), chars(&address_text(&address)));
        return;
    }
    net.cl_sockets.push(socket);
    if kind != LOOP {
        Con_Printf(c"Client opened a socket on address %s\n".as_ptr(), chars(&address_text(&*socket)));
    }
}

/// NetConn_OpenServerPort: tries the ports from `port` to `port + range`, whether one was free
unsafe fn open_server_port(net: &Net, name: *const c_char, kind: c_int, port: c_int, range: c_int) -> bool {
    for port in port..=port + range {
        let Some(mut address) = local_address(name, kind, port) else {
            // it won't be able to parse the next either
            Con_Printf(c"^1Server unable to parse address %s\n".as_ptr(), name);
            return false;
        };
        let socket = LHNET_OpenSocket_Connectionless(&mut address);
        if !socket.is_null() {
            net.sv_sockets.push(socket);
            if kind != LOOP {
                Con_Printf(c"Server listening on address %s\n".as_ptr(), chars(&address_text(&*socket)));
            }
            return true;
        }
        Con_Printf(c"^1Server failed to open socket on address %s\n".as_ptr(), chars(&address_text(&address)));
    }
    false
}

/// NetConn_OpenClientPorts
///
/// # Safety
/// Called by the engine's main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_open_client_ports() {
    let net = net();
    net.cl_sockets.close();
    xrs_net_load_keys();

    let port = net.cl_netport.integer().clamp(0, 65535);
    if net.cl_netport.integer() != port {
        net.cl_netport.set(port as f32);
    }
    if port == 0 {
        Con_Printf(c"Client using an automatically assigned port\n".as_ptr());
    } else {
        Con_Printf(c"Client using port %i\n".as_ptr(), port);
    }
    open_client_port(net, core::ptr::null(), LOOP, 2);
    open_client_port(net, net.net_address.string(), INET4, port);
    if net.ipv6 {
        open_client_port(net, net.net_address_ipv6.string(), INET6, port);
    }
}

/// NetConn_OpenServerPorts
///
/// # Safety
/// As `xrs_net_open_client_ports`. Leaves by longjmp (Host_Error) if no port can be opened.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_open_server_ports(opennetports: c_int) {
    let net = net();
    net.sv_sockets.close();
    xrs_net_load_keys();
    NetConn_UpdateSockets();

    let mut port = net.sv_netport.integer().clamp(0, 65535);
    if port == 0 {
        port = 26000;
    }
    if net.sv_netport.integer() != port {
        net.sv_netport.set(port as f32);
    }
    if !(net.dedicated)() {
        open_server_port(net, core::ptr::null(), LOOP, 1, 1);
    }
    if opennetports != 0 {
        let ip4 = open_server_port(net, net.net_address.string(), INET4, port, 100);
        if net.ipv6 {
            open_server_port(net, net.net_address_ipv6.string(), INET6, port, if ip4 { 1 } else { 100 });
        }
    }
    if net.sv_sockets.get(0).is_none() {
        Host_Error(c"NetConn_OpenServerPorts: unable to open any ports!".as_ptr());
    }
}

unsafe fn side(server: bool) -> &'static Sockets {
    if server { &net().sv_sockets } else { &net().cl_sockets }
}

/// NetConn_CloseClientPorts, NetConn_CloseServerPorts
///
/// # Safety
/// The sockets are not used by another thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_close_ports(server: bool) {
    side(server).close();
}

/// NetConn_ChooseClientSocketForAddress, NetConn_ChooseServerSocketForAddress
///
/// # Safety
/// `address` is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_choose_socket(server: bool, address: &Address) -> *mut Socket {
    side(server).choose(address.kind)
}

/// NetConn_UpdateSockets behind the DSCP: gives up on remote console commands whose challenge didn't come, one per call
///
/// # Safety
/// Called by the engine's main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_rcon_timeouts() {
    let net = net();
    let commands = &mut *net.rcon_commands;
    for j in 1..=commands.len() {
        let i = (*net.rcon_ringpos as usize).wrapping_add(j) % commands.len();
        if commands[i][0] != 0 && net.realtime() > (*net.rcon_timeouts)[i] {
            let peer = address_text(&(&*net.rcon_addresses)[i]);
            Con_Printf(c"rcon to %s (for command %s) failed: challenge request timed out\n".as_ptr(), chars(&peer), chars(&commands[i]));
            commands[i][0] = 0;
            *net.rcon_trying -= 1;
            break;
        }
    }
}
