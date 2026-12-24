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

//! What the connectionless packets need of the engine: xrs_net_t of netconn.c, one table with the addresses of its
//! globals and cvars. The addresses are fixed, the values change (also while a function of the engine runs), so they
//! are read when they are needed.

use super::address::Address;
use super::channel::{Env, NetConn};
use super::flood::Flood;
use super::rcon::Challenge;
use super::slist::List;
use crate::sys::{cvar_s, sizebuf_t};
use core::ffi::{c_char, c_int, c_uint, c_void, CStr};

/// MAX_RCONS
pub const RCONS: usize = 16;
/// MAX_INPUTLINE
pub const LINE: usize = 16384;
/// MAX_CHALLENGES
pub const CHALLENGES: usize = 128;
/// NET_EXTRESPONSE_MAX
const EXTRESPONSES: usize = 16;

/// lhnetsocket_t as far as it is needed here
pub type Socket = Address;

/// cl_sockets or sv_sockets, and how many there are
#[repr(C)]
pub struct Sockets {
    list: *mut [*mut Socket; 16],
    count: *mut c_uint,
}

impl Sockets {
    /// Socket `i`. A null one is skipped by all who ask.
    pub unsafe fn get(&self, i: usize) -> Option<*mut Socket> {
        (i < *self.count as usize).then(|| (*self.list)[i])
    }

    /// all there are, asking for the count before each
    pub unsafe fn iter(&self) -> impl Iterator<Item = *mut Socket> + '_ {
        (0..).map_while(|i| self.get(i)).filter(|s| !s.is_null())
    }

    pub unsafe fn push(&self, socket: *mut Socket) {
        (*self.list)[*self.count as usize] = socket;
        *self.count += 1;
    }

    /// NetConn_CloseClientPorts, NetConn_CloseServerPorts: the last one first
    pub unsafe fn close(&self) {
        while *self.count > 0 {
            let socket = (*self.list)[*self.count as usize - 1];
            if !socket.is_null() {
                super::engine::LHNET_CloseSocket(socket);
            }
            *self.count -= 1;
        }
    }

    /// NetConn_ChooseClientSocketForAddress, NetConn_ChooseServerSocketForAddress: the first of this kind, or null
    pub unsafe fn choose(&self, kind: c_int) -> *mut Socket {
        self.iter().find(|&s| (*s).kind == kind).unwrap_or(core::ptr::null_mut())
    }
}

/// cl_net_extresponse or sv_net_extresponse: the last answers to QuakeC's own packets
#[repr(C)]
pub struct Extresponses {
    text: *mut [[u8; 1400]; EXTRESPONSES],
    count: *mut c_uint,
    last: *mut c_uint,
}

impl Extresponses {
    pub unsafe fn add(&self, quote: &[u8], from: &[u8], text: &[u8]) {
        *self.count = (*self.count).wrapping_add(1).min(EXTRESPONSES as c_uint);
        *self.last = (*self.last + 1) % EXTRESPONSES as c_uint;
        let mut p = super::text::Print::new(&mut (*self.text)[*self.last as usize]);
        p.put(quote).put(from).put(quote).put(b" ").put(text).finish();
    }
}

/// Where the fields of a client_t are, which has many more.
#[repr(C)]
pub struct ClientLayout {
    size: usize,
    active: usize,
    begun: usize,
    netconnection: usize,
    name: usize,
    colors: usize,
    frags: usize,
    connecttime: usize,
}

/// a client_t of svs.clients
#[derive(Clone, Copy)]
pub struct Client(pub *mut u8);

impl Client {
    unsafe fn field<T: Copy>(self, offset: usize) -> T {
        *(self.0.add(offset) as *const T)
    }
    pub unsafe fn active(self) -> bool {
        self.field(net().layout.active)
    }
    pub unsafe fn begun(self) -> bool {
        self.field(net().layout.begun)
    }
    pub unsafe fn connection(self) -> *mut NetConn {
        self.field(net().layout.netconnection)
    }
    pub unsafe fn set_connection(self, conn: *mut NetConn) {
        *(self.0.add(net().layout.netconnection) as *mut *mut NetConn) = conn;
    }
    pub unsafe fn name(self) -> *const c_char {
        self.0.add(net().layout.name) as *const c_char
    }
    pub unsafe fn colors(self) -> c_int {
        self.field(net().layout.colors)
    }
    pub unsafe fn frags(self) -> c_int {
        self.field(net().layout.frags)
    }
    pub unsafe fn connecttime(self) -> f64 {
        self.field(net().layout.connecttime)
    }
}

