// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// Behind sv_send.c, sv_user.c and parts of sv_main.c in both reference builds (difftest/svsend.rs): the engine they
// need, clients, entities and models with random contents, and QuakeC functions that do random things. Everything random
// comes from one generator per side, so both sides do the same as long as they behave the same. All calls are logged with
// what they are given; pointers are logged as numbers that mean the same on both sides.

#include <setjmp.h>
#undef strcpy
#undef strcat
#undef snprintf

server_t sv;
server_static_t svs;
host_static_t host;
client_t *host_client;
prvm_prog_t prvm_prog_list[PRVM_PROG_MAX];
prvm_eval_t prvm_badvalue;
gamemode_t gamemode;
sizebuf_t sv_message;
char sv_readstring[MAX_INPUTLINE];
char com_token[MAX_INPUTLINE];
unsigned com_token_len;
char engineversion[128] = "test engine";
mempool_t *sv_mempool;
int crypto_keyfp_recommended_length = 3;
mempool_t *tempmempool;
cmd_state_t *cmd_serverfromclient = (cmd_state_t *)0x77;

#define CLIENTS 5
#define LIMIT 224
#define FUNCS 16
#define MODELS 14
#define GLOBALS_AT 64
#define NUMFIELDS ((int)(sizeof(((prvm_prog_t *)0)->fieldoffsets) / sizeof(int)))
#define NUMGLOBALS ((int)(sizeof(((prvm_prog_t *)0)->globaloffsets) / sizeof(int)))
#ifdef XRS_RUST
#define FORGET() xrs_svsend_forgetnames()
#else
#define FORGET()
#endif

static unsigned long long seed, randseed;
static jmp_buf errorjump;
static qbool quiet; // for the benchmark: functions do nothing, nothing is logged
static int oddness; // one in this many numbers is a strange one, 0: none
static int depth, tracemode, traces;
static model_t testmodels[MODELS];
static netconn_t conns[CLIENTS];
static unsigned char testpvs[64];

// ---------------------------------------------------------------- the generator and the log

static unsigned int rnd(unsigned int n)
{
	seed ^= seed << 13;
	seed ^= seed >> 7;
	seed ^= seed << 17;
	return (unsigned int)((seed * 0x2545F4914F6CDD1DULL) >> 33) % n;
}
static float range(float a, float b)
{
	return a + (b - a) * (rnd(1 << 20) * (1.0f / (1 << 20)));
}
static float number(float a, float b)
{
	// the NaN is that of invalid operations, so that there is only one
	static const unsigned int strange[] = {0xffc00000, 0x7f800000, 0xff800000, 0x7149f2ca, 0xf149f2ca, 0x4f32d05e, 0xcf32d05e, 0x000116c2, 0, 0x80000000, 0x471c4000, 0xc788b800, 0x3727c5ac};
	if (oddness && rnd(oddness) == 0)
	{
		float f;
		memcpy(&f, strange + rnd(sizeof(strange) / sizeof(strange[0])), 4);
		return f;
	}
	return rnd(3) ? range(a, b) : floor(range(a, b));
}
static void numbers(float *v, float a, float b) { v[0] = number(a, b);v[1] = number(a, b);v[2] = number(a, b); }

#define MAXLOG (1 << 23)
static unsigned int logged[MAXLOG];
static int numlogged;
static void put(unsigned int u) { if (!quiet && numlogged < MAXLOG) logged[numlogged++] = u; }
/// all NaNs are the same: sign and payload depend on the order of the operands, which a compiler may choose
static unsigned int nan1(unsigned int u) { return (u & 0x7fffffff) > 0x7f800000 ? 0x7fc00000 : u; }
static void putf(float f) { unsigned int u; memcpy(&u, &f, 4); put(nan1(u)); }
static void putd(double d) { unsigned int u[2]; memcpy(u, &d, 8); if (d != d) u[0] = 0, u[1] = 0x7ff80000; put(u[0]); put(u[1]); }
static void putv(const float *v) { putf(v[0]); putf(v[1]); putf(v[2]); }
static void puts1(const char *s) { if (!s) { put(0xBAD); return; } for (;*s;s++) put((unsigned char)*s); put(0); }
static void putb(const void *data, int size)
{
	const unsigned char *p = (const unsigned char *)data;
	int i;
	put(size);
	for (i = 0;i < size;i++)
		put(p[i]);
}
static qbool raw; // logs arrays instead of their hashes, to find what differs
void T(raw)(int on) { raw = on; }
static void puth(const void *data, size_t size)
{
	const unsigned int *p = (const unsigned int *)data;
	unsigned int h = 2166136261u;
	size_t i;
	for (i = 0;i < size / 4;i++)
	{
		h = (h ^ p[i]) * 16777619;
		if (raw)
			put(p[i]);
	}
	put(h);
}
static void puthf(const float *data, int num)
{
	unsigned int h = 2166136261u;
	int i;
	for (i = 0;i < num;i++)
	{
		h = (h ^ nan1(((const unsigned int *)data)[i])) * 16777619;
		if (raw)
			putf(data[i]);
	}
	put(h);
}

int rand(void) { randseed = randseed * 6364136223846793005ULL + 1442695040888963407ULL; return (int)(randseed >> 33); }

static void print(int level, const char *fmt, va_list args)
{
	char s[MAX_INPUTLINE];
	if (quiet)
		return;
	__builtin_vsnprintf(s, sizeof(s), fmt, args);
	{ char *n; while ((n = strstr(s, "-nan"))) memmove(n, n + 1, strlen(n)); }
	// the place in the source
	{ char *n; if ((n = strstr(s, "badread at "))) { char *c = strrchr(s, ':'); memmove(n + 11, c, strlen(c) + 1); if (n[12] && !strchr(n, '\n')) strcat(n, "\n"); n = strchr(n, ':'); if (level == 0) snprintf(n, 16, " line\n"); } }
	put(0xC0000000 + level);
	puts1(s);
}
void Con_Printf(const char *fmt, ...) { va_list a; va_start(a, fmt); print(0, fmt, a); va_end(a); }
void Con_DPrintf(const char *fmt, ...) { va_list a; va_start(a, fmt); print(1, fmt, a); va_end(a); }
void Con_Print(const char *msg) { put(0xC0000002); puts1(msg); }
void Con_DPrint(const char *msg) { put(0xC0000003); puts1(msg); }
void VM_Warning(prvm_prog_t *prog, const char *fmt, ...) { va_list a; va_start(a, fmt); print(4, fmt, a); va_end(a); }

void Host_Error(const char *error, ...)
{
	va_list a;
	va_start(a, error);
	print(5, error, a);
	va_end(a);
	longjmp(errorjump, 1);
}
void Sys_Error(const char *error, ...)
{
	va_list a;
	va_start(a, error);
	print(6, error, a);
	va_end(a);
	longjmp(errorjump, 1);
}
unsigned int PRVM_EDICT_NUM_ERROR(prvm_prog_t *prog, unsigned int n, const char *filename, int fileline)
{
	put(0xE0000000);
	put(n);
	longjmp(errorjump, 1);
}

// ---------------------------------------------------------------- texts

int dpvsnprintf(char *buffer, size_t buffersize, const char *format, va_list args)
{
	int r = __builtin_vsnprintf(buffer, buffersize, format, args);
	if (r < 0 || r >= (int)buffersize)
	{
		buffer[buffersize - 1] = 0;
		return -1;
	}
	return r;
}
int dpsnprintf(char *buffer, size_t buffersize, const char *format, ...)
{
	va_list a;
	int r;
	va_start(a, format);
	r = dpvsnprintf(buffer, buffersize, format, a);
	va_end(a);
	return r;
}
size_t dp__strlcpy(char *dst, const char *src, size_t dsize, const char *func, unsigned line)
{
	size_t n = strlen(src);
	if (n >= dsize)
	{
		put(0xD1000000);
		put(dsize);
		n = dsize - 1;
	}
	memmove(dst, src, n);
	dst[n] = 0;
	return n;
}
size_t dp__strlcat(char *dst, const char *src, size_t dsize, const char *func, unsigned line)
{
	size_t n = strlen(dst);
	return n + dp__strlcpy(dst + n, src, dsize - n, func, line);
}

static const char *const texts[] = {"", "", "progs/player.mdl", "models/a.md3", "models/b.md3", "*1", "*2", "*17", "weapons/w1", "weapons/w2", "weapons/v_%s.md3", "^1Red^7 one", "name", "name",
	"sound/hit.wav", "sound/a_sound_whose_name_is_longer_than_a_path_may_be_in_quake_0123456789_0123456789_0123456789_0123456789_0123456789_0123456789_0123456789.wav",
	"\xff\x80high", "TE_EXPLOSION", "EF_ROCKET", "own_effect_1", "own_effect_7", "a name that is longer than the scoreboard has room for, which must be cut off somewhere here, for sure, after 128 letters, but not at once!!!"};
#define TEXTS ((int)(sizeof(texts) / sizeof(texts[0])))
static char temptext[MAX_INPUTLINE];
static char initcmd[64];

static char *clienttext(client_t *c, int kind) { return kind == 0 ? c->name : kind == 1 ? c->playermodel : c->playerskin; }
const char *PRVM_GetString(prvm_prog_t *prog, int num)
{
	if (num >= 0 && num < TEXTS)
		return texts[num];
	if (num >= 1000 && num < 1000 + CLIENTS * 3)
		return clienttext(svs.clients + (num - 1000) / 3, (num - 1000) % 3);
	if (num == 9000)
		return temptext;
	if (num == 9001)
		return initcmd;
	return "";
}
int PRVM_SetEngineString(prvm_prog_t *prog, const char *s)
{
	int i;
	for (i = 0;i < CLIENTS * 3;i++)
		if (s == clienttext(svs.clients + i / 3, i % 3))
			return 1000 + i;
	put(0xD1000001);
	return 0;
}
int PRVM_SetTempString(prvm_prog_t *prog, const char *s, size_t slen)
{
	put(0xD1000002);
	putb(s, (int)slen);
	memcpy(temptext, s, min(slen + 1, sizeof(temptext)));
	prog->tempstringsbuf.cursize += (int)slen + 1;
	return 9000;
}

