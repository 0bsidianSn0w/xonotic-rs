// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// Behind netconn.c and the parts of lhnet.c, hmac.c, mdfour.c and the message functions it needs: an engine that only
// logs, and drivers that run the code above on random input. difftest/netchan.rs compiles all of it twice, as the
// original C (netref_*) and with the Rust port (netxrs_*); the logs of a driver must be the same. No sockets, no DNS.

#undef snprintf
#undef vsnprintf
#undef sprintf
#undef strcpy
#undef strcat
#undef strncpy
#include <stdio.h>
#include <arpa/inet.h>

// ---- the log

static char logbuf[1 << 25];
static size_t loglen;
static int quiet; // for the benchmarks
size_t net_log_take(const char **p) { size_t n = loglen; *p = logbuf; loglen = 0; return n; }
static void putlog(const char *s, size_t n)
{
	if (quiet) return;
	if (loglen + n > sizeof(logbuf)) { fprintf(stderr, "log full\n"); abort(); }
	memcpy(logbuf + loglen, s, n);
	loglen += n;
}
static void vlog(const char *f, va_list a)
{
	static char b[70000]; int n;
	if (quiet) return;
	n = vsnprintf(b, sizeof(b), f, a);
	// the source line of a warning
	char *w = strstr(b, ": src string unterminated");
	if (w) { char *c = w; while (c > b && c[-1] >= '0' && c[-1] <= '9') c--; memmove(c, w, strlen(w) + 1); n = strlen(b); }
	n = n < (int)sizeof(b) ? n : (int)sizeof(b) - 1;
	// addresses in memory, and the prefix in __func__
	for (w = b; (w = memchr(w, '0', b + n - w)); w++)
		if (w[1] == 'x' && strspn(w + 2, "0123456789abcdef") == 12) { memmove(w + 2, w + 14, b + n - (w + 14) + 1); n -= 12; }
	for (w = b; (w = memchr(w, 'n', b + n - w)); w++)
	{
		int k = !strncmp(w, "netref_", 7) ? 7 : !strncmp(w, "netxrs_", 7) ? 7 : 0;
		if (k) { memmove(w, w + k, b + n - (w + k) + 1); n -= k; }
	}
	putlog(b, n);
}
static void L(const char *f, ...) { va_list a; va_start(a, f); vlog(f, a); va_end(a); putlog("\n", 1); }
static unsigned long long hashof(const void *p, size_t n)
{
	const unsigned char *b = p; unsigned long long h = 1469598103934665603ULL, v;
	for (; n >= 8; n -= 8, b += 8) { memcpy(&v, b, 8); h = (h ^ v) * 0x9E3779B97F4A7C15ULL; h ^= h >> 29; }
	for (; n; n--, b++) h = (h ^ *b) * 1099511628211ULL;
	return h;
}
static void logdata(const char *what, const void *data, size_t n)
{
	char hex[129]; size_t i; const unsigned char *b = data;
	if (quiet) return;
	for (i = 0; i < n && i < 64; i++) sprintf(hex + 2 * i, "%02x", b[i]);
	hex[2 * i] = 0;
	L("%s %zu %016llx %s", what, n, hashof(data, n), hex);
}

// ---- random numbers: one row for the driver, one for the stand-ins (so a missing call shows)

static unsigned long long rnga, rngb;
static unsigned nexta(void) { rnga = rnga * 6364136223846793005ULL + 1442695040888963407ULL; return rnga >> 33; }
static unsigned nextb(void) { rngb = rngb * 6364136223846793005ULL + 1442695040888963407ULL; return rngb >> 33; }
static int R(int n) { return nexta() % n; }

// ---- what the drivers call by the C's names (static there)

#ifdef HARNESS_XRS
#define NetConn_ClientParsePacket xrs_net_client_packet
#define NetConn_ServerParsePacket xrs_net_server_packet
#define NetConn_ReceivedMessage(c, d, n, p, t) xrs_net_receive(c, d, n, p, t, &xrs_netenv)
#define NetConn_PreventFlood(a, l, n, t, r) xrs_net_prevent_flood(a, l, n, t, r, host.realtime)
#define NetConn_ClientParsePacket_ServerList_PrepareQuery(p, s, f) xrs_net_slist_add(&xrs_slist, p, s, f)
#define ServerList_BuildDPServerQuery(b, n, t) xrs_net_slist_query(serverlist_dpserverquerykey, b, n, t)
#endif

// ---- the engine

sizebuf_t dummy;
client_state_t cl; client_static_t cls; server_t sv; server_static_t svs; host_static_t host; sys_t sys;
client_t *host_client; keydest_t key_dest; enum m_state_e m_state; gamemode_t gamemode;
cvar_state_t cvars_all; cmd_state_t *cmd_local; prvm_prog_t prvm_prog_list[PRVM_PROG_MAX]; prvm_eval_t prvm_badvalue;
cvar_t cl_rate, cl_rate_burstsize, crypto_aeslevel, crypto_developer, developer_extra, qport, rcon_password, rcon_secure, rcon_secure_challengetimeout, sv_status_privacy, teamplay;
int crypto_keyfp_recommended_length; char cl_connect_status[MAX_QPATH]; const char *gamenetworkfiltername = "Xonotic"; char com_modname[MAX_OSPATH] = "data";
char com_token[MAX_INPUTLINE]; unsigned com_token_len;

