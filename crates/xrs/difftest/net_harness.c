
// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// The rest of difftest/netchan_harness.c (compiled as one file with it): drivers for tests/net_diff.rs, the packets
// outside of a connection. They go through the frame functions, so that what arrives, is answered and times out is run
// as the engine runs it.

// a packet for one of our sockets
static unsigned char *arrive(int socket, const char *from)
{
	if (numarriving == 8) abort();
	arriving[numarriving].socket = socket; addr(&arriving[numarriving].peer, from); arriving[numarriving].length = 0;
	return arriving[numarriving].data;
}
static void arrived(int n)
{
	if (R(20) == 0 && n > 5) n = 5 + R(n - 4);
	if (R(20) == 0 && n > 4) arriving[numarriving].data[4 + R(n - 4)] = R(2) ? "\0\n \\"[R(4)] : nexta();
	if (R(100) == 0) { while (n < 20000) arriving[numarriving].data[n++] = 'z'; }
	if (R(100) == 0) n = -1;
	arriving[numarriving].length = n;
	if (n > 0) logdata("arrives", arriving[numarriving].data, n);
	if (n) numarriving++;
}
static int command(unsigned char *p, const char *f, ...)
{
	va_list a; int n;
	memset(p, 255, 4);
	va_start(a, f); n = vsnprintf((char *)p + 4, 60000, f, a); va_end(a);
	return n + 4;
}
static int control(unsigned char *p, int n)
{
	StoreBigLong(p, NETFLAG_CTL | (R(30) ? n : n + 1));
	return n;
}
static void logstrings(void)
{
	L("status %s userinfo %s ext %u %u %016llx %016llx", cl_connect_status, cls.userinfo, cl_net_extresponse_last, cl_net_extresponse_count, hashof(cl_net_extresponse, sizeof(cl_net_extresponse)), hashof(sv_net_extresponse, sizeof(sv_net_extresponse)));
	L("messages %i %i %016llx %016llx %u %u", cl_message.cursize, sv_message.cursize, hashof(&cl_message.maxsize, 16), hashof(&sv_message.maxsize, 16), sv_net_extresponse_last, sv_net_extresponse_count);
}
static void logconnections(void)
{
	netconn_t *c;
	for (c = netconn_list; c; c = c->next)
		L(" to %s timeout %a socket %i crypto %016llx sequences %u %u", c->address, c->timeout, (int)(c->mysocket - sockets), hashof(&c->crypto, offsetof(crypto_t, data)), c->outgoing_unreliable_sequence, c->nq.sendSequence);
}
static const char *longword(void)
{
	static char t[20000]; int n = R(12) ? R(40) : R(4) ? R(3000) : R(19000), i;
	for (i = 0; i < n; i++) t[i] = R(10) ? 'a' + R(26) : "\" \\;\n^%"[R(7)];
	t[n] = 0;
	return R(2) ? t : word();
}

// ---- driver: a client that connects to servers, some of which are not the right one, and sends remote console commands