// ---------------------------------------------------------------- memory and files

void *_Mem_Alloc(mempool_t *pool, void *data, size_t size, size_t alignment, const char *filename, int fileline)
{
	void *p;
	put(0xD2000000);
	put(size);
	if (size <= 0)
		return NULL;
	p = (malloc)(size);
	memset(p, 0xAB, size);
	return p;
}
void _Mem_Free(void *data, const char *filename, int fileline) { put(0xD2000001); put(data != NULL); (free)(data); }

struct qfile_s
{
	int size, pos, id;
};
static struct qfile_s files[32];
static int numfiles;
static qfile_t *newfile(int size)
{
	qfile_t *f = files + (numfiles++ & 31);
	f->size = size;
	f->pos = 0;
	f->id = numfiles;
	return f;
}
static void putfile(unsigned int what, qfile_t *f) { put(0xD3000000 + what); put(f->id); put(f->pos); }
fs_offset_t FS_Read(qfile_t *f, void *buffer, size_t size)
{
	int i, n = min((int)size, f->size - f->pos);
	putfile(0, f);
	put(size);
	for (i = 0;i < n;i++)
		((unsigned char *)buffer)[i] = (f->pos + i) * 37 + f->id;
	f->pos += max(n, 0);
	return max(n, 0);
}
fs_offset_t FS_Write(qfile_t *f, const void *data, size_t size) { putfile(1, f); putb(data, (int)size); f->pos += size; return size; }
int FS_Printf(qfile_t *f, const char *format, ...) { va_list a; putfile(2, f); va_start(a, format); print(7, format, a); va_end(a); return 0; }
int FS_Seek(qfile_t *f, fs_offset_t offset, int whence) { putfile(3, f); put(offset); put(whence); f->pos = bound(0, (int)offset, f->size); return 0; }
fs_offset_t FS_Tell(qfile_t *f) { return f->pos; }
fs_offset_t FS_FileSize(qfile_t *f) { return f->size; }
int FS_Close(qfile_t *f) { putfile(4, f); return 0; }
void FS_RemoveOnClose(qfile_t *f) { putfile(5, f); }
qfile_t *FS_OpenRealFile(const char *filepath, const char *mode, qbool quiet) { put(0xD3000006); puts1(filepath); puts1(mode); return rnd(5) ? newfile(0) : NULL; }
void FS_DefaultExtension(char *path, const char *extension, size_t size) { put(0xD3000007); if (!strstr(path, extension)) dp__strlcat(path, extension, size, "", 0); }
unsigned char *FS_LoadFile(const char *path, mempool_t *pool, qbool quiet, fs_offset_t *filesizepointer)
{
	static const char *const lines[] = {"effect own_effect_%i\n", "effect own_effect_%i\r\n", "count 7 // effect %i\n", "effect\n", "effect a b %i\n", "\n", "effect \"with spaces %i\"\n", "effect TE_GUNSHOT\n",
		"trailspacing 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 %i\n", "/* effect hidden%i */\n", "effect a_name_that_is_much_too_long_for_the_table_0123456789_0123456789_0123456789_0123456789_0123456789_0123456789_0123456789_%i\n"};
	char *text;
	int i, n, at = 0;
	put(0xD3000008);
	puts1(path);
	if (rnd(4) == 0)
		return NULL;
	n = rnd(12) ? rnd(40) : 9000;
	text = (char *)(malloc)(n * 200 + 1);
	for (i = 0;i < n;i++)
		at += snprintf(text + at, 200, n > 100 ? lines[0] : lines[rnd(3) ? 0 : rnd(11)], n > 100 ? i : (int)rnd(30));
	if (at && rnd(2))
		at--; // no newline at the end
	text[at] = 0;
	*filesizepointer = at;
	return (unsigned char *)text;
}
size_t Sys_TimeString(char *buf, size_t bufsize, const char *timeformat) { puts1(timeformat); return dpsnprintf(buf, bufsize, "time"); }
unsigned short CRC_Block(const unsigned char *data, size_t size)
{
	unsigned short crc = 0xffff;
	size_t i;
	int b;
	for (i = 0;i < size;i++)
		for (crc ^= data[i] << 8, b = 0;b < 8;b++)
			crc = crc & 0x8000 ? (crc << 1) ^ 0x1021 : crc << 1;
	return crc;
}

// ---------------------------------------------------------------- network

qbool NetConn_CanSend(netconn_t *conn) { put(0xD4000000); put(conn - conns); return quiet || rnd(8) != 0; }
int NetConn_SendUnreliableMessage(netconn_t *conn, sizebuf_t *data, protocolversion_t protocol, int rate, int burstsize, qbool suppressreliables)
{
	put(0xD4000001);
	put(conn - conns); put(protocol); put(rate); put(burstsize); put(suppressreliables); put(data->allowoverflow); put(data->maxsize);
	// (not data->overflowed: SV_SendClientDatagram leaves that uninitialised, and nobody reads it)
	putb(data->data, data->cursize);
	if (!suppressreliables && (quiet || rnd(3)))
	{
		conn->sendMessageLength = rnd(3) ? 0 : conn->message.cursize;
		SZ_Clear(&conn->message);
	}
	conn->cleartime = host.realtime + range(-0.1, 0.2);
	return 0;
}
void NetConn_Close(netconn_t *conn) { put(0xD4000002); put(conn - conns); }
void NetConn_Heartbeat(int priority) { put(0xD4000003); put(priority); }
int LHNETADDRESS_ToString(const lhnetaddress_t *address, char *string, int stringbuffersize, int includeport) { return dpsnprintf(string, stringbuffersize, "10.0.0.%i:%i", address->port, includeport); }
void Curl_SendRequirements(void) { put(0xD4000004); put(host_client - svs.clients); if (rnd(4) == 0) MSG_WriteByte(&host_client->netconnection->message, 9); }
qbool MakeDownloadPacket(const char *filename, unsigned char *data, size_t len, int crc, int cnt, sizebuf_t *buf, int protocol)
{
	put(0xD4000005); puts1(filename); put(len); put(crc); put(cnt); put(protocol);
	SZ_Clear(buf);
	MSG_WriteLong(buf, cnt);
	return cnt < 3;
}

// ---------------------------------------------------------------- entity frames

static int stateindex(const entity_state_t *s) { return (int)(s - sv.sendentities); }
static void putstate(const entity_state_t *s)
{
	entity_state_t copy = *s;
	unsigned int *floats[3] = {(unsigned int *)copy.origin, (unsigned int *)copy.netcenter, (unsigned int *)copy.angles};
	int i;
	for (i = 0;i < 9;i++)
		floats[i / 3][i % 3] = nan1(floats[i / 3][i % 3]);
	puth(&copy, offsetof(entity_state_t, skeletonobject));
	put(s->skeletonobject.model ? s->skeletonobject.model - testmodels : -1);
	put((size_t)s->skeletonobject.relativetransforms);
}
static qbool writeframe(int which, sizebuf_t *msg, int maxsize, int num, const entity_state_t **states)
{
	int i;
	put(0xD5000000 + which); put(msg->cursize); put(maxsize); put(num);
	if (quiet)
		return true;
	for (i = 0;i < num;i++)
	{
		put(stateindex(states[i]));
		put(states[i]->number);
		putstate(states[i]);
	}
	for (i = rnd(12);i > 0 && msg->cursize + 1 < maxsize;i--)
		MSG_WriteByte(msg, rnd(256));
	return rnd(5) != 0;
}
static int numdatabases;
entityframe_database_t *EntityFrame_AllocDatabase(mempool_t *mempool) { int *p = (int *)(calloc)(1, sizeof(entityframe_database_t)); put(0xD5000010); *p = ++numdatabases; return (entityframe_database_t *)p; }
entityframe4_database_t *EntityFrame4_AllocDatabase(mempool_t *mempool) { int *p = (int *)(calloc)(1, sizeof(entityframe4_database_t)); put(0xD5000011); *p = ++numdatabases; return (entityframe4_database_t *)p; }
entityframe5_database_t *EntityFrame5_AllocDatabase(mempool_t *mempool) { entityframe5_database_t *p = (entityframe5_database_t *)(calloc)(1, sizeof(entityframe5_database_t)); put(0xD5000012); p->viewentnum = ++numdatabases; return p; }
void EntityFrame_FreeDatabase(entityframe_database_t *d) { put(0xD5000013); put(*(int *)d); (free)(d); }
void EntityFrame4_FreeDatabase(entityframe4_database_t *d) { put(0xD5000014); put(*(int *)d); (free)(d); }
void EntityFrame5_FreeDatabase(entityframe5_database_t *d) { put(0xD5000015); put(d->viewentnum); (free)(d); }
void EntityFrame_AckFrame(entityframe_database_t *d, int frame) { put(0xD5000016); put(*(int *)d); put(frame); }
int EntityFrame4_AckFrame(entityframe4_database_t *d, int frame, int servermode) { put(0xD5000017); put(*(int *)d); put(frame); put(servermode); return 1; }
void EntityFrame5_AckFrame(entityframe5_database_t *d, int frame) { put(0xD5000018); put(d->viewentnum); put(frame); }
void EntityFrame5_LostFrame(entityframe5_database_t *d, int frame) { put(0xD5000019); put(d->viewentnum); put(frame); }
void EntityFrameCSQC_LostFrame(client_t *client, int framenum) { put(0xD500001A); put(client - svs.clients); put(framenum); }
qbool EntityFrameCSQC_WriteFrame(sizebuf_t *msg, int maxsize, int numnumbers, const unsigned short *nums, int framenum)
{
	int i;
	put(0xD500001B); put(msg->cursize); put(maxsize); put(numnumbers); put(framenum);
	for (i = 0;!quiet && i < numnumbers;i++)
		put(nums[i]);
	return rnd(2);
}
qbool EntityFrameQuake_WriteFrame(sizebuf_t *msg, int maxsize, int numstates, const entity_state_t **states) { return writeframe(0, msg, maxsize, numstates, states); }
qbool EntityFrame_WriteFrame(sizebuf_t *msg, int maxsize, entityframe_database_t *d, int numstates, const entity_state_t **states, int viewentnum) { put(*(int *)d); put(viewentnum); return writeframe(1, msg, maxsize, numstates, states); }
qbool EntityFrame4_WriteFrame(sizebuf_t *msg, int maxsize, entityframe4_database_t *d, int numstates, const entity_state_t **states) { put(*(int *)d); return writeframe(4, msg, maxsize, numstates, states); }
qbool EntityFrame5_WriteFrame(sizebuf_t *msg, int maxsize, entityframe5_database_t *d, int numstates, const entity_state_t **states, int viewentnum, unsigned int movesequence, qbool need_empty)
{
	put(d->viewentnum); put(viewentnum); put(movesequence); put(need_empty);
	d->latestframenum++;
	return writeframe(5, msg, maxsize, numstates, states);
}