static long fake_time; static double fake_dirty; static int crypto_fail, write_fail, live; // live: with sockets, connections and encryption that do something
static unsigned char lastwrite[70000]; static int lastwritelen;
long fake_time_get(void) { L("time"); return fake_time; }
int fake_rand(void) { int r = nextb(); L("rand"); return r; }
double Sys_DirtyTime(void) { return fake_dirty; }
void Con_Printf(const char *f, ...) { va_list a; putlog("P:", 2); va_start(a, f); vlog(f, a); va_end(a); }
void Con_DPrintf(const char *f, ...) { va_list a; putlog("D:", 2); va_start(a, f); vlog(f, a); va_end(a); }
void Con_Print(const char *m) { putlog("p:", 2); putlog(m, strlen(m)); }
void Con_DPrint(const char *m) { putlog("d:", 2); putlog(m, strlen(m)); }
void Sys_Print(const char *m, size_t n) { putlog("T:", 2); putlog(m, n); }
// leaves the frame, through the Rust code, as the engine does
#include <setjmp.h>
static jmp_buf frame;
void Host_Error(const char *f, ...) { va_list a; putlog("ERROR ", 6); va_start(a, f); vlog(f, a); va_end(a); putlog("\n", 1); longjmp(frame, 1); }
#define FRAME(call) (setjmp(frame) ? -99 : (call))
void *_Mem_Alloc(mempool_t *pool, void *old, size_t size, size_t align, const char *file, int line)
{
	size_t *p = calloc(1, size + 16); p[0] = size;
	if (old) { size_t *o = (size_t *)old - 2; memcpy(p + 2, old, o[0] < size ? o[0] : size); free(o); }
	return p + 2;
}
void _Mem_Free(void *d, const char *f, int l) { if (d) free((size_t *)d - 2); }
mempool_t *_Mem_AllocPool(const char *n, unsigned f, mempool_t *p, const char *fn, int l) { return NULL; }
void *_Thread_CreateMutex(const char *f, int l) { return NULL; }
void _Thread_DestroyMutex(void *m, const char *f, int l) {}
qbool Thread_HasThreads(void) { return false; }
int _Thread_LockMutex(void *m, const char *f, int l) { return 0; }
int _Thread_UnlockMutex(void *m, const char *f, int l) { return 0; }
int Sys_CheckParm(const char *p) { return 0; }
void Com_HexDumpToConsole(const unsigned char *d, int n) { logdata("hexdump", d, n); }
void SZ_HexDumpToConsole(const sizebuf_t *b) { logdata("szdump", b->data, b->cursize); }
void CL_Disconnect(void) { L("CL_Disconnect"); if (live && cls.netcon) NetConn_Close(cls.netcon); cls.netcon = NULL; cls.state = ca_disconnected; }
void CL_DisconnectEx(qbool k, const char *r, ...) { L("CL_DisconnectEx %i %s", k, r); CL_Disconnect(); }
void CL_ForwardToServer(const char *s) { L("CL_ForwardToServer %s", s); }
void CL_ParseServerMessage(void) { logdata("CL_Parse", cl_message.data, cl_message.cursize); }
void SV_ReadClientMessage(void) { logdata("SV_Read", sv_message.data, sv_message.cursize); }
// (the client must not keep the closed connection: the next packets would be compared with freed memory)
void SV_ConnectClient(int n, netconn_t *c) { L("SV_ConnectClient %i", n); if (live) { svs.clients[n].netconnection = c; svs.clients[n].active = true; return; } if (svs.clients[n].netconnection == c) svs.clients[n].netconnection = NULL; NetConn_Close(c); }
void SV_SendServerinfo(client_t *c) { L("SV_SendServerinfo %i", (int)(c - svs.clients)); }
void Cmd_AddCommand(unsigned f, const char *n, xcommand_t x, const char *d) {}
void Cmd_PreprocessAndExecuteString(cmd_state_t *c, const char *t, size_t n, cmd_source_t s, qbool l) { L("exec %.*s", (int)n, t); }
void Con_Rcon_Redirect_Init(lhnetsocket_t *s, lhnetaddress_t *d, qbool p) { L("redirect %i", p); }
void Con_Rcon_Redirect_End(void) { L("redirect end"); }
cvar_t *Cvar_FindVarAfter(cvar_state_t *c, const char *p, unsigned f) { L("Cvar_FindVarAfter %s", p); return strlen(p) % 2 ? &hostname : NULL; }
void Cvar_RegisterCallback(cvar_t *v, void (*c)(cvar_t *)) {}
void Cvar_RegisterVariable(cvar_t *v) {}
void Cvar_RegisterVirtual(cvar_t *v, const char *n) {}
void Cvar_SetQuick(cvar_t *v, const char *s) {}
void Cvar_SetValueQuick(cvar_t *v, float f) {}
void Protocol_Names(char *b, size_t n) { memcpy(b, "DP7", 4); }
unsigned int PRVM_EDICT_NUM_ERROR(prvm_prog_t *p, unsigned int n, const char *f, int l) { abort(); }
static const char *qcstrings[8] = {"", "a status", "with \\ and \n and \" in it", NULL, "\\\\\\", "spec\tator", "x", "y"};
const char *PRVM_GetString(prvm_prog_t *p, int n) { return qcstrings[n & 7]; }

// encryption that is none, but changes length and contents, and sometimes fails
void Crypto_LoadKeys(void) {}
qbool Crypto_FinishInstance(crypto_t *o, crypto_t *i) { logdata("finish", i, offsetof(crypto_t, data)); *o = *i; memset(i, 0, sizeof(*i)); return true; }
static crypto_t instance;
static void randomcrypto(crypto_t *c)
{
	memset(c, 0, sizeof(*c));
	if (nextb() % 5) sprintf(c->client_idfp, "client%u", nextb() % 2);
	if (nextb() % 5) sprintf(c->client_keyfp, "ca%u", nextb() % 2);
	if (nextb() % 5) sprintf(c->server_idfp, "server%u", nextb() % 8 == 0);
	if (nextb() % 5) sprintf(c->server_keyfp, "ca%u", nextb() % 8 == 0);
	c->client_issigned = nextb() % 2; c->server_issigned = nextb() % 2; c->use_aes = nextb() % 2; c->authenticated = nextb() % 4 != 0;
}
crypto_t *Crypto_ServerGetInstance(lhnetaddress_t *p)
{
	L("GetInstance");
	if (!live || nextb() % 3) return NULL;
	randomcrypto(&instance);
	return &instance;
}
const char *Crypto_GetInfoResponseDataString(void) { return host.dirtytime > 500 ? "1 key@ca" : NULL; }
qbool Crypto_ServerAppendToChallenge(const char *i, size_t n, char *o, size_t *l, size_t m)
{
	logdata("append", i, n); L("%zu of %zu", *l, m);
	if (!live || nextb() % 2) return false;
	memcpy(o + *l, "vlen\0\0\0\0d0pk", 13); *l += 13;
	return true;
}
static int cryptopacket(const char *i, size_t n, char *o, size_t *l, const char *replacement)
{
	int r = nextb() % 12;
	logdata("cryptopacket", i, n); L("room %zu", *l);
	if (!live || r > 2) return CRYPTO_NOMATCH;
	*l = 0;
	if (r == 2) { *l = sprintf(o, "%s", replacement); return CRYPTO_REPLACE; }
	if (nextb() % 4) { *l = 5 + nextb() % 3000; memset(o, 'd', *l); }
	return r ? CRYPTO_DISCARD : CRYPTO_MATCH;
}
int Crypto_ClientParsePacket(const char *i, size_t n, char *o, size_t *l, lhnetaddress_t *p, const char *s) { L("from %s", s); return cryptopacket(i, n, o, l, nextb() % 3 ? "challenge" : "challenge replaced!"); }
int Crypto_ServerParsePacket(const char *i, size_t n, char *o, size_t *l, lhnetaddress_t *p) { return cryptopacket(i, n, o, l, nextb() % 3 ? "connect\\protocol\\darkplaces 3" : "connect\\protocol\\darkplaces 3\\protocols\\DP7\\message\\hi"); }
qbool Crypto_RetrieveHostKey(lhnetaddress_t *p, int *k, char *fp, size_t fn, char *id, size_t in, int *a, qbool *s)
{
	char t[128]; int i;
	LHNETADDRESS_ToString(p, t, sizeof(t), true);
	L("RetrieveHostKey %s %zu %zu", t, fn, in);
	if (p->port % 3) return false;
	for (i = 0; i < FP64_SIZE; i++) id[i] = 'A' + p->port / 3 % 4;
	id[i] = 0;
	return true;
}
const void *Crypto_EncryptPacket(crypto_t *c, const void *src, size_t n, void *dst, size_t *len, size_t max)
{
	size_t i; unsigned char *d = dst;
	logdata("encrypt", src, n); L("room %zu", max);
	*len = n;
	if (!c->authenticated) return src;
	if (crypto_fail && nextb() % 8 == 0) return NULL;
	*len = n + 16;
	if (*len > max) abort();
	for (i = 0; i < 16; i++) d[i] = i + 1;
	for (i = 0; i < n; i++) d[16 + i] = ((const unsigned char *)src)[i] ^ 0x5a;
	return dst;
}
const void *Crypto_DecryptPacket(crypto_t *c, const void *src, size_t n, void *dst, size_t *len, size_t max)
{
	size_t i; const unsigned char *s = src;
	logdata("decrypt", src, n); L("room %zu", max);
	*len = n;
	if (!c->authenticated) return src;
	if (n < 16 || n - 16 > max) return NULL;
	*len = n - 16;
	for (i = 0; i < *len; i++) ((unsigned char *)dst)[i] = s[16 + i] ^ 0x5a;
	return dst;
}