/// a cvar_t of the engine; read when needed, as every command can change it
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Cvar(*const cvar_s);

impl Cvar {
    #[inline(always)]
    pub unsafe fn integer(self) -> c_int {
        (*self.0).integer
    }
    #[inline(always)]
    pub unsafe fn value(self) -> f32 {
        (*self.0).value
    }
    #[inline(always)]
    pub unsafe fn string(self) -> *const c_char {
        (*self.0).string
    }
    pub unsafe fn is_empty(self) -> bool {
        *self.string() == 0
    }
    /// Cvar_SetValueQuick
    pub unsafe fn set(self, value: f32) {
        super::engine::Cvar_SetValueQuick(self.0 as *mut cvar_s, value)
    }
}

/// xrs_net_t
#[repr(C)]
pub struct Net {
    pub env: &'static Env,
    /// host.realtime, host.dirtytime
    pub realtime: *const f64,
    dirtytime: *const f64,
    pub cl_sockets: Sockets,
    pub sv_sockets: Sockets,
    /// built without NOSUPPORTIPV6
    pub ipv6: bool,
    pub cl_connect_status: *mut [u8; 128],
    pub cl_readstring: *mut [u8; LINE],
    pub sv_readstring: *mut [u8; LINE],
    pub cl_extresponses: Extresponses,
    pub sv_extresponses: Extresponses,

    // cls
    /// cls.state == ca_dedicated
    pub dedicated: unsafe extern "C" fn() -> bool,
    pub cls_protocol: *const c_uint,
    pub qw_qport: *mut c_int,
    pub connect_trying: *mut bool,
    pub connect_remainingtries: *mut c_int,
    pub connect_nextsendtime: *mut f64,
    pub connect_socket: *const *mut Socket,
    pub connect_address: *const Address,
    pub userinfo: *mut [u8; 1280],
    pub connect_userinfo: *const [u8; 1280],
    pub proquake_servermod: *mut c_int,
    pub proquake_serverversion: *mut c_int,
    pub proquake_serverflags: *mut c_int,
    pub rcon_address: *const Address,
    pub rcon_trying: *mut c_int,
    pub rcon_ringpos: *const c_int,
    pub rcon_addresses: *const [Address; RCONS],
    pub rcon_commands: *mut [[u8; LINE]; RCONS],
    pub rcon_timeouts: *mut [f64; RCONS],

    // sv and svs
    pub sv_active: *const bool,
    pub sv_protocol: *const c_uint,
    pub sv_worldbasename: *const c_char,
    pub connectfloods: *mut Flood,
    pub connectflood_count: usize,
    pub getstatusfloods: *mut Flood,
    pub getstatusflood_count: usize,
    pub clients: *const *mut u8,
    pub maxclients: *const c_int,
    pub layout: ClientLayout,
    pub host_client: *mut *mut u8,
    pub challenges: *mut [Challenge; CHALLENGES],
    pub nextheartbeattime: *mut f64,
    /// com_token, com_token_len
    pub token: *mut c_char,
    pub token_len: *mut c_uint,