// ---------------------------------------------------------------- the map, models, traces

static qbool test_lineofsight(model_t *model, const vec3_t start, const vec3_t end, const vec3_t mins, const vec3_t maxs)
{
	put(0xD6000000); put(model - testmodels); putv(start); putv(end); putv(mins); putv(maxs);
	return rnd(3) != 0;
}
static size_t test_fatpvs(model_t *model, const vec3_t org, vec_t radius, unsigned char **pvsbuffer, mempool_t *pool, qbool merge)
{
	int i, mask = quiet ? 0xff : rnd(256);
	put(0xD6000001); putv(org); putf(radius); put(merge); put(*pvsbuffer == testpvs);
	for (i = 0;i < (int)sizeof(testpvs);i++)
		testpvs[i] = (merge ? testpvs[i] : 0) | (rnd(256) & mask);
	*pvsbuffer = testpvs;
	return sizeof(testpvs);
}
static int test_boxtouchingpvs(model_t *model, const unsigned char *pvs, const vec3_t mins, const vec3_t maxs) { put(0xD6000002); put(pvs == testpvs); putv(mins); putv(maxs); return rnd(3); }
static int test_findboxclusters(model_t *model, const vec3_t mins, const vec3_t maxs, int maxclusters, int *list)
{
	int i, n = rnd(3) ? rnd(4) : rnd(24);
	put(0xD6000003); putv(mins); putv(maxs); put(maxclusters);
	for (i = 0;i < min(n, maxclusters);i++)
		list[i] = rnd(sizeof(testpvs) * 8);
	return n;
}
model_t *Mod_ForName(const char *name, qbool crash, qbool checkdisk, const char *parentname) { put(0xD6000004); puts1(name); put(crash); put(checkdisk); puts1(parentname); return rnd(4) ? testmodels + rnd(MODELS) : NULL; }
model_t *Mod_FindName(const char *name, const char *parentname) { put(0xD6000005); puts1(name); puts1(parentname); return testmodels + rnd(MODELS); }

int SV_EntitiesInBox(const vec3_t mins, const vec3_t maxs, int maxedicts, prvm_edict_t **list)
{
	prvm_prog_t *prog = SVVM_prog;
	int i, n = 0, one = quiet ? 25 : 1 + rnd(8);
	put(0xD6000006); putv(mins); putv(maxs); put(maxedicts);
	for (i = 1;i < prog->num_edicts && n < maxedicts;i++)
		if (!prog->edicts[i].free && rnd(one) == 0)
			list[n++] = prog->edicts + i;
	return n;
}
trace_t SV_TraceLine(const vec3_t start, const vec3_t end, int type, prvm_edict_t *passedict, int hit, int skip, int skipmaterial, float extend)
{
	trace_t t;
	put(0xD6000007); putv(start); putv(end); put(type); put(passedict - SVVM_prog->edicts); put(hit); put(skip); put(skipmaterial); putf(extend);
	memset(&t, 0, sizeof(t));
	traces++;
	switch (tracemode)
	{
	case 0: t.fraction = 0.5; break;
	case 1: t.fraction = 0.5 - traces % 12 * 0.05; break;
	case 2: t.fraction = traces % 12 < 4 ? 0.5 : 0.4; break;
	case 3: t.fraction = 1; break;
	case 4: t.fraction = 0.5 + traces % 3 * 0.05; break;
	default: t.fraction = range(0, 1); t.startsolid = rnd(20) == 0; break;
	}
	return t;
}
int SV_GenericHitSuperContentsMask(const prvm_edict_t *edict) { put(0xD6000008); return 1 + (edict - SVVM_prog->edicts); }
static void any_function(prvm_prog_t *prog, int self, int count);
void SV_CheckVelocity(prvm_edict_t *ent)
{
	prvm_prog_t *prog = SVVM_prog;
	int i;
	put(0xD6000009); put(ent - prog->edicts); putv(PRVM_serveredictvector(ent, velocity));
	for (i = 0;i < 3;i++)
		if (!(fabs(PRVM_serveredictvector(ent, velocity)[i]) < 2000))
			PRVM_serveredictvector(ent, velocity)[i] = 0;
}
void SV_Physics_ClientMove(void)
{
	prvm_prog_t *prog = SVVM_prog;
	put(0xD600000A); put(host_client - svs.clients); putd(sv.frametime); putf(PRVM_serverglobalfloat(frametime)); putf(host_client->ping); put(host_client->movesequence);
	if (rnd(2))
		SV_PlayerPhysics();
	any_function(prog, PRVM_NUM_FOR_EDICT(host_client->edict), rnd(3));
}
void VM_SV_UpdateCustomStats(client_t *client, prvm_edict_t *ent, sizebuf_t *msg, int *stats)
{
	put(0xD600000B); put(client - svs.clients); put(ent - SVVM_prog->edicts); put(msg->cursize);
	if (!quiet)
		puthf((float *)stats, MAX_CL_STATS);
	stats[32 + rnd(100)] = rnd(1000);
}
void PRVM_ED_ClearEdict(prvm_prog_t *prog, prvm_edict_t *e)
{
	put(0xD600000C); put(e - prog->edicts);
	memset(e->fields.fp, 0, prog->entityfields * sizeof(prvm_vec_t));
	e->free = false;
}
static void setcvar(cvar_t *c, float value) { c->value = value; c->integer = (int)value; }
void Cvar_SetValueQuick(cvar_t *var, float value) { put(0xD600000D); putf(value); setcvar(var, value); }

void Cmd_ExecuteString(cmd_state_t *cmd, const char *text, size_t textlen, cmd_source_t src, qbool lockmutex)
{
	put(0xD600000E); put((size_t)cmd); puts1(text); put(textlen); put(src); put(lockmutex);
	if (!strncasecmp(text, "prespawn", 8))
		SV_PreSpawn_f(cmd);
	else if (!strncasecmp(text, "spawn", 5))
		SV_Spawn_f(cmd);
	else if (!strncasecmp(text, "begin", 5))
		SV_Begin_f(cmd);
	else if (!strncmp(text, "quit", 4))
		SV_DropClient(false, "said %s", text);
}

// ---------------------------------------------------------------- entities

/// also moves the memory of all fields and private data
static void resize(prvm_prog_t *prog, int max)
{
	int i, old = prog->max_edicts;
	size_t f = prog->entityfields * sizeof(prvm_vec_t), p = sizeof(edict_engineprivate_t);
	unsigned char *fields = (unsigned char *)(calloc)(max, f), *priv = (unsigned char *)(calloc)(max, p);
	if (old)
	{
		memcpy(fields, prog->edictsfields.fp, old * f);
		memcpy(priv, prog->edictprivate, old * p);
		// who still uses it shall be found
		memset(prog->edictsfields.fp, 0x55, old * f);
		memset(prog->edictprivate, 0x55, old * p);
		(free)(prog->edictsfields.fp);
		(free)(prog->edictprivate);
	}
	prog->edictsfields.fp = (prvm_vec_t *)fields;
	prog->edictprivate = priv;
	prog->max_edicts = max;
	for (i = 0;i < max;i++)
	{
		prog->edicts[i].priv.server = (edict_engineprivate_t *)(priv + i * p);
		prog->edicts[i].fields.fp = prog->edictsfields.fp + i * prog->entityfields;
		if (i >= old)
			prog->edicts[i].free = true;
	}
}
static int anyedict(prvm_prog_t *prog) { return rnd(prog->num_edicts); }
static int someclient(void) { return rnd(3) ? 0 : 1 + rnd(CLIENTS); }