// sockets
static lhnetsocket_t sockets[32]; static int nextsocket;
static struct { int socket, length; lhnetaddress_t peer; unsigned char data[70000]; } arriving[8]; static int numarriving;
void LHNET_Init(void) {}
void LHNET_Shutdown(void) {}
int LHNET_DefaultDSCP(int d) { return 0; }
void LHNET_CloseSocket(lhnetsocket_t *s) { L("close %i", (int)(s - sockets)); }
lhnetsocket_t *LHNET_OpenSocket_Connectionless(lhnetaddress_t *a)
{
	lhnetsocket_t *s;
	logdata("open", a, a->addresstype == LHNETADDRESSTYPE_LOOP ? 8 : 36);
	if (nextb() % 3 == 0) return NULL;
	s = &sockets[2 + nextsocket++ % 30];
	s->address = *a;
	return s;
}
lhnetaddress_t *LHNET_AddressFromSocket(lhnetsocket_t *s) { return &s->address; }
int LHNET_Read(lhnetsocket_t *s, void *c, int n, lhnetaddress_t *a)
{
	int i, length;
	for (i = 0; i < numarriving; i++)
	{
		if (arriving[i].socket != (int)(s - sockets)) continue;
		length = min(arriving[i].length, n); *a = arriving[i].peer;
		if (length > 0) memcpy(c, arriving[i].data, length);
		numarriving--;
		memmove(&arriving[i], &arriving[i + 1], (numarriving - i) * sizeof(arriving[0]));
		L("read %i of %i", length, n);
		return length;
	}
	return 0;
}
int LHNET_Write(lhnetsocket_t *s, const void *c, int n, const lhnetaddress_t *a)
{
	char t[128];
	if (!quiet) LHNETADDRESS_ToString(a, t, sizeof(t), true);
	L("write %i %s", (int)(s - sockets), t);
	logdata(" ", c, n);
	memcpy(lastwrite, c, n); lastwritelen = n;
	return write_fail && nextb() % 8 == 0 ? -1 : n;
}

static int category(const serverlist_entry_t *e) { L("category %s", e->info.cname); return e->info.ping % 3; }
int (*MR_GetServerListEntryCategory)(const serverlist_entry_t *entry) = category;

static void setcvar(cvar_t *v, float f) { v->value = f; v->integer = (int)f; }
static void addr(lhnetaddress_t *a, const char *s) { memset(a, 0, sizeof(*a)); if (!LHNETADDRESS_FromString(a, s, 26000)) abort(); }

// everything back to the start
static netconn_t *conns[2];
static void reset(unsigned long long seed)
{
	int i;
	rnga = seed * 2 + 1; rngb = seed * 3 + 7;
	for (i = 0; i < 4; i++) { nexta(); nextb(); }
	loglen = quiet = 0;
	if (!conns[0]) for (i = 0; i < 2; i++) conns[i] = calloc(1, sizeof(netconn_t));
	memset(&cls, 0, sizeof(cls)); memset(&host, 0, sizeof(host)); memset(&cl, 0, 1024);
	memset(challenges, 0, sizeof(challenges)); memset(sv.connectfloodaddresses, 0, sizeof(sv.connectfloodaddresses)); memset(sv.getstatusfloodaddresses, 0, sizeof(sv.getstatusfloodaddresses));
	memset(namecache, 0, sizeof(namecache)); namecacheposition = 0;
	cl_message.data = cl_message_buf; cl_message.maxsize = sizeof(cl_message_buf); cl_message.cursize = 0;
	sv_message.data = sv_message_buf; sv_message.maxsize = sizeof(sv_message_buf); sv_message.cursize = 0;
	memset(sockets, 0, sizeof(sockets));
	addr(&sockets[0].address, "10.0.0.1:26001"); addr(&sockets[1].address, "[1:2:3:4:5:6:7:8]:26002");
	cl_numsockets = 2; cl_sockets[0] = &sockets[0]; cl_sockets[1] = &sockets[1];
	host.realtime = 1000 + R(1000); fake_dirty = host.dirtytime = R(1000); fake_time = 1700000000;
	setcvar(&developer_networking, 0); setcvar(&net_test, 0); setcvar(&developer_extra, 0); setcvar(&net_sourceaddresscheck, 1);
	crypto_fail = write_fail = live = numarriving = nextsocket = 0;
	while (netconn_list) { netconn_t *c = netconn_list; netconn_list = c->next; free((size_t *)c - 2); }
	setcvar(&net_fakeloss_send, 0); setcvar(&net_fakeloss_receive, 0); setcvar(&net_connect_entnum_ofs, 0); setcvar(&crypto_aeslevel, 0); setcvar(&crypto_developer, 0);
	sv.active = false; svs.clients = NULL; svs.maxclients = 0; host_client = NULL; nextheartbeattime = 0;
	sv_numsockets = 0; memset(sv_sockets, 0, sizeof(sv_sockets));
}

// ---- driver: the packet channel. Two connections talk to each other over a bad line.