void net_fuzz_client(unsigned long long seed, int rounds)
{
	static const char *peers[] = {"9.0.0.1:26000", "9.0.0.1:26001", "9.0.0.2:26000", "[2001:db8::1]:26000"};
	static const char *passwords[] = {"", "secret", "one two", "user:pass user2:pass2", " x"};
	static char favorites[] = "";
	static cvar_t var; int i, k, n;
	reset(seed);
	live = 1; write_fail = R(3) == 0; key_dest = R(2) ? key_menu : key_game; rcon_password.string = passwords[R(5)];
	netconn_mempool = NULL; serverlist_cachecount = serverlist_viewcount = serverlist_querystage = 0; var.string = favorites; NetConn_UpdateFavorites_c(&var); ServerList_ResetMasks();
	memset(cl_net_extresponse, 0, sizeof(cl_net_extresponse)); cl_net_extresponse_last = cl_net_extresponse_count = 0; cl_connect_status[0] = 0;
	for (i = 0; i < DPMASTER_COUNT; i++) sv_masters[i].string = i ? "" : "9.0.0.2:26000";
	for (i = 0; i < QWMASTER_COUNT; i++) sv_qwmasters[i].string = i ? "" : "9.0.0.2:26000";
	setcvar(&net_slist_maxping, 1e9); setcvar(&net_slist_pause, 0); setcvar(&net_slist_debug, 0); setcvar(&rcon_secure_challengetimeout, 5); setcvar(&net_messagetimeout, 300); setcvar(&net_connecttimeout, 15);
	setcvar(&cl_rate, 20000);
	for (i = 0; i < rounds; i++)
	{
		host.realtime += R(4) ? R(300) / 1000.0 : R(4); fake_dirty = host.dirtytime + R(20) / 1000.0;
		if (R(10) == 0)
		{
			// as CL_EstablishConnection
			cls.connect_trying = true; cls.connect_remainingtries = R(4); cls.connect_nextsendtime = R(2) ? 0 : host.realtime + 1; cls.connect_mysocket = &sockets[0];
			addr(&cls.connect_address, peers[R(4)]); snprintf(cls.connect_userinfo, sizeof(cls.connect_userinfo), "%.1000s", R(3) ? "\\x\\y" : longword());
			if (R(2)) randomcrypto(&cls.crypto); else memset(&cls.crypto, 0, sizeof(cls.crypto));
			snprintf(cls.userinfo, sizeof(cls.userinfo), R(10) ? "\\name\\me\\*ip\\1.2.3.4:5\\team\\a" : "\\name\\%01250i", 7);
		}
		if (R(8) == 0)
		{
			// as CL_Rcon_f
			k = cls.rcon_ringpos;
			if (cls.rcon_commands[k][0]) { cls.rcon_commands[k][0] = 0; cls.rcon_trying--; }
			snprintf(cls.rcon_commands[k], sizeof(cls.rcon_commands[k]), "%s", R(3) ? "status" : longword());
			if (cls.rcon_commands[k][0]) cls.rcon_trying++;
			addr(&cls.rcon_addresses[k], peers[R(4)]); cls.rcon_address = cls.rcon_addresses[k]; cls.rcon_timeout[k] = host.realtime + 5; cls.rcon_ringpos = (k + 1) % MAX_RCONS;
		}
		if (R(20) == 0) { setcvar(&net_sourceaddresscheck, R(4) != 0); setcvar(&developer_networking, R(4) == 0 ? 1 + R(2) : 0); setcvar(&developer_extra, R(4) == 0); setcvar(&crypto_aeslevel, R(5) == 0 ? 3 : 0); setcvar(&qport, R(70000)); serverlist_consoleoutput = R(3) == 0; }
		if (R(30) == 0) setcvar(R(2) ? &net_fakeloss_send : &net_fakeloss_receive, R(3) == 0 ? 30 : 0);
		if (R(60) == 0) sv.active = !sv.active;
		if (R(30) == 0) key_dest = R(2) ? key_menu : key_game;
		for (k = R(4); k > 0; k--)
		{
			unsigned char *p = arrive(R(8) == 0, R(40) == 0 ? "local:1" : peers[R(3) ? 0 : R(4)]);
			if (R(3) && cls.connect_trying) arriving[numarriving].peer = cls.connect_address;
			switch (R(24))
			{
			case 0: case 1: case 2: n = command(p, "challenge %s", longword()); if (R(4) == 0) { memcpy(p + n, "\0vlen", 5); n += 5; } break;
			case 3: n = command(p, "challenge"); break;
			case 4: case 5: n = command(p, R(4) ? "accept" : "accept "); break;
			case 6: n = command(p, "reject %s", longword()); break;
			case 7: n = command(p, "extResponse %s", longword()); break;
			case 8: n = command(p, R(2) ? "ping" : "ack"); break;
			case 9: case 10: n = command(p, "c%s", (const char *[]){"123", "-99", "12345678901", "x", "", "0 1"}[R(6)]); break;
			case 11: n = command(p, "j"); break;
			case 12: n = command(p, "n%s", longword()); break;
			case 13: n = command(p, "n\\hostname\\%s\n1 2 \"x\"\n", word()); break;
			case 14:
				// (without the check the C writes behind its arrays for an unknown master)
				n = command(p, R(2) || !net_sourceaddresscheck.integer ? "infoResponse\n\\hostname\\x" : "getserversResponse\\%s\x07\x07\x07\x07\x66\x66\\EOT", ""); break;
			case 15: case 16:
				p[4] = CCREP_ACCEPT; StoreLittleLong(p + 5, R(2) ? 26001 : nexta()); p[9] = R(2); p[10] = 30 + R(10); p[11] = R(2);
				n = control(p, 4 + R(9)); break;
			case 17: p[4] = CCREP_REJECT; n = 5 + sprintf((char *)p + 5, "%.4000s", longword()) + 1; n += sprintf((char *)p + n, "second") + R(2); n = control(p, n); break;
			case 18: p[4] = CCREP_RCON; n = 5 + sprintf((char *)p + 5, "%.4000s", longword()) + R(2); n = control(p, n); break;
			case 19: p[4] = 0x80 + R(10); for (n = 5; n < 5 + R(60); n++) p[n] = nexta(); n = control(p, n); break;
			case 20: for (n = 0; n < R(100); n++) p[n] = nexta(); break;
			default:
				// of the game
				n = 8 + R(200); memset(p, 1, n);
				if (cls.netcon) arriving[numarriving].peer = cls.netcon->peeraddress;
				if (cls.protocol == PROTOCOL_QUAKEWORLD && R(4)) { StoreLittleLong(p, i + (cls.netcon ? cls.netcon->qw.incoming_sequence : 0) * (R(4) == 0)); StoreLittleLong(p + 4, 0); }
				else { StoreBigLong(p, (R(2) ? NETFLAG_UNRELIABLE : NETFLAG_DATA | NETFLAG_EOM) | n); StoreBigLong(p + 4, R(3) ? i : 0); }
			}
			arrived(n);
		}
		numarriving = min(numarriving, 8);
		L("frame %a", host.realtime);
		if (setjmp(frame) == 0) NetConn_ClientFrame();
		numarriving = 0;
		if (R(200) == 0 && cls.netcon) host.realtime = cls.netcon->timeout + 1;
		logstrings(); logconnections(); loglist();
		if (loglen > sizeof(logbuf) / 2) break;
	}
}