#define EF(name) PRVM_serveredictfloat(e, name)
#define EV(name) PRVM_serveredictvector(e, name)
#define ED(name) PRVM_serveredictedict(e, name)
#define EN(name) PRVM_serveredictfunction(e, name)
#define ES(name) PRVM_serveredictstring(e, name)
#define CHANGES 46
/// changes something of an entity
static void change(prvm_prog_t *prog, prvm_edict_t *e, int what)
{
	static const int movetypes[] = {MOVETYPE_NONE, MOVETYPE_WALK, MOVETYPE_WALK, MOVETYPE_WALK, MOVETYPE_STEP, MOVETYPE_FLY, MOVETYPE_TOSS, MOVETYPE_NOCLIP, MOVETYPE_PUSH};
	switch (what)
	{
	case 0: numbers(EV(origin), -2000, 2000); break;
	case 1: numbers(EV(angles), -400, 400); if (rnd(2)) VectorClear(EV(angles)); else if (rnd(2)) EV(angles)[0] = EV(angles)[2] = 0; break;
	case 2: numbers(EV(velocity), -400, 400); if (rnd(3) == 0) VectorClear(EV(velocity)); break;
	case 3: numbers(EV(mins), -40, 0); numbers(EV(maxs), 0, 60); break;
	case 4: EF(modelindex) = rnd(20) ? rnd(MODELS) : number(-3, 9000); break;
	case 5: ES(model) = rnd(8) ? 2 + rnd(6) : rnd(TEXTS); break;
	case 6: EF(effects) = rnd(3) ? 0 : 1u << rnd(32); if (rnd(4) == 0) EF(effects) = rnd(1 << 24); break;
	case 7: EF(glow_size) = rnd(3) ? 0 : number(-10, 1100); EF(glow_trail) = rnd(8) == 0; EF(glow_color) = rnd(3) ? 0 : number(-5, 300); break;
	case 8: numbers(EV(color), -0.5, 300); if (rnd(2)) VectorClear(EV(color)); EF(light_lev) = rnd(2) ? 0 : number(-10, 70000); break;
	case 9: EF(style) = number(-5, 300); EF(pflags) = rnd(3) ? 0 : number(-5, 300); break;
	case 10: EN(customizeentityforclient) = rnd(6) ? 0 : 1 + rnd(FUNCS); break;
	case 11: EF(colormap) = rnd(3) ? 0 : number(-10, 1300); EF(skin) = number(-2, 300); break;
	case 12: EF(frame) = number(-2, 300); EF(frame2) = number(0, 300); EF(frame3) = number(0, 300); EF(frame4) = number(0, 300); break;
	case 13: ED(viewmodelforclient) = rnd(4) ? 0 : someclient(); ED(exteriormodeltoclient) = someclient(); break;
	case 14: ED(nodrawtoclient) = rnd(2) ? 0 : someclient(); ED(drawonlytoclient) = rnd(2) ? 0 : someclient(); break;
	case 15: ED(tag_entity) = rnd(4) ? 0 : anyedict(prog); EF(tag_index) = number(-3, 300); break;
	case 16: EF(traileffectnum) = number(-1, 60); break;
	case 17: numbers(EV(colormod), -1, 9); if (rnd(2)) VectorClear(EV(colormod)); break;
	case 18: numbers(EV(glowmod), -1, 9); if (rnd(2)) VectorClear(EV(glowmod)); break;
	case 19: EF(alpha) = rnd(2) ? 0 : number(-0.2, 1.5); EF(renderamt) = rnd(6) ? 0 : number(-10, 300); break;
	case 20: EF(scale) = rnd(2) ? 0 : number(-1, 20); break;
	case 21: EF(fullbright) = rnd(5) == 0; EF(modelflags) = rnd(3) ? 0 : number(-10, 300); break;
	case 22: EF(movetype) = movetypes[rnd(sizeof(movetypes) / sizeof(movetypes[0]))]; break;
	case 23: EF(flags) = (int)EF(flags) ^ (1 << rnd(12)); break;
	case 24: EF(sendcomplexanimation) = rnd(4) == 0; EF(skeletonindex) = rnd(3); e->priv.server->skeleton.model = testmodels + rnd(MODELS); e->priv.server->skeleton.relativetransforms = (matrix4x4_t *)(size_t)rnd(1000); break;
	case 25: EF(frame1time) = number(0, 99); EF(frame2time) = number(0, 99); EF(frame3time) = number(0, 99); EF(frame4time) = number(0, 99); break;
	case 26: EF(lerpfrac) = number(0, 1); EF(lerpfrac3) = number(0, 1); EF(lerpfrac4) = number(0, 1); break;
	case 27: EN(SendEntity) = rnd(3) ? 0 : 1 + rnd(FUNCS); break;
	case 28: EF(SendFlags) = rnd(2) ? 0 : number(-10, 1 << 24); EF(Version) = rnd(2) ? 0 : rnd(400); break;
	case 29: EN(camera_transform) = rnd(12) ? 0 : 1 + rnd(FUNCS); break;
	case 30: EF(solid) = rnd(6); break;
	case 31: EF(dmg_take) = rnd(3) ? 0 : number(-5, 300); EF(dmg_save) = rnd(3) ? 0 : number(-5, 300); ED(dmg_inflictor) = oddness && rnd(200) == 0 ? (int)rnd(3) * 100000 - 5 : anyedict(prog); break;
	case 32: EF(fixangle) = rnd(3) == 0; numbers(EV(v_angle), -200, 200); break;
	case 33: EF(items) = number(-1000, 1e7); EF(items2) = rnd(600); break;
	case 34: ES(weaponmodel) = rnd(3) ? 8 + rnd(3) : rnd(TEXTS); EF(weaponframe) = rnd(3) ? 0 : number(-2, 300); break;
	case 35: EF(viewzoom) = rnd(2) ? 0 : number(-0.5, 3); EF(gravity) = rnd(2) ? 0 : number(-1, 2); break;
	case 36: numbers(EV(punchangle), -40, 40); if (rnd(2)) VectorClear(EV(punchangle)); numbers(EV(punchvector), -40, 40); if (rnd(2)) VectorClear(EV(punchvector)); break;
	case 37: EF(waterlevel) = rnd(4); EF(idealpitch) = rnd(2) ? 0 : number(-30, 30); numbers(EV(view_ofs), -30, 30); if (rnd(3)) VectorSet(EV(view_ofs), 0, 0, 22); break;
	case 38: EF(armorvalue) = rnd(2) ? 0 : number(-5, 400); EF(health) = rnd(8) ? number(1, 400) : number(-50, 1); EF(currentammo) = number(-5, 400); EF(weapon) = rnd(2) ? 1u << rnd(24) : number(-5, 400); break;
	case 39: EF(ammo_shells) = number(-5, 400); EF(ammo_nails) = number(-5, 400); EF(ammo_rockets) = number(-5, 400); EF(ammo_cells) = number(-5, 400); break;
	case 40: ES(netname) = rnd(3) ? ES(netname) : rnd(3) ? 11 + rnd(3) : rnd(TEXTS); EF(clientcolors) = rnd(3) ? EF(clientcolors) : number(-5, 300); break;
	case 41: ES(playermodel) = rnd(3) ? ES(playermodel) : (int)rnd(TEXTS); ES(playerskin) = rnd(3) ? ES(playerskin) : (int)rnd(TEXTS); break;
	case 42: ED(clientcamera) = rnd(2) ? 0 : rnd(20) ? anyedict(prog) : rnd(3000); EF(frags) = rnd(2) ? EF(frags) : number(-700, 100); break;
	case 43: EF(disableclientprediction) = rnd(3) ? 0 : (int)rnd(3) - 1; EF(teleport_time) = sv.time + number(-0.5, 0.5); numbers(EV(movedir), -200, 200); break;
	case 44: if (e - prog->edicts > CLIENTS) e->free = rnd(6) == 0; break;
	case 45: EF(discardabledemo) = rnd(2); EF(impulse) = 0; ES(message) = rnd(TEXTS); EF(sounds) = number(-3, 300); break;
	}
}

// ---------------------------------------------------------------- what is compared