static unsigned char line[2][64][70000]; static int linelen[2][64];
static void logconn(int w)
{
	netconn_t *c = conns[w]; netconn_t *next = c->next; lhnetsocket_t *s = c->mysocket; unsigned char *d = c->message.data;
	c->next = NULL; c->mysocket = NULL; c->message.data = NULL;
	L("conn %i %016llx graph %016llx seq %u %u %u %u %u len %i %i %i clear %a %a", w, hashof(c, sizeof(*c)), hashof(c->incoming_netgraph, sizeof(c->incoming_netgraph)), c->outgoing_unreliable_sequence, c->nq.ackSequence, c->nq.sendSequence, c->nq.receiveSequence, c->nq.unreliableReceiveSequence,
		c->sendMessageLength, c->receiveMessageLength, c->message.cursize, c->cleartime, c->incoming_cleartime);
	c->next = next; c->mysocket = s; c->message.data = d;
	L("cls %u %u msg %i %i %016llx %016llx", cls.qw_incoming_sequence, cls.qw_outgoing_sequence, cl_message.cursize, sv_message.cursize, hashof(&cl_message.maxsize, 16), hashof(&sv_message.maxsize, 16));
}
static int randomsize(void) { switch (R(8)) { case 0: return 0; case 1: return R(70000); case 2: return 65520 + R(40); case 3: return 1370 + R(40); case 4: return 1016 + R(16); case 5: return R(6000); default: return R(200); } }
void net_fuzz_channel(unsigned long long seed, int rounds)
{
	static unsigned char data[70000]; int i, w; protocolversion_t protocol;
	reset(seed);
	for (i = 0; i < 70000; i++) data[i] = nexta();
	memset(linelen, 0, sizeof(linelen));
	protocol = R(5) < 2 ? PROTOCOL_QUAKEWORLD : R(2) ? PROTOCOL_DARKPLACES7 : PROTOCOL_QUAKE;
	for (w = 0; w < 2; w++)
	{
		netconn_t *c = conns[w];
		memset(c, 0, sizeof(*c));
		c->mysocket = &sockets[w]; c->message.data = c->messagedata; c->message.maxsize = sizeof(c->messagedata);
		addr(&c->peeraddress, w ? "1.2.3.4:5" : "[a:b::c]:77");
		c->crypto.authenticated = seed % 3 == 0;
		if (R(6) == 0) c->outgoing_unreliable_sequence = c->nq.sendSequence = c->nq.ackSequence = 0u - R(4), c->nq.receiveSequence = 0u - R(4);
	}
	cls.netcon = conns[0]; cls.qw_qport = nexta();
	crypto_fail = R(3) == 0; write_fail = R(3) == 0;
	for (i = 0; i < rounds; i++)
	{
		int op = R(10), n;
		w = R(2);
		host.realtime += R(3) ? R(100) / 1000.0 : R(3);
		if (R(20) == 0) { setcvar(&net_test, R(2)); setcvar(&cl_rate, R(4) ? R(100000) : 0); setcvar(&cl_rate_burstsize, R(5000)); setcvar(&developer_networking, R(10) == 0); }
		if (op < 2)
		{
			netconn_t *c = conns[w];
			n = R(3) ? R(300) : randomsize();
			// QuakeWorld's reliable messages are short, a longer one stops the connection for good
			if (protocol == PROTOCOL_QUAKEWORLD && R(20)) n %= 700;
			if (c->message.cursize + n <= c->message.maxsize) { memcpy(c->message.data + c->message.cursize, data + R(100), min(n, 69900)); c->message.cursize += n; }
			L("queue %i %i", w, n);
		}
		else if (op < 6)
		{
			sizebuf_t m; int r;
			memset(&m, 0, sizeof(m));
			n = randomsize(); m.data = data; m.maxsize = sizeof(data); m.cursize = n;
			lastwritelen = -1;
			if (R(4)) L("cansend %i", NetConn_CanSend(conns[w]));
			const int rate = R(20) ? 1000 + R(100000) : 0, burst = R(3000), drop = R(8) == 0;
			r = FRAME(NetConn_SendUnreliableMessage(conns[w], &m, protocol, rate, burst, drop));
			L("send %i %i = %i", w, n, r);
		}
		else
		{
			unsigned char *p = data; int from = R(64), r; static unsigned char forged[70000];
			n = linelen[w][from];
			p = line[w][from];
			if (R(5) == 0 || !n)
			{
				// a forged header close to what is expected
				netconn_t *c = conns[w]; unsigned seq, flags;
				n = R(3) ? 8 + R(40) : 8 + R(1100);
				if (R(30) == 0) n = 65535;
				memcpy(forged, data + R(100), n);
				seq = R(6) == 0 ? nexta() * 2 + R(2) : R(3) == 0 ? c->nq.sendSequence - 1 : R(2) ? c->nq.receiveSequence + R(2) : c->nq.unreliableReceiveSequence + R(R(5) ? 3 : 500) - 1;
				flags = (R(4) ? 1 << (16 + R(6)) : nexta() * 2) | (R(2) ? NETFLAG_EOM : 0);
				if (R(8)) flags &= 0x7fffffff;
				if (protocol == PROTOCOL_QUAKEWORLD)
				{
					StoreLittleLong(forged, (c->qw.incoming_sequence + R(R(5) ? 3 : 500)) | (unsigned)R(2) << 31);
					StoreLittleLong(forged + 4, (nexta() & 0x7fffffff) >> R(31) | (unsigned)R(2) << 31);
				}
				else { StoreBigLong(forged, (flags & ~0xffff) | n); StoreBigLong(forged + 4, seq); }
				if (c->crypto.authenticated) { int k; memmove(forged + 16, forged, n); for (k = 0; k < n; k++) forged[16 + k] ^= 0x5a; n += 16; }
				p = forged;
			}
			else if (R(8) == 0)
			{
				memcpy(forged, p, n);
				if (R(2)) n = R(n + 1); else if (n) forged[R(R(2) ? n : min(n, 24))] ^= 1 << R(8);
				p = forged;
			}
			r = R(300); r = FRAME(NetConn_ReceivedMessage(conns[w], p, n, protocol, r));
			L("receive %i %i = %i", w, n, r);
			if (r == 2) logdata("message", w ? sv_message.data : cl_message.data, w ? sv_message.cursize : cl_message.cursize);
			if (R(2)) linelen[w][from] = 0;
			if (R(2)) lastwritelen = -1;
		}
		// what was sent may arrive at the other side, whenever
		if (lastwritelen > 0 && R(8)) { int k = R(64); memcpy(line[!w][k], lastwrite, lastwritelen); linelen[!w][k] = lastwritelen; }
		lastwritelen = -1;
		logconn(w);
	}
}

// ---- driver: the client's view of servers

