// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// Behind lhnet.c, hmac.c and crypto.c: an engine that only logs, libraries that do no cryptography but log what they are
// given, and drivers for tests/net_diff.rs. See difftest/crypto.rs.

#undef snprintf
#undef vsnprintf
#undef sprintf
#undef strcpy
#undef strcat
#undef strncpy

// ---- the log

static char logbuf[1 << 25];
static size_t loglen;
static int quiet;
size_t crypt_log_take(const char **p) { size_t n = loglen; *p = logbuf; loglen = 0; return n; }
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
	putlog(b, n < (int)sizeof(b) ? n : (int)sizeof(b) - 1);
}
static void L(const char *f, ...) { va_list a; va_start(a, f); vlog(f, a); va_end(a); putlog("\n", 1); }
static unsigned long long hashof(const void *p, size_t n)
{
	const unsigned char *b = p; unsigned long long h = 1469598103934665603ULL;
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

// ---- the engine

client_static_t cls; server_t sv; server_static_t svs; host_static_t host; mempool_t *tempmempool, *zonemempool;
cvar_t sessionid = {0, "sessionid", ""}, net_fakelag, net_sourceaddresscheck, developer_networking, sv_public;
char fs_userdir[MAX_OSPATH], fs_basedir[MAX_OSPATH]; challenge_t challenges[MAX_CHALLENGES];
long fake_time; static double fake_dirty; static int allocated, ids, failures;
// (the port has the warnings of dp_strlcpy from another engine, netxrs_, as it shares the text functions)
void Con_Printf(const char *f, ...) { va_list a; if (strstr(f, ": src string unterminated")) return; putlog("P:", 2); va_start(a, f); vlog(f, a); va_end(a); }
void Con_DPrintf(const char *f, ...) { va_list a; putlog("D:", 2); va_start(a, f); vlog(f, a); va_end(a); }
void Con_Print(const char *m) { Con_Printf("%s", m); }
void Sys_Print(const char *m, size_t n) {}
double Sys_DirtyTime(void) { L("dirtytime"); fake_dirty += (nextb() % 100 - 5) / 10000.0; return fake_dirty; }
void Com_HexDumpToConsole(const unsigned char *d, int n) { logdata("hexdump", d, n); }
void *_Mem_Alloc(mempool_t *pool, void *old, size_t size, size_t align, const char *file, int line) { return calloc(1, size); }
void _Mem_Free(void *d, const char *f, int l) { free(d); }
mempool_t *_Mem_AllocPool(const char *n, unsigned f, mempool_t *p, const char *fn, int l) { return NULL; }
void _Mem_FreePool(mempool_t **p, const char *f, int l) {}
void *_Thread_CreateMutex(const char *f, int l) { return NULL; }
void _Thread_DestroyMutex(void *m, const char *f, int l) {}
qbool Thread_HasThreads(void) { return false; }
int _Thread_LockMutex(void *m, const char *f, int l) { return 0; }
int _Thread_UnlockMutex(void *m, const char *f, int l) { return 0; }
void Host_LockSession(void) {}
void Cvar_RegisterVariable(cvar_t *v) {}
void Cmd_AddCommand(unsigned f, const char *n, xcommand_t x, const char *d) {}
qfile_t *FS_SysOpen(const char *p, const char *m, qbool n) { return NULL; }
fs_offset_t FS_Read(qfile_t *f, void *b, size_t n) { return 0; }
fs_offset_t FS_Write(qfile_t *f, const void *b, size_t n) { return 0; }
int FS_Printf(qfile_t *f, const char *s, ...) { return 0; }
int FS_Close(qfile_t *f) { return 0; }
void FS_CreatePath(char *p) {}
qbool Curl_Begin_ToMemory(const char *u, double m, unsigned char *b, size_t n, curl_callback_t c, void *d) { return false; }
void mdfour(unsigned char *out, const unsigned char *in, int n) { abort(); }

// ---- the libraries. What they write is random, and as long as it likes in the room there is

struct d0_blind_id_s { int number; };
static d0_blind_id_t keys[MAX_PUBKEYS];
static const char *fingerprints[] = {"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=", "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAB=", "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG=", "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFH=", "Zyxwvutsrqponmlkjihgfedcba9876543210zyxwvut=", "0123456789abcdefghijklmnopqrstuvwxyzABCDEFG="};
static int works(void) { return !failures || nextb() % 25; }
static d0_blind_id_t *fake_new(void) { L("d0 new"); if (!works()) return NULL; ids++; return calloc(1, sizeof(d0_blind_id_t)); }
static void fake_free(d0_blind_id_t *a) { L("d0 free %i", a->number); ids--; free(a); }
static int fake_copy(d0_blind_id_t *a, const d0_blind_id_t *b) { if (!b) return 0; L("d0 copy %i", b->number); a->number = b->number; return works(); }
static int produce(char *out, size_t *n)
{
	size_t i, room = *n;
	L("room %zu", room);
	if (!room || !works()) { if (nextb() % 2 && room > 40) *n = 20 + nextb() % 20; return 0; }
	i = 1 + nextb() % (nextb() % 10 ? 60 : 3000); *n = i < room ? i : room;
	for (i = 0; i < *n; i++) out[i] = nextb();
	return 1;
}
static int fake_start(d0_blind_id_t *c, int first, int mod, const char *m, size_t l, char *out, size_t *n) { L("d0 start %i %i %i %.*s", c->number, first, mod, (int)l, m); return produce(out, n); }
static int fake_challenge(d0_blind_id_t *c, int first, int mod, const char *in, size_t l, char *out, size_t *n, int *st) { L("d0 challenge %i %i %i %i", c->number, first, mod, in != NULL); logdata("in", in, l); *st = nextb() % 2; return produce(out, n); }
static int fake_response(d0_blind_id_t *c, const char *in, size_t l, char *out, size_t *n) { L("d0 response %i", c->number); logdata("in", in, l); return produce(out, n); }
static int fake_verify(d0_blind_id_t *c, const char *in, size_t l, char *m, size_t *n, int *st) { L("d0 verify %i room %zu", c->number, *n); logdata("in", in, l); memcpy(m, "XONOTIC", 8); *n = 8; *st = nextb() % 5 ? 4 : 0; return works(); }
static int fake_fingerprint(const d0_blind_id_t *c, char *out, size_t *n) { L("d0 fingerprint %i room %zu", c->number, *n); if (!works()) return 0; memcpy(out, fingerprints[nextb() % 5 ? 2 : nextb() % 6], 44); *n = 44; return 1; }
static int fake_sessionkey(const d0_blind_id_t *c, char *out, size_t *n) { int i; L("d0 sessionkey %i room %zu", c->number, *n); if (!works()) return 0; for (i = 0; i < 16; i++) out[i] = nextb(); *n = 16; return 1; }
static int control_like; // hashes that look like the start of a control packet
static void fake_sha256(char *out, const char *in, size_t n)
{
	static size_t inner; unsigned long long h = hashof(in, n); int i;
	for (i = 0; i < 32; i++) { out[i] = h >> 56; h = h * 6364136223846793005ULL + 1442695040888963407ULL; }
	if (n != 96) inner = n - 64 + 16;
	else if (control_like && (h >> 40) % 3 == 0) memset(out, 255, 4);
	else if (control_like && (h >> 40) % 3 == 1) { out[0] = (char)0x80; out[1] = inner >> 16; out[2] = inner >> 8; out[3] = inner; }
}
static int fake_setup(unsigned long *rk, const unsigned char *key, int bits) { int i; for (i = 0; i < 44; i++) rk[i] = key[i % 16] * 77 + i; return bits / 32 + 6; }
static void fake_encrypt(const unsigned long *rk, int rounds, const unsigned char p[16], unsigned char c[16])
{
	unsigned char t[16]; int i;
	for (i = 0; i < 16; i++) t[i] = (unsigned char)(p[i] + rk[i + 20 + rounds % 3]);
	for (i = 0; i < 16; i++) c[i] = t[(i + 5) % 16];
}
static void fake_decrypt(const unsigned long *rk, int rounds, const unsigned char c[16], unsigned char p[16])
{
	unsigned char t[16]; int i;
	for (i = 0; i < 16; i++) t[(i + 5) % 16] = c[i];
	for (i = 0; i < 16; i++) p[i] = (unsigned char)(t[i] - rk[i + 20 + rounds % 3]);
}
static int one(void) { return 1; }
static void nothing(void) {}
qbool Sys_LoadDependency(const char **names, dllhandle_t *handle, const dllfunction_t *functions) { return false; }
void Sys_FreeLibrary(dllhandle_t *handle) { *handle = NULL; }

static void setcvar(cvar_t *v, float f) { static char s[64][16]; static int n; v->value = f; v->integer = (int)f; v->string = s[n++ % 64]; sprintf((char *)v->string, "%g", f); }
static void addr(lhnetaddress_t *a, const char *s) { if (!LHNETADDRESS_FromString(a, s, 26000)) { fprintf(stderr, "address %s\n", s); abort(); } }

static void randomkeys(void)
{
	int i;
	for (i = 0; i < MAX_PUBKEYS; i++)
	{
		pubkeys[i] = R(3) ? NULL : &keys[i];
		memset(pubkeys_fp64[i], 0, sizeof(pubkeys_fp64[i])); memset(pubkeys_priv_fp64[i], 0, sizeof(pubkeys_priv_fp64[i]));
		pubkeys_havepriv[i] = pubkeys_havesig[i] = false;
		if (!pubkeys[i]) continue;
		memcpy(pubkeys_fp64[i], fingerprints[R(4)], 44);
		if (R(2)) { pubkeys_havepriv[i] = true; pubkeys_havesig[i] = R(2); memcpy(pubkeys_priv_fp64[i], fingerprints[R(6)], 44); }
	}
	Crypto_BuildIdString();
	Crypto_BuildChallengeAppend();
}
static void reset(unsigned long long seed)
{
	int i;
	quiet = 0; loglen = 0;
	// the start is what both had at the first start
	if (d0_blind_id_dll) { Crypto_ClearHostKeys(); for (i = 0; i < MAX_PUBKEYS; i++) pubkeys[i] = NULL; Crypto_Shutdown(); if (ids) { fprintf(stderr, "%i ids left\n", ids); abort(); } }
	loglen = 0;
	rnga = seed * 2 + 1; rngb = seed * 4 + 3; failures = R(2); control_like = R(2);
	memset(&cls, 0, sizeof(cls)); memset(&sv, 0, sizeof(sv)); memset(&svs, 0, sizeof(svs)); memset(challenges, 0, sizeof(challenges));
	host.realtime = 1000; fake_time = 5000; fake_dirty = 0;
	d0_blind_id_dll = (dllhandle_t)&ids; d0_rijndael_dll = (dllhandle_t)&ids;
	qd0_blind_id_new = fake_new; qd0_blind_id_free = fake_free; qd0_blind_id_copy = fake_copy; qd0_blind_id_authenticate_with_private_id_start = fake_start;
	qd0_blind_id_authenticate_with_private_id_challenge = fake_challenge; qd0_blind_id_authenticate_with_private_id_response = fake_response; qd0_blind_id_authenticate_with_private_id_verify = fake_verify;
	qd0_blind_id_fingerprint64_public_id = fake_fingerprint; qd0_blind_id_sessionkey_public_id = fake_sessionkey; qd0_blind_id_util_sha256 = fake_sha256; qd0_blind_id_SHUTDOWN = nothing; qd0_blind_id_INITIALIZE = one;
	qd0_rijndael_setup_encrypt = fake_setup; qd0_rijndael_setup_decrypt = fake_setup; qd0_rijndael_encrypt = fake_encrypt; qd0_rijndael_decrypt = fake_decrypt;
	for (i = 0; i < MAX_PUBKEYS; i++) keys[i].number = i;
	setcvar(&crypto_aeslevel, 1); setcvar(&crypto_servercpupercent, 0); setcvar(&crypto_servercpumaxtime, 0); setcvar(&crypto_servercpudebug, 0);
	setcvar(&sv_public, 1); setcvar(&net_sourceaddresscheck, 1); setcvar(&developer_networking, 0); setcvar(&net_fakelag, 0);
	crypto_keyfp_recommended_length = 7;
	randomkeys();
}
static void logcrypto(const char *who, const crypto_t *c)
{
	if (!c) { L("%s none", who); return; }
	logdata(who, c->dhkey, 16);
	L(" client %s %s %i server %s %s %i auth %i aes %i data %i", c->client_idfp, c->client_keyfp, c->client_issigned, c->server_idfp, c->server_keyfp, c->server_issigned, c->authenticated, c->use_aes, c->data != NULL);
}

// ---- driver: a client and a server that find each other, with some that lie or are cut off

static const char *peers[] = {"9.0.0.1:26000", "9.0.0.1:26001", "9.0.0.2:26000", "[local]"};
static const char *word(void)
{
	static char t[3000]; int n = R(6) ? R(30) : R(2900), i;
	for (i = 0; i < n; i++) t[i] = R(8) ? 'a' + R(26) : "\\\" @~\n1"[R(7)];
	t[n] = 0;
	return t;
}
// a server's keys as in its info replies
static const char *keystring(void)
{
	static char t[9000]; int n = sprintf(t, "%s", (const char *[]){"0", "1", "2", "3", "9", "", "x1", "-"}[R(8)]), k;
	for (k = R(5); k > 0; k--)
	{
		if (R(12) == 0) { n += sprintf(t + n, "%s", word()); continue; }
		n += sprintf(t + n, " %.*s%c%s%.*s", R(15) ? 44 : R(45), fingerprints[R(6)], R(12) ? '@' : ' ', R(3) ? "" : "~", R(15) ? 44 : R(45), fingerprints[R(5)]);
	}
	if (R(30) == 0) t[R(n + 1)] = 0;
	return t;
}
static unsigned char in[70100], out[70100]; // with a guard in front of out
#define OUT (out + 16)
static int damage(int n)
{
	int k;
	if (R(12) == 0 && n > 1) n = 1 + R(n);
	if (R(12) == 0) for (k = 1 + R(3); k > 0; k--) if (n) in[R(n)] = R(2) ? nexta() : "\0\n\\d5"[R(6)];
	if (R(40) == 0) { for (k = 0; k < 20; k++) in[n++] = nexta(); }
	memset(in + n, 0, sizeof(in) - n);
	return n;
}
void crypt_fuzz_handshake(unsigned long long seed, int rounds)
{
	// what is on its way to the client and to the server
	static unsigned char toclient[70000], toserver[70000]; int clientlen = 0, serverlen = 0, i, k, n, r; size_t len, room; char text[128]; lhnetaddress_t from; crypto_t moved;
	reset(seed);
	for (i = 0; i < 4; i++) { addr(&challenges[i * 3].address, i == 3 ? "local" : peers[i]); challenges[i * 3].time = 1; sprintf(challenges[i * 3].string, "chall%i", i); }
	addr(&cls.connect_address, peers[0]);
	for (i = 0; i < rounds; i++)
	{
		int client;
		host.realtime += R(100) / 100.0;
		if (R(15) == 0) { setcvar(&crypto_aeslevel, R(8) ? R(4) : R(9) - 3); setcvar(&sv_public, R(5) ? 1 : -R(5)); setcvar(&net_sourceaddresscheck, R(4) != 0); d0_rijndael_dll = R(8) ? (dllhandle_t)&ids : NULL; }
		if (R(30) == 0) { setcvar(&crypto_servercpupercent, R(2) ? 10 : 0); setcvar(&crypto_servercpumaxtime, R(2) ? 0.01 : R(4) ? 0 : -1); setcvar(&crypto_servercpudebug, R(2)); }
		if (R(60) == 0) randomkeys();
		if (R(200) == 0) d0_blind_id_dll = d0_blind_id_dll && R(3) == 0 ? NULL : (dllhandle_t)&ids; else if (R(4) == 0) d0_blind_id_dll = (dllhandle_t)&ids;
		if (R(12) == 0) cls.connect_trying = !cls.connect_trying; else if (R(3) == 0) cls.connect_trying = true;
		if (R(40) == 0) addr(&cls.connect_address, R(4) ? peers[R(3)] : "local");
		if (R(40) == 0) { LHNETADDRESS_ToString(&cls.connect_address, text, sizeof(text), 1); L("clear %i", Crypto_ClearHostKey(&cls.connect_address)); }
		if (R(300) == 0) Crypto_ClearHostKeys();
		memset(in, 0, sizeof(in)); client = R(2);
		from = cls.connect_address;
		if (R(15) == 0) addr(&from, R(4) ? peers[R(3)] : "local");
		if (client)
		{
			switch (clientlen && R(4) ? 99 : R(16))
			{
			case 99: memcpy(in, toclient, n = clientlen); if (R(10)) clientlen = 0; break;
			case 0: n = sprintf((char *)in, "infoResponse\n\\x\\y\\d0_blind_id\\%s\\z\\1", keystring()); break;
			case 1: n = sprintf((char *)in, "statusResponse\n\\%s\\d0_blind_id\\%s%s\n\\d0_blind_id\\%s", word(), R(2) ? "1" : "", keystring(), keystring()); break;
			case 2: n = sprintf((char *)in, R(5) ? "accept" : "accept "); break;
			case 3: n = sprintf((char *)in, "j%s", R(2) ? "" : word()); break;
			case 4: n = 5 + R(20); in[4] = 0x80 + R(8); StoreLittleLong(in, NETFLAG_CTL | n); break;
			case 5: n = sprintf((char *)in, "d0pk\\cnt\\%s\\id\\%i%s", (const char *[]){"1", "3", "5", "2", "", "11"}[R(6)], R(40) - 5, R(2) ? "\\aes\\1" : "") + 1; if (R(5)) n += sprintf((char *)in + n, "data"); break;
			case 6: n = sprintf((char *)in, "challenge %s", word()) + R(2); break;
			case 7: n = sprintf((char *)in, "infoResponse\n%s", word()); break;
			default:
				// a real one of the server, and maybe other extensions around it
				n = sprintf((char *)in, "challenge %s", R(30) ? "chall0" : word()) + 1;
				if (R(5) == 0) { memcpy(in + n, "abcd\3\0\0\0", 8); n += 8; }
				if (R(9) == 0) { memcpy(in + n, "vlen\3\0\0\0xxxxabc", 15); n += 15; }
				if (R(15) == 0) { memcpy(in + n, "vlen\3\0\0\0d0pk", 12); StoreLittleLong(in + n + 4, R(3) ? -R(20) : (int)nexta() * 2); n += 12; }
				len = n; L("append %i", Crypto_ServerAppendToChallenge("getchallenge", 12, (char *)in, &len, R(12) ? 1400 : 50 + R(300))); n = len;
				if (R(20) == 0) randomkeys();
			}
		}
		else
		{
			switch (serverlen && R(4) ? 99 : R(5))
			{
			case 99: memcpy(in, toserver, n = serverlen); if (R(10)) serverlen = 0; break;
			case 0: n = sprintf((char *)in, "connect\\protocol\\darkplaces 3%s%s", R(6) ? "\\challenge\\" : "", R(4) ? "chall0" : word()); break;
			case 1: n = sprintf((char *)in, "getinfo x"); break;
			default:
				n = sprintf((char *)in, "d0pk\\cnt\\%s\\id\\%i\\aeslevel\\%i\\challenge\\chall%i", (const char *[]){"0", "0", "0", "2", "4", "6", "7"}[R(7)], R(40) - 5, R(6) - 1, R(6) ? 0 : R(4)) + 1;
				if (R(20) == 0) in[5] = 'x';
				n += sprintf((char *)in + n, "%s", R(2) ? "" : R(4) ? fingerprints[R(6)] : word()) + 1; n += sprintf((char *)in + n, "%s", R(2) ? "" : R(4) ? fingerprints[R(6)] : word()) + 1;
				if (R(2)) n += sprintf((char *)in + n, "more data");
			}
		}
		n = damage(n);
		if (!client && R(20) == 0) memset(&from.port, 0, 4);
		room = len = R(12) ? 65571 : 30 + R(200);
		memset(out, 0x5a, R(50) ? 5000 : sizeof(out));
		if (n < 1) n = 1;
		LHNETADDRESS_ToString(&from, text, sizeof(text), 1);
		L("%s %i trying %i from %s room %zu", client ? "client" : "server", i, cls.connect_trying, text, room); logdata("in", in, n);
		r = client ? Crypto_ClientParsePacket((char *)in, n, (char *)OUT, &len, &from, text) : Crypto_ServerParsePacket((char *)in, n, (char *)OUT, &len, &from);
		L("= %i %zu", r, len);
		if (len > room) { fprintf(stderr, "%s: result %i, %zu bytes in %zu\n", client ? "client" : "server", r, len, room); abort(); }
		if (r) logdata("out", OUT, len);
		logdata("in after", in, n);
		if (r == CRYPTO_REPLACE || (r && !client)) { if (len && len < 60000) { logdata("text", OUT, strnlen((char *)OUT, len + 1)); } }
		if (r == CRYPTO_DISCARD && len) { if (client) memcpy(toserver, OUT, serverlen = len); else memcpy(toclient, OUT, clientlen = len); }
		if (r == CRYPTO_MATCH && len) memcpy(toclient, OUT, clientlen = len);
		logcrypto("client's", &cls.crypto); logcrypto("server's", Crypto_ServerGetInstance(&from)); L("next send %a ids %i", cls.connect_nextsendtime, ids);
		if (R(25) == 0)
		{
			// connected
			crypto_t *c = R(2) ? Crypto_ServerGetInstance(&from) : &cls.crypto;
			memset(&moved, 1, sizeof(moved));
			if (c || R(2)) { L("finish %i", Crypto_FinishInstance(&moved, c)); logcrypto("moved", &moved); logcrypto("server's", Crypto_ServerGetInstance(&from)); logcrypto("client's", &cls.crypto); }
		}
		if (R(10) == 0)
		{
			int id = -7, level = -7; qbool issigned = 2; char keyfp[45], idfp[45]; memset(keyfp, 0, 45); memset(idfp, 0, 45); k = R(5) ? 45 : 1 + R(45);
			r = Crypto_RetrieveHostKey(&from, R(3) ? &id : NULL, R(3) ? keyfp : NULL, k, R(3) ? idfp : NULL, k, R(3) ? &level : NULL, R(3) ? &issigned : NULL);
			L("host key %i %i %s %s %i %i", r, id, keyfp, idfp, level, r ? issigned : 0);
		}
		if (R(50) == 0) Crypto_HostKeys_f(NULL);
		if (loglen > sizeof(logbuf) / 2) break;
	}
	d0_blind_id_dll = (dllhandle_t)&ids;
}

// ---- driver: many servers

void crypt_fuzz_hostkeys(unsigned long long seed, int rounds)
{
	int i; char t[64], idfp[45]; lhnetaddress_t a; size_t len;
	reset(seed);
	for (i = 0; i < rounds; i++)
	{
		sprintf(t, R(3) ? "1.2.%i.%i:%i" : "[::%i:%i]:%i", R(3), R(200), 26000 + R(3)); if (t[0] == '[') { memset(&a, 0, sizeof(a)); LHNETADDRESS_FromPort(&a, LHNETADDRESSTYPE_INET6, 26000 + R(3)); ((unsigned char *)&((struct sockaddr_in6 *)a.storage)->sin6_addr)[R(16)] = nexta(); } else addr(&a, t);
		if (R(300) == 0) Crypto_ClearHostKeys();
		if (R(200) == 0) randomkeys();
		if (R(6) == 0) L("clear %i", Crypto_ClearHostKey(&a));
		else if (R(3) == 0) { idfp[0] = 0; L("key %i", Crypto_RetrieveHostKey(&a, NULL, NULL, 0, idfp, sizeof(idfp), NULL, NULL)); L("%s", idfp); }
		else
		{
			memset(in, 0, 20000); len = sizeof(out) - 100;
			LHNETADDRESS_ToString(&a, t, sizeof(t), 1);
			L("= %i", Crypto_ClientParsePacket((char *)in, sprintf((char *)in, "infoResponse\n\\d0_blind_id\\%s", keystring()), (char *)OUT, &len, &a, t));
		}
	}
	Crypto_HostKeys_f(NULL);
}

// ---- driver: packets of an authenticated connection

void crypt_fuzz_packets(unsigned long long seed, int rounds)
{
	static unsigned char plain[70100], crypted[70100], back[70100]; crypto_t c; int i, k; size_t n, len, len2, room; const unsigned char *p, *q;
	reset(seed);
	memset(&c, 0, sizeof(c));
	for (i = 0; i < rounds; i++)
	{
		for (k = 0; k < 16; k++) c.dhkey[k] = nexta();
		c.authenticated = R(12) != 0; c.use_aes = R(2);
		setcvar(&developer_networking, R(8) == 0);
		n = R(4) ? R(100) : R(20) ? R(1500) : R(65000);
		for (k = 0; k < (int)n; k++) plain[k] = nexta();
		if (R(20) == 0) memset(plain, 255, 4);
		room = R(6) ? sizeof(crypted) - 1000 : n + R(40);
		memset(crypted, 0x11, n + 100); len = 12345;
		p = Crypto_EncryptPacket(&c, plain, n, crypted, &len, room);
		L("encrypted %i %zu -> %zu", p == plain ? 1 : p == crypted ? 2 : p ? 3 : 0, n, p ? len : 0);
		logdata("buffer", crypted, n + 100);
		if (!p) continue;
		memmove(in, p, len); memset(in + len, 0, 100);
		if (R(4) == 0) for (k = 1 + R(2); k > 0; k--) if (len) in[R(R(2) ? 20 : len) % len] ^= 1 << R(8);
		if (R(8) == 0) in[0] = nexta();
		if (R(20) == 0) len = R(len + 40);
		if (R(30) == 0) StoreBigLong(in, 0x80000000 + len);
		if (R(30) == 0) c.authenticated = !c.authenticated;
		if (len < 4) len = 4; // (netconn.c ignores shorter ones)
		room = R(6) ? sizeof(back) - 1000 : R(n + 40); len2 = 54321; memset(back, 0x22, n + 200);
		q = Crypto_DecryptPacket(&c, in, len, back, &len2, room);
		L("decrypted %i %zu -> %zu", !q ? 0 : q == back ? 1 : (int)(q - in) + 2, len, len2);
		if (q) logdata("plain", q, len2);
		if (q && len2 == n && !memcmp(q, plain, n)) L("same again");
		logdata("buffer", back, n + 200);
		if (loglen > sizeof(logbuf) / 2) break;
	}
}

// ---- driver: loopback sockets, and addresses without names

void crypt_fuzz_loopback(unsigned long long seed, int rounds)
{
	lhnetsocket_t *s[6] = {0}; lhnetaddress_t a, b; int i, k, n; static unsigned char data[3000];
	reset(seed);
	LHNET_Init();
	for (i = 0; i < rounds; i++)
	{
		host.realtime += R(20) / 100.0; if (R(10) == 0) fake_time += R(8) ? R(3) : R(15);
		if (R(40) == 0) setcvar(&net_fakelag, R(2) ? 0 : R(3) ? R(500) : -50);
		k = R(6);
		if (!s[k])
		{
			LHNETADDRESS_FromPort(&a, LHNETADDRESSTYPE_LOOP, R(2) ? 0 : 1 + R(4)); s[k] = LHNET_OpenSocket_Connectionless(&a);
			L("open %i: %i", LHNETADDRESS_GetPort(&a), s[k] ? LHNETADDRESS_GetPort(LHNET_AddressFromSocket(s[k])) : -1);
			continue;
		}
		switch (R(30) == 0 ? 0 : 1 + R(3))
		{
		case 0: LHNET_CloseSocket(s[k]); s[k] = NULL; break;
		case 1: case 2:
			b = s[R(6)] ? *LHNET_AddressFromSocket(s[k]) : (addr(&b, R(9) ? "local:2" : "1.2.3.4"), b); if (s[n = R(6)]) b = s[n]->address;
			n = R(10) ? R(60) : R(3000); for (int j = 0; j < n; j++) data[j] = nexta();
			L("write %i to %i: %i", n, b.port, LHNET_Write(s[k], R(50) ? data : NULL, n, R(50) ? &b : NULL));
			break;
		case 3:
			memset(&a, 0x44, sizeof(a)); memset(data, 0, sizeof(data));
			n = LHNET_Read(s[k], data, R(10) ? 3000 : R(60), &a);
			L("read %i", n); logdata("data", data, sizeof(data)); logdata("from", &a, 36);
		}
		if (R(200) == 0) { memset(s, 0, sizeof(s)); LHNET_Shutdown(); LHNET_Init(); }
	}
	LHNET_Shutdown();
}

// ---- real sockets, for addresses of this computer only

// 0: open (returns the port or -1), 1: send `n` bytes to `port`, 2: read, 3: close all
int crypt_socket(int what, int family, int port, unsigned char *data, int n)
{
	static lhnetsocket_t *s; lhnetaddress_t a; int r; const char *home = family == 6 ? "[::1]" : "127.0.0.1";
	quiet = 1;
	if (family == 6) { LHNETADDRESS_FromPort(&a, LHNETADDRESSTYPE_INET6, port); ((unsigned char *)&((struct sockaddr_in6 *)a.storage)->sin6_addr)[15] = 1; }
	else { addr(&a, home); LHNETADDRESS_SetPort(&a, port); }
	switch (what)
	{
	case 0: LHNET_Init(); s = LHNET_OpenSocket_Connectionless(&a); if (!s) return -1; return ntohs(family == 6 ? ((struct sockaddr_in6 *)s->address.storage)->sin6_port : ((struct sockaddr_in *)s->address.storage)->sin_port);
	case 1: return LHNET_Write(s, data, n, &a);
	case 2: r = LHNET_Read(s, data, n, &a); return r <= 0 ? r : a.port * 10000 + r;
	default: LHNET_Shutdown(); return 0;
	}
}

// ---- for the benchmark

static crypto_t benchcrypto;
void crypt_bench_setup(int aes) { reset(1); quiet = 1; control_like = 0; memset(&benchcrypto, 7, 16); benchcrypto.authenticated = true; benchcrypto.use_aes = aes; LHNET_Init(); }
void crypt_bench_packet(int n, int times)
{
	size_t len, len2; const void *p;
	while (times--) { p = Crypto_EncryptPacket(&benchcrypto, in, n, out, &len, sizeof(out)); if (!Crypto_DecryptPacket(&benchcrypto, p, len, in + 40000, &len2, 30000)) abort(); }
}
void crypt_bench_loopback(int n, int times)
{
	static lhnetsocket_t *s; lhnetaddress_t a;
	if (!s) { LHNETADDRESS_FromPort(&a, LHNETADDRESSTYPE_LOOP, 77); s = LHNET_OpenSocket_Connectionless(&a); }
	while (times--) { LHNET_Write(s, in, n, &s->address); if (LHNET_Read(s, out, 3000, &a) != n) abort(); }
}