static void putbuf(const sizebuf_t *b)
{
	put(b->allowoverflow | b->overflowed << 1);
	put(b->maxsize);
	putb(b->data, b->data ? b->cursize : 0);
}
static void puttexts(const char (*names)[MAX_QPATH], int num)
{
	int i;
	for (i = 0;i < num;i++)
		if (names[i][0])
			put(i), puts1(names[i]);
}
static void putcmd(const usercmd_t *c)
{
	puthf(c->viewangles, 22);
	put(c->cursor_entitynumber); putd(c->time); putf(c->receivetime); put(c->msec); put(c->buttons); put(c->impulse); put(c->sequence);
	put(c->applied | c->predicted << 1 | c->canjump << 2 | c->jump << 3 | c->crouch << 4);
	putd(c->frametime);
}
static void dumpclient(prvm_prog_t *prog, client_t *c)
{
	int j;
	put(0xDC000000 + (c - svs.clients));
	put(c->active | c->clientconnectcalled << 1 | c->prespawned << 2 | c->spawned << 3 | c->begun << 4 | c->download_started << 5 | c->fixangle_angles_set << 6 | c->download_deflate << 7);
	if (!c->active && !c->edict)
		return;
	put(c->sendsignon); put(c->rate); put(c->rate_burstsize); putd(c->connecttime); putd(c->keepalivetime);
	put(c->netconnection ? c->netconnection - conns : -1);
	put(c->movesequence); puth(c->movement_count, sizeof(c->movement_count)); put(c->movement_highestsequence_seen);
	putcmd(&c->cmd);
	put(c->edict ? c->edict - prog->edicts : -1);
	putf(c->ping); putd(c->clmovement_disabletimeout); putf(c->clmovement_inputtimeout);
	puthf(c->spawn_parms, NUM_SPAWN_PARMS);
	puts1(c->name); puts1(c->old_name); puts1(c->playermodel); puts1(c->playerskin); puts1(c->old_model); puts1(c->old_skin); puts1(c->netaddress); puts1(c->weaponmodel); puts1(c->download_name);
	put(c->colors); put(c->old_colors); put(c->frags); put(c->old_frags); put(c->weaponmodelindex); put(c->clientcamera);
	puthf(c->visibletime, prog->max_edicts);
	puth(c->csqcentitysendflags, prog->max_edicts * 4);
	puth(c->csqcentityscope, prog->max_edicts & ~3);
	put(c->csqcnumedicts); put(c->csqcentityframehistory_next); put(c->csqcentityframe_lastreset);
	for (j = 0;j < NUM_CSQCENTITYDB_FRAMES;j += 15)
		put(c->csqcentityframehistory[j].num), put(c->csqcentityframehistory[j].framenum);
	putf(c->nametime); put(c->latestframenum);
	put((c->entitydatabase != NULL) | (c->entitydatabase4 != NULL) << 1 | (c->entitydatabase5 != NULL) << 2);
	putb(c->statsdeltabits, sizeof(c->statsdeltabits)); puthf((float *)c->stats, MAX_CL_STATS);
	putbuf(&c->unreliablemsg); put(c->unreliablemsg_splitpoints);
	for (j = 0;j < c->unreliablemsg_splitpoints;j++)
		put(c->unreliablemsg_splitpoint[j]);
	put(c->download_file ? c->download_file->id : -1); put(c->download_expectedposition); putv(c->fixangle_angles);
	put(c->sv_demo_file ? c->sv_demo_file->id : -1); put(c->num_skippedentityframes); put(c->lastmovesequence);
	if (c->netconnection)
	{
		netconn_t *n = c->netconnection;
		putbuf(&n->message); putd(n->timeout); put(n->sendMessageLength);
	}
}
static void dump(prvm_prog_t *prog)
{
	int i;
	if (quiet)
		return;
	puthf(prog->globals.fp, prog->numglobals);
	put(prog->num_edicts); put(prog->max_edicts); put(prog->tempstringsbuf.cursize); put(randseed >> 20); put(host_client - svs.clients);
	put(sv.active | sv.paused << 1 | sv.loadgame << 2 | sv.particleeffectnamesloaded << 3); putd(sv.time); putd(sv.frametime); put(sv.state); put(svs.serverflags);
	putbuf(&sv.datagram); putbuf(&sv.reliable_datagram); putbuf(&sv.signon);
	puttexts(sv.model_precache, 400); puttexts(sv.sound_precache, 400); puttexts(sv.particleeffectname, 100); put(sv.particleeffectname[MAX_PARTICLEEFFECTNAME - 1][0]);
	for (i = 0;i < 400;i++)
		put(sv.models[i] ? sv.models[i] - testmodels : -1);
	put(sv.writeentitiestoclient_stats_culled_pvs); put(sv.writeentitiestoclient_stats_culled_trace); put(sv.writeentitiestoclient_stats_visibleentities); put(sv.writeentitiestoclient_stats_totalentities);
	put(sv.writeentitiestoclient_cliententitynumber); put(sv.writeentitiestoclient_clientnumber); put(sv.writeentitiestoclient_numeyes); put(sv.writeentitiestoclient_pvs != NULL);
	for (i = 0;i < bound(0, sv.writeentitiestoclient_numeyes, MAX_CLIENTNETWORKEYES);i++)
		putv(sv.writeentitiestoclient_eyes[i]);
	put(sv.numsendentities);
	for (i = 0;i < sv.numsendentities;i++)
		putstate(sv.sendentities + i);
	for (i = 0;i < prog->num_edicts;i++)
	{
		put(sv.sendentitiesindex[i] ? stateindex(sv.sendentitiesindex[i]) : -1);
		put(sv.sententities[i]); put(sv.sententitiesconsideration[i]); put(sv.csqcentityversion[i]);
	}
	put(sv.sententitiesmark);
	put(sv_numreadmoves);
	for (i = 0;i < bound(0, sv_numreadmoves, 128);i++)
		putcmd(sv_readmoves + i);
	for (i = 0;i < CLIENTS;i++)
		dumpclient(prog, svs.clients + i);
	for (i = 0;i < prog->max_edicts;i++)
	{
		prvm_edict_t *e = prog->edicts + i;
		edict_engineprivate_t *p = e->priv.server;
		put(0xED000000 | i << 1 | e->free);
		puthf(e->fields.fp, prog->entityfields);
		putv(p->cullmins); putv(p->cullmaxs); put(p->pvs_numclusters);
		if (p->pvs_numclusters > 0)
			puth(p->pvs_clusterlist, p->pvs_numclusters * 4);
		putstate(&p->baseline);
	}
}

// ---------------------------------------------------------------- QuakeC

static void any_vector(prvm_prog_t *prog, float *v) { if (rnd(2)) numbers(v, -2000, 2000); else VectorCopy(PRVM_serveredictvector(prog->edicts + anyedict(prog), origin), v); }
static const char *any_text(void) { return texts[rnd(TEXTS)]; }

static void any_event(prvm_prog_t *prog)
{
	vec3_t a, b;
	int channel = rnd(20) ? (int)rnd(12) - 2 : (int)rnd(400) - 200, volume = rnd(4) ? 255 : (int)rnd(280) - 5;
	float attenuation = rnd(2) ? DEFAULT_SOUND_PACKET_ATTENUATION : number(-0.1, 4.2), speed = rnd(2) ? rnd(2) : number(-1, 3);
	const char *sample = rnd(3) ? "sound/hit.wav" : any_text();
	any_vector(prog, a);
	numbers(b, -10, 10);
	switch (rnd(13))
	{
	case 0: case 1: SV_StartParticle(a, b, rnd(300) - 5, rnd(300) - 5); break;
	case 2: SV_StartEffect(a, (int)rnd(300) - 5, (int)rnd(300) - 5, rnd(300), rnd(300)); break;
	case 3: case 4: case 5: SV_StartSound(prog->edicts + anyedict(prog), channel, sample, volume, attenuation, rnd(3) == 0, speed); break;
	case 6: SV_StartPointSound(a, sample, volume, attenuation, speed); break;
	case 7: SV_ClientPrintf("print %s %i\n", any_text(), rnd(9)); break;
	case 8: SV_BroadcastPrintf("all: %s\n", any_text()); break;
	case 9: SV_ClientCommands("bf %i; %s\n", rnd(9), any_text()); break;
	case 10: put(SV_ModelIndex(rnd(20) ? any_text() : NULL, rnd(3))); break;
	case 11: put(SV_SoundIndex(rnd(20) ? any_text() : NULL, rnd(3))); break;
	case 12: put(SV_ParticleEffectIndex(any_text())); break;
	}
}

static void any_action(prvm_prog_t *prog, int self)
{
	int n = rnd(3) ? self : anyedict(prog);
	prvm_edict_t *e = prog->edicts + ((unsigned)n < (unsigned)prog->max_edicts ? n : 0);
	switch (rnd(12))
	{
	case 0: case 1: case 2: case 3: case 4: change(prog, e, rnd(CHANGES)); break;
	case 5: case 6: any_event(prog); break;
	case 7: any_vector(prog, PRVM_serverglobalvector(trace_endpos)); break;
	case 8: PRVM_G_FLOAT(OFS_RETURN) = rnd(3); break;
	case 9: PRVM_serverglobalfloat(serverflags) = rnd(40); PRVM_serverglobalfloat(total_secrets) = rnd(400); PRVM_serverglobalfloat(total_monsters) = rnd(400); PRVM_serverglobalfloat(found_secrets) = rnd(4); PRVM_serverglobalfloat(killed_monsters) = rnd(4); break;
	case 10: (&PRVM_serverglobalfloat(parm1))[rnd(NUM_SPAWN_PARMS)] = number(-5, 200); break;
	case 11:
		if (rnd(10) == 0 && prog->max_edicts < LIMIT)
			resize(prog, prog->max_edicts + 1 + rnd(3) * 16 > LIMIT ? LIMIT : prog->max_edicts + 1);
		else if (rnd(6) == 0 && prog->num_edicts < prog->max_edicts - 1)
		{
			prog->edicts[prog->num_edicts].free = false;
			prog->num_edicts++;
		}
		else if (rnd(2))
			numbers(PRVM_G_VECTOR(OFS_RETURN), -100, 100);
		else
			MSG_WriteByte(rnd(3) ? &sv.reliable_datagram : &sv.datagram, rnd(256));
		break;
	}
}
static void any_function(prvm_prog_t *prog, int self, int count)
{
	if (depth >= 3 || quiet)
		return;
	depth++;
	while (count-- > 0)
		any_action(prog, self);
	depth--;
}
static void test_execute(prvm_prog_t *prog, func_t func, const char *missing)
{
	int self = PRVM_serverglobaledict(self);
	PRVM_G_FLOAT(OFS_RETURN) = 1;
	if (quiet)
		return;
	put(0xF0000000 + func);
	puts1(missing);
	puthf(prog->globals.fp, prog->numglobals);
	put(sv.datagram.cursize); put(sv.reliable_datagram.cursize); put(host_client - svs.clients);
	if ((unsigned)self < (unsigned)prog->max_edicts)
		puthf(prog->edicts[self].fields.fp, prog->entityfields);
	if (func <= FUNCS && rnd(2))
		any_vector(prog, PRVM_serverglobalvector(trace_endpos));
	if (func <= FUNCS && rnd(4) == 0)
		PRVM_G_FLOAT(OFS_RETURN) = 0;
	any_function(prog, self, rnd(3) ? 0 : 1 + rnd(3));
}
static void test_error(const char *format, ...) { abort(); }