static void loglist(void)
{
	unsigned i; netconn_t *nc = cls.netcon; lhnetsocket_t *s = cls.connect_mysocket;
	L("list %u of %u view %u %016llx cache %016llx masters %u %u servers %u %u stage %u %016llx %016llx", serverlist_cachecount, serverlist_maxcachecount, serverlist_viewcount, hashof(serverlist_viewlist, serverlist_viewcount * 2), hashof(serverlist_cache, serverlist_cachecount * sizeof(*serverlist_cache)),
		masterquerycount, masterreplycount, serverquerycount, serverreplycount, serverlist_querystage, hashof(dpmasterstatus, sizeof(dpmasterstatus)), hashof(qwmasterstatus, sizeof(qwmasterstatus)));
	if (serverlist_cachecount < 40)
		for (i = 0; i < serverlist_cachecount; i++)
		{
			serverlist_entry_t *e = &serverlist_cache[i];
			L(" %u %s ping %i cat %i fav %i %s|%s|%s|%s|%s %i/%i/%i/%i/%i p%i v%i %016llx", i, e->info.cname, e->info.ping, e->info.category, e->info.isfavorite, e->info.name, e->info.game, e->info.mod, e->info.map, e->info.qcstatus, e->info.maxplayers, e->info.numplayers, e->info.numbots, e->info.numhumans, e->info.freeslots, e->info.protocol, e->info.gameversion, hashof(e, sizeof(*e)));
		}
	cls.netcon = NULL; cls.connect_mysocket = NULL;
	L("cls %016llx ext %u %016llx", hashof(&cls, sizeof(cls)), cl_net_extresponse_last, hashof(cl_net_extresponse, sizeof(cl_net_extresponse)));
	cls.netcon = nc; cls.connect_mysocket = s;
}
static const char *words[] = {"Xonotic", "xonotic", "XONOTIC", "data", "^1Red^7 ^xF0Aserver", "^^x", "^", "^x12", "stormkeep", "g-23", "", "a", "server", "CTF", "0", "1", "16", "-1", " 12abc", "99999999999999999999", "+3", "2147483648", "A name that is much too long for the thirty-two or one hundred and twenty-eight bytes the entry has for it, so that it is cut somewhere before its end is reached", "x\xc3\xa4y", "^Q"};
static const char *word(void) { return words[R(sizeof(words) / sizeof(*words))]; }
static const char *keys[] = {"gamename", "modname", "mapname", "hostname", "qcstatus", "protocol", "clients", "bots", "sv_maxclients", "gameversion", "*gamedir", "map", "maxclients", "d0_blind_id", "", "game", "gamenamex"};
static int randominfo(char *out)
{
	int i, n = 0, k = R(16);
	for (i = 0; i < k; i++)
	{
		n += sprintf(out + n, "\\%s", keys[R(sizeof(keys) / sizeof(*keys))]);
		if (R(20)) n += sprintf(out + n, "\\%s", word());
	}
	if (R(4) == 0) n += sprintf(out + n, "\\gameversion\\%i\\clients\\%i\\bots\\%i\\sv_maxclients\\%i", R(3), R(20), R(4), R(20));
	return n;
}
static void randompeer(lhnetaddress_t *a)
{
	char t[64];
	if (R(30) == 0) sprintf(t, "local:%i", R(3)); else if (R(5) == 0) sprintf(t, "[2001:%x::1]:%i", R(3), 26000 + R(4)); else sprintf(t, "7.7.%i.%i:%i", R(2), R(6), 26000 + R(6));
	addr(a, t);
}
static void randommask(serverlist_mask_t *m)
{
	int i, t = R(16);
	memset(m, 0, sizeof(*m)); m->info.numbots = -1; m->active = R(6) != 0;
	for (i = 0; i < 16; i++) m->tests[i] = R(4) ? 0 : R(11);
	if (R(3) == 0) m->info.ping = R(300);
	if (R(4) == 0) m->info.maxplayers = R(20);
	if (R(4) == 0) m->info.numhumans = R(5);
	m->info.isfavorite = R(5) == 0;
	m->tests[t] = R(10);
	if (R(2)) snprintf(m->info.name, 128, "%s", word());
	if (R(4) == 0) snprintf(m->info.game, 32, "%s", word());
	if (R(6) == 0) snprintf(m->info.mod, 32, "%s", word());
	if (R(6) == 0) snprintf(m->info.map, 32, "%s", word());
	if (R(6) == 0) snprintf(m->info.qcstatus, 128, "%s", word());
	if (R(6) == 0) snprintf(m->info.cname, 128, "7.7.%i", R(2));
	if (R(8) == 0) snprintf(m->info.players, 2800, "%s", R(2) ? "Player" : "a\"");
}
// the first address of a list the C can print (otherwise it takes one from old memory, see netchan/master.rs)
static qbool goodfirst(const unsigned char *d, int n, qbool ext)
{
	if (n >= 7 && d[0] == '\\') return ((d[5] || d[6]) && memcmp(d + 1, "\377\377\377\377", 4)) || !memcmp(d + 1, "EOT\0\0\0", 6);
	if (n >= 19 && d[0] == '/' && ext) return d[17] || d[18];
	return true;
}
void net_fuzz_list(unsigned long long seed, int rounds)
{
	static unsigned char packet[70000]; static char masters[4][32] = {"8.0.0.1", "8.0.0.2:27950", "8.0.0.3:1", ""}; int i, k, n; static char fav[2048]; lhnetaddress_t peer;
	static cvar_t var;
	reset(seed);
	netconn_mempool = NULL; serverlist_cachecount = serverlist_viewcount = serverlist_querystage = 0; serverlist_consoleoutput = false;
	masterreplycount = serverquerycount = serverreplycount = 0;
	memset(cl_net_extresponse, 0, sizeof(cl_net_extresponse)); cl_net_extresponse_last = cl_net_extresponse_count = 0;
	memset(dpmasterstatus, 0, sizeof(dpmasterstatus)); memset(qwmasterstatus, 0, sizeof(qwmasterstatus));
	serverlist_sortflags = 0; serverlist_sortbyfield = 0;
	for (i = 0; i < DPMASTER_COUNT; i++) sv_masters[i].string = i < 3 ? masters[i] : masters[3];
	for (i = 0; i < QWMASTER_COUNT; i++) sv_qwmasters[i].string = i < 3 ? masters[i] : masters[3];
	ServerList_ResetMasks();
	setcvar(&net_slist_maxping, 420); setcvar(&net_slist_pause, 0); setcvar(&net_slist_debug, 0); setcvar(&gameversion, 0); setcvar(&gameversion_min, -1); setcvar(&gameversion_max, -1);
	setcvar(&net_slist_timeout, 4); setcvar(&net_slist_interval, 1); setcvar(&net_slist_maxtries, 3); setcvar(&net_slist_queriespersecond, 1000); setcvar(&net_slist_queriesperframe, 20); cl.realframetime = 0.02;
	setcvar(&developer_networking, 0);
	for (i = 0, n = 0; i < 6; i++) n += R(2) ? sprintf(fav + n, "7.7.%i.%i:%i ", R(2), R(6), 26000 + R(6)) : R(2) ? sprintf(fav + n, "[2001:%x::1]:%i ", R(3), 26000 + R(3)) : sprintf(fav + n, "%.44s ", "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB");
	var.string = fav;
	NetConn_UpdateFavorites_c(&var);
	memcpy(serverlist_dpserverquerykey, "0123456789a", 12);
	masterquerytime = host.realtime - 0.1;
	key_dest = key_menu;
	for (i = 0; i < rounds; i++)
	{
		int op = R(40);
		host.realtime += R(200) / 1000.0; host.dirtytime = R(1000); fake_dirty = host.dirtytime + R(20) / 1000.0;
		packet[0] = packet[1] = packet[2] = packet[3] = 255; n = 4;
		randompeer(&peer);
		setcvar(&net_sourceaddresscheck, 1);
		if (op < 22)
		{
			// a server's answer
			char q[53];
			const int kind = R(9);
			char *c = (char *)packet + n, *start = c;
			if (kind == 8)
			{
				// NetQuake's
				packet[0] = 0x80; packet[1] = 0; packet[4] = R(8) ? CCREP_SERVER_INFO : 0x80 + R(8); n = 5;
				n += sprintf((char *)packet + n, "addr") + 1; n += sprintf((char *)packet + n, "%s", word()) + 1; n += sprintf((char *)packet + n, "%s", word()) + 1;
				packet[n++] = R(16); packet[n++] = R(16); packet[n++] = 3;
				if (R(8) == 0) n = 5 + R(n - 4);
				packet[2] = n >> 8; packet[3] = n;
			}
			else if (kind == 7)
			{
				c += sprintf(c, "n"); c += randominfo(c);
				if (R(4)) c += sprintf(c, "\\map\\dm3\\hostname\\qw");
				if (R(8)) for (k = R(12), c += sprintf(c, "\n"); k > 0; k--) { c += sprintf(c, "%i 0 \"%s\"%s", k, word(), R(12) ? "\n" : ""); if (R(30) == 0) *c++ = 0; }
				n += c - start;
			}
			else
			{
				c += sprintf(c, kind < 5 ? "statusResponse\n" : "infoResponse\n");
				c += randominfo(c);
				if (R(12))
				{
					ServerList_BuildDPServerQuery(q, sizeof(q), host.realtime - (R(8) ? 0.001 * R(500) : R(3) - 1));
					if (R(20) == 0) q[14 + R(24)] ^= 1;
					if (R(20) == 0) q[14 + R(30)] = 0;
					L("query %s", q);
					c += sprintf(c, "\\challenge\\%s", q + 14);
					if (R(3) == 0) *c++ = " 0xg\\"[R(5)];
				}
				if (R(3) == 0) c += randominfo(c);
				if (kind < 5 && R(16))
				{
					c += sprintf(c, "\n");
					for (k = R(8) ? R(12) : R(300); k > 0; k--) { c += sprintf(c, "%i %i \"%s\"\n", R(100), R(300), word()); if (R(30) == 0) c += sprintf(c, "\\gamename\\evil\\hostname\\x"); }
				}
				n += c - start;
			}
			if (R(16) == 0) packet[4 + R(n - 4)] = R(3) ? "\\\n\0\0"[R(4)] : nexta();
			if (R(20) == 0) n = 5 + R(n - 4);
		}
		else if (op < 27)
		{
			// a master's
			const int kind = R(3); int head = n;
			char t[32];
			if (kind == 0) n += sprintf((char *)packet + n, "getserversResponse"); else if (kind == 1) n += sprintf((char *)packet + n, "getserversExtResponse"); else n += sprintf((char *)packet + n, "d\n");
			head = n;
			for (k = R(10) ? R(30) : R(300); k > 0; k--)
			{
				if (kind == 1 && R(3) == 0) { packet[n++] = '/'; packet[n++] = 0x20; packet[n++] = 1; memset(packet + n, 0, 14); packet[n + 1] = R(3); packet[n + 13] = 1; n += 14; }
				else { if (kind < 2) packet[n++] = '\\'; packet[n++] = R(40) ? 7 : 255; packet[n++] = 7; packet[n++] = R(R(10) ? 2 : 256); packet[n++] = R(R(10) ? 6 : 256); }
				packet[n++] = 101; packet[n++] = 144 + R(6);
				if (R(20) == 0) packet[n - 1] = packet[n - 2] = 0;
				if (R(40) == 0) memset(packet + n - 6, 255, 4);
			}
			if (R(2)) { memcpy(packet + n, "\\EOT\0\0\0", 7); n += 7; }
			if (kind < 2 && head < n && R(20) == 0) packet[head + R(n - head)] = nexta();
			if (R(20) == 0) n = head + R(n - head + 1);
			if (n > head && kind < 2 && !goodfirst(packet + head, n - head, kind == 1)) continue;
			sprintf(t, "8.0.0.%i:%i", 1 + R(3), R(2) ? 27950 : R(2) ? 27000 : 1);
			addr(&peer, t);
			// an unknown master is only looked at with the check on: the C writes behind its arrays otherwise
		}
		else if (op == 27) { n = 4 + sprintf((char *)packet + 4, "%s", R(2) ? "extResponse abc" : R(2) ? "ping" : "ack") ; }
		else if (op == 28) { n = 5 + R(60); for (k = 4; k < n; k++) packet[k] = nexta(); }
		else if (op == 29) { serverlist_sortbyfield = R(17); serverlist_sortflags = R(8); n = 0; }
		else if (op < 32) { randommask(R(2) ? &serverlist_andmasks[R(3)] : &serverlist_ormasks[R(3)]); n = 0; if (R(3)) ServerList_RebuildViewList(NULL); }
		else if (op == 32) { ServerList_ResetMasks(); n = 0; ServerList_RebuildViewList(NULL); }
		else if (op == 33) { setcvar(&net_slist_pause, R(4) == 0); setcvar(&net_slist_debug, R(3) == 0); setcvar(&developer_networking, R(4) == 0); serverlist_consoleoutput = R(3) == 0; n = 0; }
		else if (op == 34) { setcvar(&gameversion, R(3)); setcvar(&gameversion_min, R(3) - 1); setcvar(&gameversion_max, R(4) - 1); n = 0; if (R(2)) ServerList_RebuildViewList(NULL); }
		else if (op == 35 && R(3) == 0) { ServerList_QueryList(R(4) == 0, R(2), R(2), R(4) == 0); memcpy(serverlist_dpserverquerykey, "0123456789a", 12); n = 0; }
		else if (op == 36) { setcvar(&net_slist_maxping, R(3) ? 420 : R(2) ? 1e10 : R(100)); n = 0; }
		else { for (k = R(5); k >= 0; k--) { NetConn_QueryQueueFrame(); host.realtime += 0.02; } n = 0; }
		if (n) { logdata("packet", packet, n); k = FRAME(NetConn_ClientParsePacket(&sockets[0], packet, n, &peer)); L("= %i", k); }
		loglist();
	}
}