    // cvars
    pub crypto_aeslevel: Cvar,
    pub crypto_developer: Cvar,
    pub crypto_keyfp_recommended_length: *const c_int,
    pub developer_extra: Cvar,
    pub developer_networking: Cvar,
    pub net_sourceaddresscheck: Cvar,
    pub net_messagetimeout: Cvar,
    pub net_connecttimeout: Cvar,
    pub net_connect_entnum_ofs: Cvar,
    pub net_connectfloodblockingtimeout: Cvar,
    pub net_challengefloodblockingtimeout: Cvar,
    pub net_getstatusfloodblockingtimeout: Cvar,
    pub net_fakeloss_send: Cvar,
    pub net_fakeloss_receive: Cvar,
    pub net_address: Cvar,
    pub net_address_ipv6: Cvar,
    pub cl_netport: Cvar,
    pub sv_netport: Cvar,
    pub qport: Cvar,
    pub hostname: Cvar,
    pub sv_public: Cvar,
    pub sv_public_rejectreason: Cvar,
    pub sv_heartbeatperiod: Cvar,
    pub sv_status_privacy: Cvar,
    pub rcon_password: Cvar,
    pub rcon_restricted_password: Cvar,
    pub rcon_restricted_commands: Cvar,
    pub rcon_secure: Cvar,
    pub rcon_secure_challengetimeout: Cvar,
    dpmasters: *const cvar_s,
    dpmaster_count: usize,

    /// null without CONFIG_MENU, as the program then has no server list
    menu: *const Menu,
}

/// xrs_netmenu_t: what the queries for the server list need besides `List`
#[repr(C)]
pub struct Menu {
    pub list: &'static List,
    qwmasters: *const cvar_s,
    qwmaster_count: usize,
    dpmasterstatus: *mut u8,
    qwmasterstatus: *mut u8,
    pub masterquerytime: *mut f64,
    pub masterquerycount: *mut c_uint,
    pub querykey: *mut [u8; 12],
    pub gamename: *const *const c_char,
    pub realframetime: *const f64,
    /// how far NetConn_QueryQueueFrame got
    pub querycounter: *mut f64,
    pub pass: *mut c_uint,
    pub server: *mut c_uint,
    pub interval: Cvar,
    pub maxping: Cvar,
    pub maxtries: Cvar,
    pub queriespersecond: Cvar,
    pub queriesperframe: Cvar,
    pub timeout: Cvar,
    /// key_dest == key_game
    pub ingame: unsafe extern "C" fn() -> bool,
}

// SAFETY: a table of addresses. The engine guards what they point to as it did for the C.
unsafe impl Sync for Net {}
unsafe impl Sync for Menu {}

unsafe extern "C" {
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net")]
    static xrs_net: Net;
}

#[inline(always)]
pub fn net() -> &'static Net {
    // SAFETY: a constant of netconn.c
    unsafe { &xrs_net }
}

impl Net {
    pub unsafe fn menu(&self) -> Option<&'static Menu> {
        self.menu.as_ref()
    }

    pub unsafe fn realtime(&self) -> f64 {
        *self.realtime
    }

    /// host.realtime as it would be if it was updated now
    pub unsafe fn realtime_now(&self) -> f64 {
        *self.realtime + (super::engine::Sys_DirtyTime() - *self.dirtytime)
    }

    /// sv_master1 to sv_masterextra3
    pub fn dpmasters(&self) -> impl Iterator<Item = Cvar> {
        let first = self.dpmasters;
        // SAFETY: an array of so many
        (0..self.dpmaster_count).map(move |i| Cvar(unsafe { first.add(i) }))
    }

    pub unsafe fn encryption_required(&self) -> bool {
        self.crypto_aeslevel.integer() >= 3
    }

    pub unsafe fn client_count(&self) -> c_int {
        *self.maxclients
    }

    pub unsafe fn client(&self, i: c_int) -> Client {
        Client((*self.clients).add(i as usize * self.layout.size))
    }

    /// svs.clients with their numbers
    pub unsafe fn clients(&self) -> impl Iterator<Item = (c_int, Client)> + '_ {
        (0..self.client_count()).map(|i| (i, self.client(i)))
    }

    /// Whether a reply for the connection being made comes from somebody else. Prints a warning then.
    pub unsafe fn wrong_server(&self, peer: &Address, message: &CStr, from: *const c_char) -> bool {
        let wrong = self.net_sourceaddresscheck.integer() != 0 && !peer.same(&*self.connect_address);
        if wrong {
            super::engine::Con_Printf(c"^3ignoring %s message from wrong server %s\n".as_ptr(), message.as_ptr(), from);
        }
        wrong
    }

    pub unsafe fn connect_status(&self, text: &CStr) {
        let status = &mut *self.cl_connect_status;
        status[..text.count_bytes() + 1].copy_from_slice(text.to_bytes_with_nul());
    }
}