// ---------------------------------------------------------------- clients

static void newconn(int i)
{
	netconn_t *n = conns + i;
	crypto_t *c = &n->crypto;
	int j;
	memset(n, 0, offsetof(netconn_t, messagedata));
	memset(&n->sendMessageLength, 0, 4);
	memset(&n->outgoing_unreliable_sequence, 0, sizeof(*n) - offsetof(netconn_t, outgoing_unreliable_sequence));
	n->message.data = n->messagedata;
	n->message.maxsize = quiet || rnd(4) ? (int)sizeof(n->messagedata) : 200 + (int)rnd(3000);
	n->peeraddress.addresstype = !quiet && rnd(4) == 0 ? LHNETADDRESSTYPE_LOOP : LHNETADDRESSTYPE_INET4;
	n->peeraddress.port = i;
	snprintf(n->address, sizeof(n->address), "address%i", i);
	for (j = 0;j < NETGRAPH_PACKETS;j++)
		n->incoming_netgraph[j].unreliablebytes = rnd(5) ? rnd(500) : -(int)rnd(3);
	if (rnd(3) == 0)
	{
		c->authenticated = true;
		c->use_aes = rnd(2);
		c->client_issigned = rnd(2);
		c->server_issigned = rnd(2);
		if (rnd(2)) strcpy(c->client_idfp, "id");
		if (rnd(2)) strcpy(c->server_idfp, "sid");
		if (rnd(2)) strcpy(c->client_keyfp, "key");
		if (rnd(2)) strcpy(c->server_keyfp, "skey");
	}
}
static void change_client(prvm_prog_t *prog, client_t *c)
{
	if (!c->active)
		return;
	switch (rnd(18))
	{
	case 0: c->rate = rnd(3) ? 1 + rnd(100000) : 1000000000; c->rate_burstsize = rnd(5000); break;
	case 1: c->sendsignon = rnd(3); break;
	case 2: c->ping = number(-0.1, 1); break;
	case 3: c->keepalivetime = host.realtime + number(-5, 5); break;
	case 4:
		{
			int i, n = rnd(prog->num_edicts);
			for (i = 0;i < n;i++)
				c->visibletime[anyedict(prog)] = rnd(2) ? host.realtime : host.realtime + number(-1, 1);
		}
		break;
	case 5: c->movesequence += rnd(3); break;
	case 6: c->clientcamera = anyedict(prog); break;
	case 7: if (c->frags != -666) c->frags = -666; break;
	case 8: if (c->unreliablemsg.maxsize) c->unreliablemsg.maxsize = rnd(2) ? sizeof(c->unreliablemsg_data) : max(c->unreliablemsg.cursize, 100 + (int)rnd(2000)); break;
	case 9:
	case 10:
		if (c->download_file)
			break;
		c->download_file = newfile(rnd(2) ? rnd(100) : rnd(5000));
		c->download_started = rnd(6) != 0;
		c->download_expectedposition = 0;
		strcpy(c->download_name, "maps/%s.pk3");
		break;
	case 11: c->begun = rnd(3) != 0; break;
	case 12: if (!c->sv_demo_file && rnd(3) == 0) c->sv_demo_file = newfile(0); break;
	case 13: c->fixangle_angles_set = rnd(2); numbers(c->fixangle_angles, -400, 400); break;
	case 14: c->num_skippedentityframes = rnd(20); break;
	case 16:
	case 17:
		c->cmd.forwardmove = number(-300, 300);
		c->cmd.sidemove = rnd(2) ? 0 : number(-300, 300);
		c->cmd.upmove = rnd(2) ? 0 : number(-300, 300);
		c->cmd.receivetime = rnd(9) ? sv.time : 0;
		numbers(c->cmd.viewangles, -180, 180);
		c->cmd.buttons = rnd(1 << 20);
		break;
	case 15: c->cmd.applied = rnd(2); if (c->entitydatabase5) c->entitydatabase5->latestframenum += rnd(4); break;
	}
}
static client_t *activeclient(qbool connected)
{
	int i, n = rnd(CLIENTS);
	for (i = 0;i < CLIENTS;i++, n = (n + 1) % CLIENTS)
		if (svs.clients[n].active && svs.clients[n].edict && (!connected || svs.clients[n].netconnection))
			return svs.clients + n;
	return NULL;
}

/// a message of a client: mostly valid
static void write_move(prvm_prog_t *prog, sizebuf_t *m, client_t *c, int ahead)
{
	int i, p = sv.protocol;
	qbool quake = p == PROTOCOL_QUAKE || p == PROTOCOL_QUAKEDP || p == PROTOCOL_NEHAHRAMOVIE || p == PROTOCOL_NEHAHRABJP || p == PROTOCOL_NEHAHRABJP2 || p == PROTOCOL_NEHAHRABJP3;
	qbool old = quake || p == PROTOCOL_DARKPLACES1 || p == PROTOCOL_DARKPLACES2 || p == PROTOCOL_DARKPLACES3 || p == PROTOCOL_DARKPLACES4 || p == PROTOCOL_DARKPLACES5;
	MSG_WriteByte(m, clc_move);
	if (!old && p != PROTOCOL_DARKPLACES6)
		MSG_WriteLong(m, rnd(20) == 0 ? rnd(3) * 1000 : rnd(20) == 0 ? (int)rnd(0x7fffffff) * 2 : c->movement_highestsequence_seen + ahead + (rnd(4) ? 0 : (int)rnd(8) - 3));
	MSG_WriteFloat(m, rnd(8) ? sv.time - range(0, 0.1) + ahead * 0.014 : sv.time + number(-2, 1));
	for (i = 0;i < 3;i++)
		if (quake) MSG_WriteAngle8i(m, number(-200, 200));
		else if (p == PROTOCOL_DARKPLACES2 || p == PROTOCOL_DARKPLACES3) MSG_WriteAngle32f(m, number(-200, 200));
		else MSG_WriteAngle16i(m, number(-200, 200));
	for (i = 0;i < 3;i++)
		MSG_WriteCoord16i(m, rnd(3) ? (int)(rnd(3) - 1) * 360 : number(-33000, 33000));
	if (old) MSG_WriteByte(m, rnd(256));
	else MSG_WriteLong(m, rnd(2) ? 0 : rnd(1 << 20));
	MSG_WriteByte(m, rnd(4) ? 0 : rnd(256));
	if (!old)
	{
		MSG_WriteShort(m, rnd(65536)); MSG_WriteShort(m, rnd(65536));
		for (i = 0;i < 6;i++)
			MSG_WriteFloat(m, number(-999, 999));
		MSG_WriteShort(m, rnd(8) ? anyedict(prog) : (int)rnd(65536));
	}
}
static void write_message(prvm_prog_t *prog, sizebuf_t *m, client_t *c)
{
	static const char *const commands[] = {"prespawn", "spawn", "begin", "Begin x", "say hello", "say newline\n", "say return\r\n\n", "two\nlines", "\n", "", "color 4 5", "%s%n%i", "spa", "spawnx\n", "quit now", "dropme", "\n\nx"};
	int i, n = 1 + rnd(5);
	for (i = 0;i < n;i++)
		switch (rnd(12))
		{
		case 0: MSG_WriteByte(m, clc_nop); break;
		case 1: case 2: case 3: case 4: write_move(prog, m, c, i + 1); break;
		case 5: case 6:
			MSG_WriteByte(m, clc_stringcmd);
			MSG_WriteString(m, !c->prespawned ? "prespawn" : !c->spawned ? "spawn" : !c->begun ? "begin" : commands[rnd(sizeof(commands) / sizeof(commands[0]))]);
			break;
		case 7:
			if (rnd(12) == 0)
			{
				int j;
				MSG_WriteByte(m, clc_stringcmd);
				for (j = rnd(20000);j > 0;j--)
					MSG_WriteByte(m, 'a' + j % 26);
				MSG_WriteByte(m, 0);
			}
			break;
		case 8:
			if (rnd(12) == 0)
			{
				MSG_WriteByte(m, clc_disconnect);
				if (sv.protocol == PROTOCOL_DARKPLACES8)
				{
					int j;
					for (j = rnd(3) ? 0 : rnd(900);j > 0;j--)
						MSG_WriteByte(m, 'a' + j % 26);
					MSG_WriteString(m, "bye %s %n %99999d");
				}
			}
			break;
		case 9: case 10:
			if (rnd(2))
			{
				MSG_WriteByte(m, clc_ackframe);
				MSG_WriteLong(m, c->latestframenum + (int)rnd(8) - 2);
			}
			else
			{
				MSG_WriteByte(m, clc_ackdownloaddata);
				MSG_WriteLong(m, rnd(6) ? c->download_expectedposition : (int)rnd(500) - 5);
				MSG_WriteShort(m, rnd(3) ? (c->download_file ? min(1400, c->download_file->size - c->download_expectedposition) : 0) : (int)rnd(3000) - 20);
			}
			break;
		case 11: if (rnd(20) == 0) MSG_WriteByte(m, rnd(256)); break;
		}
	if (rnd(25) == 0 && m->cursize)
		m->cursize = rnd(m->cursize);
}

static void read_message(prvm_prog_t *prog)
{
	static unsigned char data[NET_MAXMESSAGE];
	client_t *c = activeclient(true);
	if (!c)
		return;
	host_client = c;
	memset(&sv_message, 0, sizeof(sv_message));
	sv_message.data = data;
	sv_message.maxsize = sizeof(data);
	write_message(prog, &sv_message, c);
	put(0xD7000000);
	putb(sv_message.data, sv_message.cursize);
	SV_ReadClientMessage();
	put(sv_message.readcount); put(sv_message.badread);
}