// ---- driver: the server's answers

static client_t clients[256];
static void server_setup(void)
{
	static prvm_edict_t edicts[257]; static float fields[257][4], globals[4]; int i; prvm_prog_t *prog = SVVM_prog;
	memset(clients, 0, sizeof(clients));
	sv.active = true; svs.clients = clients; svs.maxclients = 1 + R(R(3) ? 16 : 200); prog->edicts = edicts; prog->max_edicts = prog->limit_edicts = prog->num_edicts = 257; prog->globals.fp = globals; prog->fieldoffsets.clientstatus = 1; prog->globaloffsets.worldstatus = 1;
	((int *)globals)[1] = R(8);
	for (i = 0; i < 257; i++) { edicts[i].fields.fp = fields[i]; ((int *)fields[i])[1] = R(3) ? 0 : R(8); }
	for (i = 0; i < svs.maxclients; i++)
	{
		client_t *c = &clients[i];
		c->active = R(4) != 0; c->frags = R(6) ? R(100) - 20 : -666; c->colors = (int[]){0x44, 0xdd, 0xcc, 0x99, 0, 7}[R(6)]; c->ping = R(5) ? R(1000) / 1000.0f : R(2) ? 1e30f : -1;
		if (R(6) == 0) c->ping = NAN;
		snprintf(c->name, sizeof(c->name), "%s", word());
	}
	for (i = 0; i < 2; i++) { netconn_t *c = conns[i]; memset(c, 0, sizeof(*c)); c->mysocket = &sockets[0]; c->message.data = c->messagedata; c->message.maxsize = sizeof(c->messagedata); addr(&c->peeraddress, i ? "7.7.0.1:26001" : "[2001:1::1]:26002"); }
	clients[0].netconnection = conns[0]; if (svs.maxclients > 1) clients[1].netconnection = conns[1];
	hostname.string = word(); snprintf(sv.worldbasename, sizeof(sv.worldbasename), "%s", word()); sv_public_rejectreason.string = "closing";
	setcvar(&sv_public, R(5) - 3); setcvar(&rcon_secure_maxdiff, 5); setcvar(&net_getstatusfloodblockingtimeout, 1); setcvar(&net_challengefloodblockingtimeout, 0.5); setcvar(&net_connectfloodblockingtimeout, 5); setcvar(&net_connecttimeout, 15);
	gamemode = R(2) ? GAME_XONOTIC : GAME_NORMAL; setcvar(&teamplay, R(2)); sv.protocol = R(2) ? PROTOCOL_DARKPLACES7 : R(2) ? PROTOCOL_QUAKE : PROTOCOL_QUAKEWORLD;
	setcvar(&crypto_aeslevel, 0);
}
void net_fuzz_server(unsigned long long seed, int rounds)
{
	static unsigned char packet[70000]; int i, k, n; lhnetaddress_t peer;
	static char status[2800];
	static const char *lists[] = {"", "secret", "u1:p1 u2:p2 plain", " lead:x  y ", "one:two:three four", "secret ", "a_long_password_that_is_longer_than_the_sixty_four_bytes_of_an_md4_block:yes_it_is"};
	static const char *pass[] = {"", "secret", "u1:p1", "u2:p2", "plain", "lead:x", "y", "one:two:three", "four", "p1", "a_long_password_that_is_longer_than_the_sixty_four_bytes_of_an_md4_block:yes_it_is"};
	static const char *commands[] = {"status", "say hello there", "say \"quoted text\"", "map x", "kick # 1", "status;quit", "sv_x 1", "sv_x", "restart now", "a\tb", "", " status", "statusx"};
	static const char *allowed[] = {"", "status say", "\"map *\" sv_? \"restart now\" // rest", "\"kick # *\" \"\" status", "* say", "sv_*"};
	reset(seed);
	server_setup();
	for (i = 0; i < rounds; i++)
	{
		const int op = R(16); char *c; const char *password = pass[R(sizeof(pass) / sizeof(*pass))];
		host.realtime += R(400) / 1000.0; fake_time += R(3);
		rcon_password.string = lists[R(sizeof(lists) / sizeof(*lists))]; rcon_restricted_password.string = lists[R(sizeof(lists) / sizeof(*lists))]; rcon_restricted_commands.string = allowed[R(sizeof(allowed) / sizeof(*allowed))];
		setcvar(&rcon_secure, R(3)); setcvar(&developer_extra, R(10) == 0);
		randompeer(&peer);
		packet[0] = packet[1] = packet[2] = packet[3] = 255; c = (char *)packet + 4;
		if (op < 2) c += sprintf(c, "%s%s%s", op ? "getinfo" : "getstatus", R(3) ? " " : "", R(2) ? word() : "");
		else if (op < 4) c += sprintf(c, "getchallenge");
		else if (op < 6)
		{
			c += sprintf(c, "rcon %s%s", password, R(8) ? " " : "");
			for (k = R(4); k >= 0; k--) c += sprintf(c, "%s", commands[R(sizeof(commands) / sizeof(*commands))]) + (k > 0);
		}
		else if (op < 12)
		{
			const qbool bytime = op < 8; char *hash, *text;
			c += sprintf(c, bytime ? "srcon HMAC-MD4 TIME " : "srcon HMAC-MD4 CHALLENGE ");
			hash = c; c += 16; *c++ = ' '; text = c;
			if (bytime) c += sprintf(c, R(6) ? "%li.123" : R(2) ? "0x%lx" : "0%lo", fake_time + R(14) - 7);
			else { for (k = 0; k < MAX_CHALLENGES - 1; k++) if (challenges[k].time > 0 && R(2)) break; c += sprintf(c, "%.11s", challenges[k].time > 0 ? challenges[k].string : "01234567890"); if (challenges[k].time > 0 && R(6)) peer = challenges[k].address; }
			if (R(20)) *c++ = ' ';
			for (k = R(4); k >= 0; k--) c += sprintf(c, "%s", commands[R(sizeof(commands) / sizeof(*commands))]) + (k > 0);
			if (R(12) == 0) c = text + R(c - text + 1);
			HMAC_MDFOUR_16BYTES((unsigned char *)hash, (unsigned char *)text, c - text, (const unsigned char *)password, (int)strlen(password));
			if (R(10) == 0) hash[R(16)] ^= 1;
		}
		else if (op == 12) { c += sprintf(c, "connect\\protocol\\darkplaces 3\\protocols\\DP7\\challenge\\%s", challenges[R(4)].string); }
		else if (op == 13)
		{
			// NetQuake's requests
			packet[0] = 0x80; packet[1] = 0; packet[4] = 1 + R(5); c = (char *)packet + 5;
			if (packet[4] == CCREQ_RCON) { c += sprintf(c, "%s", password) + 1; c += sprintf(c, "%s", commands[R(sizeof(commands) / sizeof(*commands))]) + 1; }
			else if (packet[4] == CCREQ_PLAYER_INFO) *c++ = R(10); else { c += sprintf(c, "QUAKE") + 1; *c++ = 3; }
			packet[2] = 0; packet[3] = c - (char *)packet;
		}
		else if (op == 14) { n = R(40); for (k = 0; k < n; k++) *c++ = nexta(); }
		else
		{
			// game data
			n = 8 + R(100); if (R(2)) peer = conns[R(2)]->peeraddress;
			StoreBigLong(packet, NETFLAG_UNRELIABLE | n); StoreBigLong(packet + 4, i); c = (char *)packet + n;
			for (k = 8; k < n; k++) packet[k] = k;
		}
		n = c - (char *)packet;
		logdata("packet", packet, n);
		k = FRAME(NetConn_ServerParsePacket(&sockets[0], packet, n, &peer)); L("= %i", k);
		L("challenges %016llx flood %016llx %016llx token %u %s sv %i", hashof(challenges, sizeof(challenges)), hashof(sv.connectfloodaddresses, sizeof(sv.connectfloodaddresses)), hashof(sv.getstatusfloodaddresses, sizeof(sv.getstatusfloodaddresses)), com_token_len, com_token, sv_message.cursize);
		if (R(8) == 0) { NetConn_ClearFlood(&peer, sv.getstatusfloodaddresses, MAX_GETSTATUSFLOODADDRESSES); L("cleared %016llx", hashof(sv.getstatusfloodaddresses, sizeof(sv.getstatusfloodaddresses))); }
		// every buffer size around the point where the players don't fit
		{
			const size_t size = R(3) ? 1 + R(2800) : 2800; qbool r;
			memset(status, 0xa5, sizeof(status));
			r = NetConn_BuildStatusResponse(R(2) ? word() : NULL, status, size, R(4) != 0);
			L("status %i %i", (int)size, r);
			logdata("text", status, r ? strlen(status) : 0);
			if (loglen > sizeof(logbuf) / 2) break;
		}
	}
}