impl Menu {
    /// sv_qwmaster1 to sv_qwmasterextra3
    pub fn qwmasters(&self) -> impl Iterator<Item = Cvar> {
        let first = self.qwmasters;
        // SAFETY: an array of so many
        (0..self.qwmaster_count).map(move |i| Cvar(unsafe { first.add(i) }))
    }

    pub unsafe fn dpmasterstatus(&self) -> &mut [u8] {
        core::slice::from_raw_parts_mut(self.dpmasterstatus, net().dpmaster_count)
    }

    pub unsafe fn qwmasterstatus(&self) -> &mut [u8] {
        core::slice::from_raw_parts_mut(self.qwmasterstatus, self.qwmaster_count)
    }
}

/// `LHNETADDRESS_ToString` into a buffer of its own, with the port
pub fn address_text(address: &Address) -> [u8; 128] {
    let mut text = [0u8; 128];
    address.print(&mut text, true);
    text
}

/// LHNETADDRESS_FromString
pub unsafe fn resolve(name: *const c_char, defaultport: c_int) -> Option<Address> {
    let mut address = Address { kind: super::address::NONE, port: 0, storage: [0; 256] };
    (super::engine::LHNETADDRESS_FromString(&mut address, name, defaultport) != 0).then_some(address)
}

/// a control message under construction: cl_message or sv_message
pub struct Control(*mut sizebuf_t);

impl Control {
    /// Clears the message and leaves room for the header.
    pub unsafe fn new(message: *mut sizebuf_t, command: u8) -> Self {
        (*message).cursize = 0;
        let mut c = Control(message);
        c.bytes([0; 4]).bytes([command]);
        c
    }

    pub unsafe fn bytes<const N: usize>(&mut self, bytes: [u8; N]) -> &mut Self {
        crate::msg::buffer::put(&mut *self.0, bytes);
        self
    }

    /// MSG_WriteLong
    pub unsafe fn long(&mut self, n: c_int) -> &mut Self {
        self.bytes(n.to_le_bytes())
    }

    /// MSG_WriteString
    pub unsafe fn string(&mut self, s: *const c_char) -> &mut Self {
        crate::msg::write::xrs_msg_write_string(self.0, s);
        self
    }

    /// MSG_WriteUnterminatedString
    pub unsafe fn text(&mut self, s: *const c_char) -> &mut Self {
        crate::msg::write::xrs_msg_write_unterminated_string(self.0, s);
        self
    }

    /// Fills in the header, sends the message and clears the buffer.
    pub unsafe fn send(&mut self, socket: *mut Socket, peer: &Address) {
        let m = &mut *self.0;
        let header = super::channel::FLAG_CTL | m.cursize as u32 & 0xffff;
        core::ptr::copy_nonoverlapping(header.to_be_bytes().as_ptr(), m.data, 4);
        super::sockets::write(socket as *mut c_void, m.data, m.cursize, peer);
        m.cursize = 0;
    }
}

/// a control message received: MSG_Read*, with -1 for what isn't there
pub struct Received(*mut sizebuf_t);

impl Received {
    /// Puts the message where the engine reads it.
    pub unsafe fn new(message: *mut sizebuf_t, data: &[u8]) -> Self {
        super::engine::SZ_Clear(message);
        super::engine::SZ_Write(message, data.as_ptr(), data.len() as c_int);
        super::engine::MSG_BeginReading(message);
        Received(message)
    }

    pub unsafe fn byte(&mut self) -> c_int {
        crate::msg::buffer::take::<1>(&mut *self.0).map_or(-1, |b| b[0] as c_int)
    }

    pub unsafe fn long(&mut self) -> c_int {
        crate::msg::buffer::take(&mut *self.0).map_or(-1, c_int::from_le_bytes)
    }

    /// MSG_ReadString into the engine's buffer for it
    pub unsafe fn string(&mut self, out: *mut [u8; LINE]) -> *const c_char {
        crate::msg::read::xrs_msg_read_string(self.0, out as *mut c_char, LINE);
        out as *const c_char
    }
}