// ---- driver: a server that strangers want something of

void net_fuzz_connect(unsigned long long seed, int rounds)
{
	static const char *peers[] = {"7.7.0.1:26001", "7.7.0.1:26002", "7.7.0.2:26001", "[2001:1::1]:26002", "local:2", "7.7.0.3:1", "7.7.0.4:1", "7.7.0.5:1"};
	int i, k, n;
	reset(seed);
	live = 1; write_fail = R(3) == 0;
	server_setup();
	for (i = 0; i < svs.maxclients; i++) { clients[i].netconnection = NULL; clients[i].connecttime = R(1000); }
	if (R(2)) svs.maxclients = 1 + R(4);
	memset(sv_net_extresponse, 0, sizeof(sv_net_extresponse)); sv_net_extresponse_last = sv_net_extresponse_count = 0;
	addr(&sockets[2].address, "local:1"); sv_numsockets = 3; for (i = 0; i < 3; i++) sv_sockets[i] = &sockets[i];
	for (i = 0; i < DPMASTER_COUNT; i++) sv_masters[i].string = (const char *[]){"", "8.0.0.1", "[2001:8::1]", "no.such.name", "8.0.0.3:1", "", "local"}[i % 7];
	setcvar(&sv_heartbeatperiod, R(400)); setcvar(&net_messagetimeout, 300); setcvar(&cl_rate, 20000);
	rcon_password.string = "secret"; rcon_restricted_password.string = ""; rcon_restricted_commands.string = "";
	for (i = 0; i < rounds; i++)
	{
		host.realtime += R(4) ? R(500) / 1000.0 : R(8); fake_time += R(3);
		if (R(12) == 0) { setcvar(&sv_public, R(3) ? 1 : R(5) - 3); setcvar(&developer_extra, R(2)); setcvar(&crypto_developer, R(2)); setcvar(&crypto_aeslevel, R(6) == 0 ? 3 : 0); setcvar(&net_connect_entnum_ofs, R(3) ? 0 : R(5)); setcvar(&sv_status_privacy, R(2)); setcvar(&rcon_secure, R(3)); crypto_keyfp_recommended_length = R(4); }
		if (R(20) == 0) { sv.protocol = (protocolversion_t[]){PROTOCOL_DARKPLACES7, PROTOCOL_QUAKE, PROTOCOL_QUAKEDP, PROTOCOL_DARKPLACES3, PROTOCOL_DARKPLACES4, PROTOCOL_NEHAHRABJP3, PROTOCOL_QUAKEWORLD}[R(7)]; }
		if (R(40) == 0) sv_public_rejectreason.string = longword();
		if (R(100) == 0) sv.active = !sv.active; else if (R(3) == 0) sv.active = true;
		if (R(10) == 0)
		{
			// a client leaves, or gets into the game
			client_t *c = &clients[R(svs.maxclients)];
			if (R(2)) c->begun = !c->begun;
			else { if (c->netconnection) { if (host_client == c) host_client = NULL; NetConn_Close(c->netconnection); } c->netconnection = NULL; c->active = R(8) == 0; }
		}
		if (R(30) == 0) for (k = 0; k < svs.maxclients; k++) if (clients[k].netconnection) randomcrypto(&clients[k].netconnection->crypto);
		for (k = R(4); k > 0; k--)
		{
			const char *from = peers[R(8)]; const int to = !strcmp(from, "local:2") ? 2 : R(10) ? from[0] == '[' : R(3);
			unsigned char *p = arrive(to, from); int j;
			switch (R(20))
			{
			case 0: case 1: case 2: n = command(p, "getchallenge%s", R(2) ? "" : " more"); break;
			case 3: case 4: case 5: case 6: case 7: case 8:
				for (j = 0; j < MAX_CHALLENGES; j++) if (challenges[j].time > 0 && !LHNETADDRESS_Compare(&challenges[j].address, &arriving[numarriving].peer)) break;
				n = command(p, "connect");
				if (R(12)) n += sprintf((char *)p + n, "\\protocol\\darkplaces %i", R(20) ? 3 : 4);
				if (R(8)) n += sprintf((char *)p + n, "\\protocols\\DP7 DP6");
				if (R(6) == 0) n += sprintf((char *)p + n, "\\message\\%.3000s", longword());
				if (R(12)) n += sprintf((char *)p + n, "\\challenge\\%s", j < MAX_CHALLENGES && R(12) ? challenges[j].string : "wrong");
				if (R(12) == 0) n += sprintf((char *)p + n, "\\");
				break;
			case 9: n = command(p, "getinfo%s%s", R(2) ? " " : "", R(2) ? word() : ""); break;
			case 10: n = command(p, "getstatus%s%s", R(2) ? " " : "", R(2) ? word() : ""); break;
			case 11: n = command(p, R(3) ? "extResponse %s" : "ping", longword()); break;
			case 12: n = command(p, "rcon%s%s", R(3) ? " secret " : " ", longword()); break;
			case 13: case 14: case 15: case 16: case 17:
				p[4] = 1 + R(5); n = 5;
				if (p[4] == CCREQ_RCON) { n += sprintf((char *)p + n, R(3) ? "secret" : "%.5000s", longword()) + 1; n += sprintf((char *)p + n, "%.5000s", longword()) + R(2); }
				else if (p[4] == CCREQ_PLAYER_INFO) { p[n] = R(6); n += R(6) != 0; }
				else if (p[4] == CCREQ_RULE_INFO) n += sprintf((char *)p + n, "%s", word()) + 1;
				else { n += sprintf((char *)p + n, R(10) ? "QUAKE" : "HEXEN2") + 1; p[n++] = R(10) ? 3 : 4; }
				n = control(p, n);
				break;
			default:
				for (j = 0; j < svs.maxclients; j++) if (clients[j].netconnection && R(2)) { arriving[numarriving].peer = clients[j].netconnection->peeraddress; arriving[numarriving].socket = clients[j].netconnection->mysocket - sockets; break; }
				n = 8 + R(100); memset(p, 2, n); StoreBigLong(p, NETFLAG_UNRELIABLE | n); StoreBigLong(p + 4, i);
			}
			arrived(n);
		}
		L("frame %a", host.realtime);
		if (setjmp(frame) == 0) NetConn_ServerFrame();
		numarriving = 0;
		if (R(4) == 0) { k = R(3); if (setjmp(frame) == 0) NetConn_Heartbeat(k); L("heartbeat %a %a", nextheartbeattime, sv_heartbeatperiod.value); }
		L("client %i challenges %016llx flood %016llx %016llx", host_client ? (int)(host_client - clients) : -1, hashof(challenges, sizeof(challenges)), hashof(sv.connectfloodaddresses, sizeof(sv.connectfloodaddresses)), hashof(sv.getstatusfloodaddresses, sizeof(sv.getstatusfloodaddresses)));
		for (k = 0; k < min(svs.maxclients, 20); k++) L(" %i %i %i %s", clients[k].active, clients[k].begun, clients[k].netconnection != NULL, clients[k].netconnection ? clients[k].netconnection->address : "");
		logstrings(); logconnections();
		if (loglen > sizeof(logbuf) / 2) break;
	}
	host_client = NULL;
}