// ---- driver: addresses and hashes

void net_fuzz_address(unsigned long long seed, int rounds)
{
	static const char *pieces[] = {".", ".", ".", ":", ":", "[", "]", "1", "255", "256", "0", "-1", "+7", " ", "local", "localhost", "4294967297", "99999999999999999999", "-99999999999999999999", "a", "ffff", "::1", "26000", "\t2", "x", "[::1]:5", "10.0.0.1", "a.very.long.name.that.does.not.fit.into.the.one.hundred.and.twenty-eight.bytes.of.a.name.because.somebody.wanted.to.see.what.happens.then.example"};
	char s[2048], out[128]; int i, k, n; lhnetaddress_t a[2];
	reset(seed);
	memset(a, 0x33, sizeof(a));
	for (i = 0; i < rounds; i++)
	{
		n = 0; s[0] = 0;
		for (k = R(9); k > 0; k--) n += sprintf(s + n, "%s", pieces[R(sizeof(pieces) / sizeof(*pieces))]);
		host.realtime += R(100) ? 1 : 50000;
		k = R(2);
		if (R(4) == 0) n = LHNETADDRESS_FromPort(&a[k], R(5), R(3) ? R(70000) : -(int)nexta());
		else if (R(6) == 0) n = LHNETADDRESS_SetPort(&a[k], nexta() >> R(31));
		else n = LHNETADDRESS_FromString(&a[k], s, R(3) ? 26000 : -(int)nexta() >> R(31));
		L("%s = %i", s, n);
		logdata("address", &a[k], sizeof(a[k]));
		if (R(3) == 0) a[!k] = a[k];
		L("compare %i %i", LHNETADDRESS_Compare(&a[0], &a[1]), NetConn_PreventFlood(&a[0], sv.connectfloodaddresses, 1 + R(MAX_CONNECTFLOODADDRESSES), R(5), R(2)));
		logdata("floods", sv.connectfloodaddresses, sizeof(sv.connectfloodaddresses));
		memset(out, 0xa5, sizeof(out));
		n = LHNETADDRESS_ToString(&a[k], out, R(3) ? 128 : R(129), R(2));
		L("text %i", n);
		logdata("out", out, sizeof(out));
	}
}
void net_fuzz_hash(unsigned long long seed, int rounds)
{
	static unsigned char data[10000]; unsigned char out[17]; int i, n, k;
	reset(seed);
	for (i = 0; i < 10000; i++) data[i] = nexta();
	for (i = 0; i < rounds; i++)
	{
		n = R(3) ? R(200) : R(9000); k = R(200); memset(out, 7, 17);
		mdfour(out, data + R(9), n); logdata("md4", out, 17);
		HMAC_MDFOUR_16BYTES(out, data + R(9), n, data + R(500), k); logdata("hmac", out, 17);
		L("%u", Com_BlockChecksum(data + 3, n));
	}
}