static void connections(prvm_prog_t *prog)
{
	int i = rnd(CLIENTS);
	client_t *c = svs.clients + i;
	host_client = c;
	switch (rnd(10))
	{
	case 0:
	case 1:
	case 2:
		if (!c->active)
		{
			qbool bot = rnd(6) == 0;
			if (!bot)
				newconn(i);
			SV_ConnectClient(i, bot ? NULL : conns + i);
		}
		break;
	case 3: if (c->active && c->edict && rnd(2)) SV_DropClient(rnd(2), rnd(3) ? "kicked: %s" : NULL, any_text()); break;
	case 4: if (c->active && c->netconnection) SV_SendServerinfo(c); break;
	case 5:
		SZ_Clear(&sv.signon);
		SV_CreateBaseline();
		break;
	case 6: for (i = 0;i < CLIENTS;i++) if (svs.clients[i].active && !svs.clients[i].edict) return; SV_SaveSpawnparms(); break;
	case 7: if (c->active) SV_PreSpawn_f(NULL); break;
	case 8: if (c->active) SV_Spawn_f(NULL); break;
	case 9: if (c->active) SV_Begin_f(NULL); break;
	}
}

static void direct_calls(prvm_prog_t *prog)
{
	int i, j;
	client_t *c = activeclient(false);
	if (!c)
		return;
	host_client = c;
	for (i = 0;i < 8;i++)
		switch (rnd(13))
		{
		case 0:
			for (j = 0;j < 6;j++)
			{
				SV_PlayerPhysics();
				if (rnd(2))
					change(prog, c->edict, 2);
				change(prog, c->edict, 22 + rnd(2) * 15);
			}
			break;
		case 1: SV_ApplyClientMove(); break;
		case 2: SV_SetIdealPitch(); break;
		case 3:
			{
				vec3_t eye, mins, maxs;
				any_vector(prog, eye); any_vector(prog, mins); numbers(maxs, 0, 100); VectorAdd(mins, maxs, maxs);
				put(SV_CanSeeBox((int)rnd(80) - 2, number(0, 10), number(0, 2), number(0, 30), eye, mins, maxs));
			}
			break;
		case 4: { model_t *m = SV_GetModelByIndex((int)rnd(9000) - 100); put(m ? m - testmodels : -1); m = SV_GetModelByIndex(rnd(MODELS)); put(m ? m - testmodels : -1); } break;
		case 5: { model_t *m = SV_GetModelFromEdict(rnd(20) ? prog->edicts + anyedict(prog) : NULL); put(m ? m - testmodels : -1); } break;
		case 6: { int stats[MAX_CL_STATS]; int j; for (j = 0;j < MAX_CL_STATS;j++) stats[j] = rnd(5) ? c->stats[j] : (int)rnd(600) - 100; Protocol_UpdateClientStats(stats); } break;
		case 7: Protocol_WriteStatsReliable(); break;
		case 8:
			if (c->active)
			{
				sizebuf_t m;
				unsigned char data[2000];
				int stats[MAX_CL_STATS];
				memset(&m, 0, sizeof(m));
				m.data = data;
				m.maxsize = rnd(6) ? sizeof(data) : rnd(60);
				m.allowoverflow = rnd(2);
				SV_WriteClientdataToMessage(c, prog->edicts + anyedict(prog), &m, stats);
				putbuf(&m);
				puthf((float *)stats, MAX_CL_STATS);
			}
			break;
		case 9: SV_FlushBroadcastMessages(); break;
		case 10: if (sv.numsendentities && c->netconnection) SV_MarkWriteEntityStateToClient(sv.sendentities + rnd(sv.numsendentities), c); break;
		case 11: if (sv.writeentitiestoclient_numeyes == 1) SV_AddCameraEyes(); break;
		case 12:
			if (c->netconnection && c->edict)
			{
				sizebuf_t m;
				unsigned char data[2000];
				memset(&m, 0, sizeof(m));
				m.data = data;
				m.maxsize = sizeof(data);
				SV_WriteEntitiesToClient(c, c->edict, &m, rnd(1400));
				putbuf(&m);
			}
			break;
		}
}

static void many_names(prvm_prog_t *prog, int num)
{
	int i;
	char name[MAX_QPATH + 20];
	for (i = 0;i < num;i++)
	{
		snprintf(name, sizeof(name), "n/%i", rnd(4) ? i : (int)rnd(num));
		put(SV_ModelIndex(name, num > 1000 ? 1 + (i & 1) : rnd(3)));
		put(SV_SoundIndex(name, num > 1000 ? 1 + (i & 1) : rnd(3)));
	}
}

// ---------------------------------------------------------------- called by the test

static void any_cvar(void)
{
	cvar_t *list[] = {
#define X(name, normal) &name,
		CVARS(X)
#undef X
	};
	cvar_t *c = list[rnd(sizeof(list) / sizeof(list[0]))];
	if (c == &developer_networkentities && rnd(2))
		setcvar(c, 10);
	else
		setcvar(c, rnd(3) ? (int)rnd(4) - 1 : c->value * range(0, 2));
}