// ---- driver: opening and choosing sockets, reads and writes that get lost, and the list's small functions

void net_fuzz_ports(unsigned long long seed, int rounds)
{
	static const char *names[] = {"", "", "1.2.3.4", "[::1]:5", "10.0.0.1:77", "nonsense", "[x", "local"};
	static cvar_t var; static char fav[2048]; static unsigned char data[100]; lhnetaddress_t a; int i, k, n; unsigned x, y;
	reset(seed);
	live = 1; netconn_mempool = NULL; serverlist_cachecount = 0; cl_numsockets = 0; setcvar(&net_slist_debug, 0); setcvar(&net_slist_pause, 0);
	for (i = 0; i < rounds; i++)
	{
		net_address.string = names[R(8)]; net_address_ipv6.string = names[R(8)];
		setcvar(&cl_netport, R(3) ? 0 : R(90000) - 10000); setcvar(&sv_netport, R(3) ? 26000 : R(90000) - 10000);
		setcvar(&net_fakeloss_send, R(4) ? 0 : 50); setcvar(&net_fakeloss_receive, R(4) ? 0 : 50); setcvar(&developer_networking, R(4) == 0);
		cls.state = R(4) ? ca_disconnected : ca_dedicated; write_fail = R(2);
		switch (R(9))
		{
		case 0: NetConn_OpenClientPorts(); break;
		case 1: k = R(4) != 0; if (setjmp(frame) == 0) NetConn_OpenServerPorts(k); break;
		case 2: if (R(3) == 0) NetConn_CloseClientPorts(); if (R(3) == 0) NetConn_CloseServerPorts(); break;
		case 3: case 4:
			randompeer(&a); if (R(20) == 0) a.addresstype = LHNETADDRESSTYPE_NONE;
			{
				lhnetsocket_t *c = NetConn_ChooseClientSocketForAddress(&a), *s = NetConn_ChooseServerSocketForAddress(&a);
				L("chosen %i %i", c ? (int)(c - sockets) : -1, s ? (int)(s - sockets) : -1);
				if (R(2)) c = s;
				if (c) { for (n = 0; n < 100; n++) data[n] = nexta(); n = R(100); L("write %i", NetConn_Write(c, data, n, &a)); L("write %i", NetConn_WriteString(c, word(), &a)); }
				if (c && a.addresstype) { unsigned char *p = arrive(c - sockets, "1.1.1.1:1"); for (n = 0; n < 100; n++) p[n] = nexta(); arriving[numarriving++].length = R(100) - 1; memset(data, 0, sizeof(data)); n = NetConn_Read(c, data, sizeof(data), &a); L("read %i", n); logdata("data", data, sizeof(data)); numarriving = 0; }
			}
			break;
		case 5:
			for (k = 0, n = 0; k < 20; k++) n += R(4) ? sprintf(fav + n, "%s ", names[R(8)]) : R(2) ? sprintf(fav + n, "%.44s ", "KKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKKK") : sprintf(fav + n, "\"%s\" ", word());
			var.string = fav; memset(favorites, 0, sizeof(favorites)); memset(favorites_idfp, 0, sizeof(favorites_idfp));
			NetConn_UpdateFavorites_c(&var);
			L("favorites %u %u %016llx %016llx", nFavorites, nFavorites_idfp, hashof(favorites, sizeof(favorites)), hashof(favorites_idfp, sizeof(favorites_idfp)));
			break;
		case 6:
			memset(serverlist_andmasks, 3, sizeof(serverlist_andmasks)); memset(serverlist_ormasks, 4, sizeof(serverlist_ormasks)); ServerList_ResetMasks();
			L("masks %016llx %016llx", hashof(serverlist_andmasks, sizeof(serverlist_andmasks)), hashof(serverlist_ormasks, sizeof(serverlist_ormasks)));
			break;
		case 7:
			for (k = serverlist_cachecount; k < 20; k++) { char t[40]; sprintf(t, "7.0.0.%i:1", k); NetConn_ClientParsePacket_ServerList_PrepareQuery(PROTOCOL_DARKPLACES7, t, false); }
			for (k = 0; k < 20; k++) { serverlist_cache[k].info.ping = R(2); serverlist_cache[k].info.numhumans = R(40) - 10; serverlist_cache[k].info.maxplayers = R(40); }
			ServerList_GetPlayerStatistics(&x, &y); L("statistics %u %u", x, y);
			break;
		case 8:
			for (k = 0; k < 4; k++) { n = R(MAX_RCONS); if (!cls.rcon_commands[n][0]) cls.rcon_trying++; sprintf(cls.rcon_commands[n], "command %i", k); randompeer(&cls.rcon_addresses[n]); cls.rcon_timeout[n] = host.realtime + R(3) - 1; }
			cls.rcon_ringpos = R(MAX_RCONS); host.realtime += R(2);
			NetConn_UpdateSockets(); L("trying %i", cls.rcon_trying);
		}
		L("ports %u %u %i %i cvars %i %i", cl_numsockets, sv_numsockets, NetConn_HaveClientPorts(), NetConn_HaveServerPorts(), cl_netport.integer, sv_netport.integer);
	}
	cls.state = ca_disconnected;
}

// ---- for the benchmark: servers that ask us, and an answer of each to the client

static lhnetaddress_t benchpeer;
void net_bench_server_setup(void)
{
	reset(1); server_setup(); quiet = 1; svs.maxclients = 16; sv.protocol = PROTOCOL_DARKPLACES7; setcvar(&sv_public, 1); setcvar(&net_getstatusfloodblockingtimeout, 0); setcvar(&net_challengefloodblockingtimeout, 0); setcvar(&developer_extra, 0); setcvar(&developer_networking, 0);
	addr(&benchpeer, "5.6.7.8:9");
}
void net_bench_server(const char *text, int n, int times)
{
	static unsigned char packet[2000]; int i;
	memset(packet, 255, 4); memcpy(packet + 4, text, n);
	for (i = 0; i < times; i++) NetConn_ServerParsePacket(&sockets[0], packet, n + 4, &benchpeer);
}