// ---- for the benchmarks

void net_bench_hash(unsigned char *out, const unsigned char *in, int n) { mdfour(out, in, n); }
void net_bench_hmac(unsigned char *out, const unsigned char *in, int n) { HMAC_MDFOUR_16BYTES(out, in, n, (const unsigned char *)"0123456789a", 12); }
int net_bench_address(lhnetaddress_t *a, const char *s) { char t[128]; return LHNETADDRESS_FromString(a, s, 26000) + LHNETADDRESS_ToString(a, t, sizeof(t), true); }
void net_bench_list_setup(int servers)
{
	int i; char t[64];
	reset(1);
	quiet = 1;
	serverlist_cachecount = serverlist_viewcount = 0; ServerList_ResetMasks(); serverlist_sortbyfield = SLIF_PING; serverlist_sortflags = 0; nFavorites = nFavorites_idfp = 0;
	setcvar(&net_slist_pause, 0); setcvar(&net_slist_debug, 0); setcvar(&gameversion, 0); setcvar(&gameversion_min, -1); setcvar(&gameversion_max, -1);
	for (i = 0; i < servers; i++)
	{
		sprintf(t, "%i.%i.7.1:26000", 1 + i % 200, i / 200);
		NetConn_ClientParsePacket_ServerList_PrepareQuery(PROTOCOL_DARKPLACES7, t, false);
		serverlist_cache[i].info.ping = 1 + i * 7919 % 400; snprintf(serverlist_cache[i].info.name, 128, "^1Server ^7number %i", i); memcpy(serverlist_cache[i].info.game, "Xonotic", 8);
	}
	serverlist_ormasks[0].active = true; memcpy(serverlist_ormasks[0].info.name, "number", 7); serverlist_ormasks[0].tests[SLIF_NAME] = SLMO_CONTAINS;
}
// the same servers from another master: all known
void net_bench_known(int servers)
{
	int i; char t[64];
	for (i = 0; i < servers; i++) { sprintf(t, "%i.%i.7.1:26000", 1 + i % 200, i / 200); NetConn_ClientParsePacket_ServerList_PrepareQuery(PROTOCOL_DARKPLACES7, t, false); }
}
unsigned net_bench_rebuild(void) { ServerList_RebuildViewList(NULL); return serverlist_viewcount; }
void net_bench_channel_setup(void)
{
	int w;
	reset(1);
	for (w = 0; w < 2; w++) { netconn_t *c = conns[w]; memset(c, 0, sizeof(*c)); c->mysocket = &sockets[w]; c->message.data = c->messagedata; c->message.maxsize = sizeof(c->messagedata); addr(&c->peeraddress, "1.2.3.4:5"); }
	quiet = 1; cls.netcon = conns[0]; setcvar(&cl_rate, 50000); setcvar(&cl_rate_burstsize, 1024);
}
void net_bench_channel(int packets, int size)
{
	static unsigned char data[1500]; sizebuf_t m; int i;
	memset(&m, 0, sizeof(m)); m.data = data; m.maxsize = 1500; m.cursize = size;
	for (i = 0; i < packets; i++)
	{
		NetConn_CanSend(conns[0]);
		if (i % 4 == 0) { memset(conns[0]->message.data, 1, 50); conns[0]->message.cursize = 50; }
		NetConn_SendUnreliableMessage(conns[0], &m, PROTOCOL_DARKPLACES7, 50000, 1024, false);
		NetConn_ReceivedMessage(conns[1], lastwrite, lastwritelen, PROTOCOL_DARKPLACES7, 300);
		conns[0]->sendMessageLength = 0;
	}
}