/// odd: one number in this many is a strange one (0: none), cvars: how many of those to change
void T(new)(unsigned long long s, int odd, int cvars, int entities, int calm)
{
	static int perm[1024];
	static const int protocols[] = {PROTOCOL_DARKPLACES7, PROTOCOL_DARKPLACES7, PROTOCOL_DARKPLACES8, PROTOCOL_DARKPLACES6, PROTOCOL_DARKPLACES5, PROTOCOL_DARKPLACES4, PROTOCOL_DARKPLACES3, PROTOCOL_DARKPLACES2,
		PROTOCOL_DARKPLACES1, PROTOCOL_QUAKEDP, PROTOCOL_NEHAHRAMOVIE, PROTOCOL_QUAKE, PROTOCOL_NEHAHRABJP, PROTOCOL_NEHAHRABJP2, PROTOCOL_NEHAHRABJP3};
	static const int games[] = {GAME_XONOTIC, GAME_XONOTIC, GAME_NORMAL, GAME_TENEBRAE, GAME_NEXUIZ, GAME_HIPNOTIC, GAME_ROGUE, GAME_QUOTH, GAME_VORETOURNAMENT};
	prvm_prog_t *prog = SVVM_prog;
	client_t *clients = svs.clients;
	int i, j, k;

	seed = s * 0x9E3779B97F4A7C15ULL + 1;
	randseed = s;
	oddness = odd;
	numlogged = 0;
	quiet = calm;
	depth = 0;
	numfiles = 0;
	numdatabases = 0;
	(free)(prog->edicts);
	(free)(prog->edictprivate);
	(free)(prog->edictsfields.fp);
	(free)(prog->globals.fp);
	memset(prvm_prog_list, 0, sizeof(prvm_prog_list));
	if (!clients)
		clients = (client_t *)(calloc)(CLIENTS, sizeof(client_t));
	for (i = 0;i < CLIENTS;i++)
	{
		(free)(clients[i].entitydatabase);
		(free)(clients[i].entitydatabase4);
		(free)(clients[i].entitydatabase5);
	}
	memset(clients, 0, CLIENTS * sizeof(client_t));
	memset(&sv, 0, sizeof(sv));
	memset(&svs, 0, sizeof(svs));
	memset(temptext, 0, sizeof(temptext));
	FORGET();
	svs.clients = clients;
	svs.maxclients = CLIENTS;
	svs.threaded = rnd(4) == 0;
	host_client = clients;
	sv_numreadmoves = 0;
	gamemode = calm ? GAME_XONOTIC : games[rnd(9)];
	host.realtime = 100 + rnd(100);
	sv.active = true;
	sv.time = 1 + rnd(100);
	sv.frametime = 0.05;
	sv.protocol = calm ? PROTOCOL_DARKPLACES7 : protocols[s % 15];
	sv.state = !calm && rnd(4) == 0 ? ss_loading : ss_active;
	sv.loadgame = !calm && rnd(6) == 0;
	sv.csqc_progsize = rnd(3) ? 1000 : 0;
	sv.csqc_progcrc = 77;
	strcpy(sv.csqc_progname, sv.csqc_progsize ? "csprogs.dat" : "");
	strcpy(initcmd, rnd(2) ? "init %d" : "");
	strcpy(sv.worldname, "maps/test.bsp");
	strcpy(sv.worldnamenoextension, "maps/test");
	strcpy(sv.worldbasename, "test");
	sv.datagram.data = sv.datagram_buf;
	sv.datagram.maxsize = sizeof(sv.datagram_buf);
	sv.reliable_datagram.data = sv.reliable_datagram_buf;
	sv.reliable_datagram.maxsize = sizeof(sv.reliable_datagram_buf);
	sv.signon.data = sv.signon_buf;
	sv.signon.maxsize = !calm && rnd(5) == 0 ? 300 : sizeof(sv.signon_buf);
	for (i = 0;i < 40;i++)
		if (rnd(4))
			sv.lightstyles[i][0] = 'a' + i % 26, sv.lightstyles[i][1] = i & 1 ? 'm' : 0;

#define X(name, normal) setcvar(&name, normal);
	CVARS(X)
#undef X
	sv_autodemo_perclient_nameformat.string = "%Y";
	for (i = 0;i < cvars;i++)
		any_cvar();

	// models
	memset(testmodels, 0, sizeof(testmodels));
	for (i = 0;i < MODELS;i++)
	{
		model_t *m = testmodels + i;
		float r = range(8, 100);
		dpsnprintf(m->name, sizeof(m->name), i == 1 ? "maps/test.bsp" : i < 6 ? "*%i" : "models/%i.md3", i);
		m->type = i < 6 ? mod_brushq3 : i == 7 ? mod_null : mod_alias;
		m->effects = rnd(4) ? 0 : EF_ROTATE;
		for (j = 0;j < 3;j++)
		{
			m->normalmins[j] = -range(1, r); m->normalmaxs[j] = range(1, r);
			m->yawmins[j] = -r * 1.4f; m->yawmaxs[j] = r * 1.4f;
			m->rotatedmins[j] = -r * 1.7f; m->rotatedmaxs[j] = r * 1.7f;
		}
		if (i < 9 && i != 4)
			m->brush.TraceLineOfSight = test_lineofsight;
		if (i && i != 9)
			sv.models[i] = m;
		if (i > 1)
			dpsnprintf(sv.model_precache[i], sizeof(sv.model_precache[i]), i < 6 ? "*%i" : "models/%i.md3", i);
	}
	strcpy(sv.sound_precache[1], "sound/hit.wav");
	if (calm || rnd(8))
	{
		sv.worldmodel = sv.models[1];
		if (calm || rnd(6)) sv.worldmodel->brush.FatPVS = test_fatpvs;
		if (calm || rnd(6)) sv.worldmodel->brush.BoxTouchingPVS = test_boxtouchingpvs;
		if (calm || rnd(6)) sv.worldmodel->brush.FindBoxClusters = test_findboxclusters;
		if (!calm && rnd(6) == 0) sv.worldmodel->brush.TraceLineOfSight = NULL;
	}

	// every field and global has 3 numbers, in random order
	for (k = 0;k < 2;k++)
	{
		int n = k ? NUMGLOBALS : NUMFIELDS, *offsets = k ? (int *)&prog->globaloffsets : (int *)&prog->fieldoffsets;
		for (i = 0;i < n;i++)
			perm[i] = i;
		for (i = n - 1;i > 0 && !calm;i--)
		{
			int t = perm[j = rnd(i + 1)];
			perm[j] = perm[i];
			perm[i] = t;
		}
		for (i = 0;i < n;i++)
			offsets[i] = perm[i] * 3 + (k ? GLOBALS_AT : 0);
	}
	prog->entityfields = NUMFIELDS * 3;
	prog->numglobals = GLOBALS_AT + NUMGLOBALS * 3 + 16;
	// 16 in a row
	prog->globaloffsets.parm1 = GLOBALS_AT + NUMGLOBALS * 3;
	prog->globals.fp = (prvm_vec_t *)(calloc)(prog->numglobals, sizeof(prvm_vec_t));
	prog->funcoffsets.ClientConnect = 201;
	prog->funcoffsets.ClientDisconnect = 202;
	prog->funcoffsets.PutClientInServer = 203;
	prog->funcoffsets.RestoreGame = rnd(2) ? 204 : 0;
	prog->funcoffsets.SV_ParseClientCommand = rnd(3) ? 205 : 0;
	prog->funcoffsets.SV_PlayerPhysics = rnd(2) ? 206 : 0;
	prog->funcoffsets.SetNewParms = 207;
	prog->funcoffsets.SetChangeParms = 208;
	PRVM_serverglobalstring(SV_InitCmd) = 9001;
	prog->filecrc = 4711;
	prog->ExecuteProgram = test_execute;
	prog->error_cmd = test_error;
	prog->limit_edicts = LIMIT;
	prog->edicts = (prvm_edict_t *)(calloc)(LIMIT, sizeof(prvm_edict_t));
	resize(prog, max(entities + 4, 12));
	prog->num_edicts = entities;
	if (setjmp(errorjump))
		return;
	for (i = 0;i < entities;i++)
	{
		prvm_edict_t *e = prog->edicts + i;
		e->free = i > CLIENTS && rnd(20) == 0;
		for (j = 0;j < CHANGES;j++)
			change(prog, e, j);
		if (!calm && s % 20 == 7)
		{
			// many that can be in the way
			EF(solid) = SOLID_BSP;
			EF(modelindex) = 2 + i % 2;
			EF(alpha) = EF(effects) = 0;
		}
		if (calm)
		{
			// as in a match
			e->free = false;
			EF(modelindex) = 2 + rnd(MODELS - 2);
			ES(model) = 3;
			EF(alpha) = 0;
			EF(effects) = 0;
			ED(nodrawtoclient) = ED(drawonlytoclient) = ED(viewmodelforclient) = ED(tag_entity) = 0;
			EN(customizeentityforclient) = rnd(20) ? 0 : 1;
			EN(camera_transform) = 0;
			EN(SendEntity) = rnd(2);
			EF(solid) = rnd(10) ? SOLID_TRIGGER : SOLID_BSP;
			EF(movetype) = i <= CLIENTS ? MOVETYPE_WALK : MOVETYPE_TOSS;
			EF(health) = 100;
		}
	}
	memset(prog->edicts[0].fields.fp, 0, prog->entityfields * 4);
	for (i = 0;i < CLIENTS;i++)
	{
		if (!calm && rnd(4) == 0)
			continue;
		newconn(i);
		SV_ConnectClient(i, !calm && rnd(6) == 0 ? NULL : conns + i);
		if (!calm && rnd(3) == 0)
			continue;
		host_client = clients + i;
		for (j = 0;j < CHANGES;j++)
			if (j != 44 && (!calm || j != 29))
				change(prog, host_client->edict, j);
		host_client->prespawned = host_client->spawned = host_client->begun = host_client->clientconnectcalled = true;
		host_client->sendsignon = 0;
		SZ_Clear(&conns[i].message);
	}
	dump(prog);
}

/// One frame of the server, a message, or direct calls. What happened is in the log.
void T(frame)(int kind)
{
	prvm_prog_t *prog = SVVM_prog;
	int i;
	numlogged = 0;
	depth = 0;
	traces = 0;
	tracemode = rnd(7);
	if (setjmp(errorjump))
	{
		// Host_Error would end the server; here it goes on without what may have caused it
		for (i = 0;i < prog->max_edicts;i++)
		{
			prvm_edict_t *e = prog->edicts + i;
			if ((unsigned)ED(tag_entity) >= (unsigned)prog->max_edicts) ED(tag_entity) = 0;
			if ((unsigned)ED(dmg_inflictor) >= (unsigned)prog->max_edicts) ED(dmg_inflictor) = 0;
		}
		dump(prog);
		SZ_Clear(&sv.signon);
		SZ_Clear(&sv.datagram);
		SZ_Clear(&sv.reliable_datagram);
		return;
	}
	host.realtime += range(0, 0.1);
	sv.time += range(0, 0.1);
	sv.frametime = rnd(4) ? 0.05 : range(0, 0.2);
	for (i = 0;i < prog->num_edicts / 4;i++)
		change(prog, prog->edicts + anyedict(prog), rnd(CHANGES));
	for (i = 0;i < 6;i++)
		change_client(prog, svs.clients + rnd(CLIENTS));
	if (rnd(40) == 0)
	{
		sv.particleeffectnamesloaded = false;
		FORGET();
	}
	switch (kind)
	{
	case 0: any_event(prog); SV_SendClientMessages(); break;
	case 1: for (i = 0;i < 4;i++) read_message(prog); break;
	case 2: direct_calls(prog); break;
	case 3: for (i = 0;i < 12;i++) any_event(prog); break;
	case 4: for (i = 0;i < 4;i++) connections(prog); break;
	case 5: many_names(prog, 300); break;
	case 6: sv.state = ss_loading; many_names(prog, 8400); put(sv.model_precache[MAX_MODELS - 1][0]); put(sv.sound_precache[MAX_SOUNDS - 1][0]); break;
	}
	dump(prog);
}

const unsigned int *T(log)(int *n) { *n = numlogged; return logged; }

/// kind 0: messages to all clients, 1: messages from them, 2: player movement, 3: sounds, 4: as 0 without traces, 5: to one client
void T(bench)(int kind, int n)
{
	prvm_prog_t *prog = SVVM_prog;
	static unsigned char data[NET_MAXMESSAGE];
	int i;
	quiet = true;
	if (setjmp(errorjump))
		return;
	memset(&sv_message, 0, sizeof(sv_message));
	sv_message.data = data;
	sv_message.maxsize = sizeof(data);
	host_client = svs.clients;
	if (kind == 1)
	{
		for (i = 1;i <= 4;i++)
			write_move(prog, &sv_message, host_client, i);
		MSG_WriteByte(&sv_message, clc_ackframe);
		MSG_WriteLong(&sv_message, 1);
	}
	if (kind == 4 || kind == 5)
		setcvar(&sv_cullentities_trace, 0);
	if (kind == 5)
		for (i = 1;i < CLIENTS;i++)
			svs.clients[i].active = false;
	if (kind == 2)
	{
		prvm_edict_t *e = host_client->edict;
		prog->funcoffsets.SV_PlayerPhysics = 0;
		host_client->cmd.receivetime = sv.time;
		host_client->cmd.forwardmove = 360;
		host_client->cmd.viewangles[1] = 30;
		EF(movetype) = MOVETYPE_WALK;
		EF(waterlevel) = 0;
		EF(flags) = 0;
	}
	for (i = 0;i < n;i++)
	{
		host.realtime += 0.0139;
		sv.time += 0.0139;
		switch (kind)
		{
		case 0: case 4: case 5: SV_SendClientMessages(); break;
		case 1: sv_message.readcount = 0; sv_message.badread = false; host_client->movesequence = 0; SV_ReadClientMessage(); break;
		case 2: SV_PlayerPhysics(); break;
		case 3: SV_StartSound(prog->edicts + 1 + i % 50, 1, "models/13.md3", 255, 1, false, 1); break;
		}
	}
}
