// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// Behind cl_parse.c and cl_demo.c: an engine that only logs, a file system in memory, and drivers that feed the code
// above with random messages, downloads and demos. difftest/clparse.rs compiles all of it twice, as the original C
// (clpref_*) and with the Rust port (clpxrs_*); the logs of a driver must be the same. No sockets, no files.

#undef snprintf
#undef vsnprintf
#undef sprintf
#undef strcpy
#undef strcat
#undef strncpy
#include <stdio.h>
#include <setjmp.h>

// ---- the log

static char logbuf[1 << 26];
static size_t loglen;
static int quiet; // for the benchmarks
int clp_verbose; // after a difference the test runs again with this: every 64 bytes of the state that aren't zero
size_t clp_log_take(const char **p) { size_t n = loglen; *p = logbuf; loglen = 0; return n; }
static void putlog(const char *s, size_t n)
{
	if (quiet) return;
	if (loglen + n > sizeof(logbuf) && clp_verbose) return;
	if (loglen + n > sizeof(logbuf)) { fprintf(stderr, "log full\n"); abort(); }
	memcpy(logbuf + loglen, s, n);
	loglen += n;
}
static void vlog(const char *f, va_list a)
{
	static char b[70000]; int n; char *w;
	if (quiet) return;
	n = vsnprintf(b, sizeof(b), f, a);
	n = n < (int)sizeof(b) ? n : (int)sizeof(b) - 1;
	// the source line of a warning
	if ((w = strstr(b, ": src string unterminated"))) { char *c = w; while (c > b && c[-1] >= '0' && c[-1] <= '9') c--; memmove(c, w, strlen(w) + 1); n = strlen(b); }
	// 0 / 0: the sign is up to the compiler
	for (w = b; (w = strstr(w, " -nan")); w++) { memmove(w + 1, w + 2, b + n - (w + 2) + 1); n--; }
	// the prefix in __func__
	for (w = b; (w = strstr(w, "clp")); w++)
		if (!strncmp(w, "clpref_", 7) || !strncmp(w, "clpxrs_", 7)) { memmove(w, w + 7, b + n - (w + 7) + 1); n -= 7; }
	putlog(b, n);
}
static void L(const char *f, ...) { va_list a; va_start(a, f); vlog(f, a); va_end(a); putlog("\n", 1); }

// ---- memory: two pools in one arena, always handed out in the same order, so a pointer is the same number in both
// copies once the arena's start is taken away

#define LEVELSIZE (192 << 20)
#define ARENASIZE (LEVELSIZE + (24 << 20))
static unsigned char arena[ARENASIZE] __attribute__((aligned(64)));
static size_t levelused, permused = LEVELSIZE, permstart;
static netconn_t connection;
struct qfile_s { char name[MAX_OSPATH]; unsigned char *data; size_t size, room, at; };
static struct qfile_s files[8], nofile;
static size_t normal(size_t v)
{
	if (v - (size_t)&connection < sizeof(connection)) return 0x3000000000ULL;
	if (v - (size_t)files < sizeof(files)) return v - (size_t)files + 0x4000000000ULL;
	if (v == (size_t)&nofile) return 0x5000000000ULL;
	if (v - (size_t)arena < ARENASIZE) return v - (size_t)arena + 0x1000000000ULL;
	if (v - (size_t)&cl < sizeof(cl)) return v - (size_t)&cl + 0x2000000000ULL;
	return v;
}
static unsigned long long hashof(const void *p, size_t n)
{
	const unsigned char *b = p; unsigned long long h = 1469598103934665603ULL; size_t v, zeros = 0;
	// (most of the state is zero)
	static const unsigned char zero[64];
	for (; n >= 64; n -= 64, b += 64)
	{
		int i;
		if (!memcmp(b, zero, 64)) { zeros++; continue; }
		h = (h ^ zeros) * 0x9E3779B97F4A7C15ULL; h ^= h >> 29;
		for (i = 0; i < 64; i += 8) { memcpy(&v, b + i, 8); h = (h ^ normal(v)) * 0x9E3779B97F4A7C15ULL; h ^= h >> 29; }
	}
	h = (h ^ zeros) * 0x9E3779B97F4A7C15ULL; h ^= h >> 29;
	for (; n >= 8; n -= 8, b += 8) { memcpy(&v, b, 8); h = (h ^ normal(v)) * 0x9E3779B97F4A7C15ULL; h ^= h >> 29; }
	for (; n; n--, b++) h = (h ^ *b) * 1099511628211ULL;
	return h;
}
static void S(const char *what, const void *data, size_t n)
{
	if (quiet) return;
	L("%s %zu %016llx", what, n, hashof(data, n));
	if (clp_verbose)
	{
		static const unsigned char zero[64]; size_t i, j, v;
		for (i = 0; i + 64 <= n; i += 64)
			if (memcmp((char *)data + i, zero, 64))
			{
				L(" %s+%zu:", what, i); loglen--;
				for (j = 0; j < 64; j += 8) { memcpy(&v, (char *)data + i + j, 8); L(" %zx", normal(v)); loglen--; }
				L("%s", "");
			}
	}
}

void *_Mem_Alloc(mempool_t *pool, void *data, size_t size, size_t alignment, const char *filename, int fileline)
{
	size_t *used = pool == cls.levelmempool ? &levelused : &permused, at = (*used + 31) & ~(size_t)15;
	if (!size) return NULL; // as the engine's
	// (the size stands in front; 128 bytes more, so that nothing near the end is anybody else's)
	*used = at + size + 128;
	if (*used > (pool == cls.levelmempool ? LEVELSIZE : ARENASIZE)) { fprintf(stderr, "arena full\n"); abort(); }
	memset(arena + at, 0, size + 128);
	L("alloc %zu %zu", at, size);
	return arena + at;
}
void _Mem_Free(void *data, const char *filename, int fileline) { L("free %zx", normal((size_t)data)); }
void _Mem_CheckSentinelsGlobal(const char *filename, int fileline) { L("sentinels"); }

// ---- random numbers: one row for the driver, one for the stand-ins (so a missing call shows)

static unsigned long long rnga, rngb;
static unsigned nexta(void) { rnga = rnga * 6364136223846793005ULL + 1442695040888963407ULL; return rnga >> 33; }
static unsigned nextb(void) { rngb = rngb * 6364136223846793005ULL + 1442695040888963407ULL; return rngb >> 33; }
static int R(int n) { return nexta() % n; }
int fake_rand(void) { int r = nextb() & RAND_MAX; L("rand %i", r); return r; }

// ---- the engine

client_state_t cl; client_static_t cls; server_t sv; host_static_t host; sys_t sys; r_refdef_t r_refdef;
gamemode_t gamemode; keydest_t key_dest; int key_consoleactive; unsigned int scr_con_current; qbool vid_activewindow;
char engineversion[128] = "engine", cl_connect_status[MAX_QPATH], com_token[MAX_INPUTLINE];
static mempool_t *temppool = (mempool_t *)8;
mempool_t *tempmempool = (mempool_t *)8, *zonemempool = (mempool_t *)16;
sizebuf_t cl_message; char cl_readstring[MAX_INPUTLINE];
static unsigned char messagedata[NET_MAXMESSAGE], replydata[1 << 20];
entity_state_t defaultstate; unsigned char palette_rgb[256][3];
prvm_prog_t prvm_prog_list[PRVM_PROG_MAX];
static cmd_state_t commands; cmd_state_t *cmd_local = &commands;
static void toggle(int mode) { } static void newmap(void) { }
void (*MR_ToggleMenu) (int mode) = toggle; void (*MR_NewMap) (void) = newmap;

static cvar_t *cvarlist[256]; static int cvarcount;
static void set(cvar_t *v, const char *s) { v->string = strdup(s); v->value = atof(s); v->integer = (int)v->value; }
#define CVARS X(bgmvolume, "1") X(cl_autodemo, "0") X(cl_autodemo_delete, "0") X(cl_autodemo_nameformat, "auto") X(cl_bottomcolor, "3") X(cl_topcolor, "4") X(cl_lerpexcess, "0") \
	X(cl_name, "me") X(cl_playermodel, "models/me.md3") X(cl_playerskin, "") X(cl_pmodel, "0") X(cl_rate, "20000") X(cl_rate_burstsize, "1024") X(cl_shownet, "0") X(cl_startdemos, "1") \
	X(cmdline, "game") X(con_chatsound_team_file, "sound/misc/talk2.wav") X(csqc_progcrc, "-1") X(csqc_progname, "csprogs.dat") X(csqc_progsize, "-1") X(developer_extra, "0") \
	X(developer_memorydebug, "0") X(snd_initialized, "1") X(vid_vsync, "0") X(cl_capturevideo, "0") X(cl_capturevideo_demo_stop, "0")
#define X(name, value) cvar_t name = {CF_CLIENT, #name, value, ""};
CVARS
#undef X
void Cvar_RegisterVariable(cvar_t *v) { v->defstring = v->string; set(v, v->defstring); cvarlist[cvarcount++] = v; }
void Cvar_SetQuick(cvar_t *v, const char *s) { L("set %s \"%s\"", v->name, s); set(v, s); }
void Cvar_SetValueQuick(cvar_t *v, float f) { char b[64]; snprintf(b, sizeof(b), "%.9g", f); Cvar_SetQuick(v, b); }
void Cvar_Callback(cvar_t *v) { L("callback %s", v->name); }

void Con_Printf(const char *f, ...) { va_list a; va_start(a, f); vlog(f, a); va_end(a); }
void Con_DPrintf(const char *f, ...) { va_list a; putlog("D:", 2); va_start(a, f); vlog(f, a); va_end(a); }
void Con_Print(const char *s) { L("P:%s", s); }
void Con_DPrint(const char *s) { L("DP:%s", s); }
void Log_Printf(const char *file, const char *f, ...) { va_list a; L("logfile %s", file); va_start(a, f); vlog(f, a); va_end(a); }
void Con_ClearNotify(void) { L("clearnotify"); }
void Sys_Print(const char *s, size_t n) { }
vec3_t vec3_origin;
static jmp_buf abortframe;
void Host_Error(const char *f, ...) { va_list a; va_start(a, f); L("Host_Error"); vlog(f, a); va_end(a); longjmp(abortframe, 1); }
void Sys_Error(const char *f, ...) { va_list a; va_start(a, f); L("Sys_Error"); vlog(f, a); va_end(a); longjmp(abortframe, 1); }
static double dirtytime;
double Sys_DirtyTime(void) { return dirtytime += 0.4 * (nextb() & 3); }
size_t Sys_TimeString(char *b, size_t n, const char *f) { return dpsnprintf(b, n, "%s-now", f); }
void Sys_AllowProfiling(qbool e) { L("profiling %i", e); }
static int parm_benchmark, parm_skipfirst; static char *argv[3] = {"x", "-benchmarkruns", "5"};
int Sys_CheckParm(const char *p)
{
	if (!strcmp(p, "-benchmark")) return parm_benchmark;
	if (!strcmp(p, "-benchmarkruns")) return parm_benchmark ? 1 : 0;
	if (!strcmp(p, "-benchmarkruns_skipfirst")) return parm_skipfirst;
	return 0;
}

#define MAXCOMMANDS 64
static struct { const char *name; xcommand_t f; } commandlist[MAXCOMMANDS]; static int commandcount;
void Cmd_AddCommand(unsigned flags, const char *name, xcommand_t f, const char *d) { commandlist[commandcount].name = name; commandlist[commandcount++].f = f; }
void Cmd_ExecuteString(cmd_state_t *cmd, const char *s, size_t n, cmd_source_t src, qbool lock) { L("execute %zu \"%s\" %i %i", n, s, src, lock); }
void Cbuf_AddText(cmd_state_t *cmd, const char *s) { L("addtext \"%s\"", s); }
void Cbuf_InsertText(cmd_state_t *cmd, const char *s) { L("inserttext \"%s\"", s); }
void Cbuf_Execute(cmd_buf_t *b) { L("cbuf_execute"); }
static void run(const char *name, int argc, const char *a1, const char *a2, const char *a3)
{
	int i;
	commands.argc = argc; commands.argv[0] = name; commands.argv[1] = a1; commands.argv[2] = a2; commands.argv[3] = a3; commands.null_string = "";
	L("> %s %s %s", name, argc > 1 ? a1 : "", argc > 2 ? a2 : "");
	for (i = 0; i < commandcount; i++)
		if (!strcmp(commandlist[i].name, name)) { commandlist[i].f(&commands); return; }
	fprintf(stderr, "no command %s\n", name); abort();
}
void CL_ForwardToServer(const char *s) { L("forward %s", s); if (cls.netcon) { MSG_WriteByte(&cls.netcon->message, clc_stringcmd); MSG_WriteString(&cls.netcon->message, s); } }
void CL_SetInfo(const char *key, const char *value, qbool a, qbool b, qbool c, qbool d) { L("setinfo %s %s %i%i%i%i", key, value, a, b, c, d); }

// files. Those that weren't written exist or not at random, except the ones the driver put there.
static struct qfile_s *file(const char *name) { int i; for (i = 0; i < 8; i++) if (!strcmp(files[i].name, name)) return files + i; return NULL; }
qfile_t *FS_OpenVirtualFile(const char *name, qbool q)
{
	struct qfile_s *f = file(name);
	L("open %s %i", name, q);
	if (f) f->at = 0;
	return f ? f : nextb() % 4 ? &nofile : NULL;
}
qfile_t *FS_OpenRealFile(const char *name, const char *mode, qbool q)
{
	struct qfile_s *f = file(name);
	L("open real %s %s", name, mode);
	if (!f) f = file("");
	if (!f) f = files;
	dpsnprintf(f->name, sizeof(f->name), "%s", name);
	f->size = f->at = 0;
	return f;
}
int FS_Close(qfile_t *f) { L("close %s", f->name); return 0; }
static void fwritten(struct qfile_s *f, const void *p, size_t n)
{
	if (f->at + n > f->room) { f->room = (f->at + n) * 2; f->data = realloc(f->data, f->room); }
	memcpy(f->data + f->at, p, n);
	f->at += n;
	if (f->size < f->at) f->size = f->at;
}
fs_offset_t FS_Write(qfile_t *f, const void *p, size_t n) { fwritten(f, p, n); return n; }
fs_offset_t FS_Read(qfile_t *f, void *p, size_t n)
{
	if (f->at >= f->size) return 0;
	if (n > f->size - f->at) n = f->size - f->at;
	memcpy(p, f->data + f->at, n);
	f->at += n;
	return n;
}
int FS_Getc(qfile_t *f) { unsigned char c; return FS_Read(f, &c, 1) == 1 ? c : EOF; }
int FS_Seek(qfile_t *f, fs_offset_t o, int whence)
{
	if (whence == SEEK_CUR) o += f->at;
	if (o < 0 || o > (fs_offset_t)f->size) return -1;
	f->at = o;
	return 0;
}
int FS_Printf(qfile_t *f, const char *format, ...) { char b[256]; va_list a; int n; va_start(a, format); n = vsnprintf(b, sizeof(b), format, a); va_end(a); fwritten(f, b, n); return n; }
void FS_RemoveOnClose(qfile_t *f) { L("remove on close"); }
unsigned char *FS_LoadFile(const char *name, mempool_t *pool, qbool q, fs_offset_t *size)
{
	struct qfile_s *f = file(name); unsigned char *d;
	*size = 0;
	if (!f) return NULL;
	d = Mem_Alloc(pool, f->size + 1);
	memcpy(d, f->data, f->size);
	*size = f->size;
	return d;
}
qbool FS_WriteFile(const char *name, const void *data, fs_offset_t n) { L("write file %s %lli", name, (long long)n); S("file", data, n); return true; }
static int wantcrc; static size_t wantsize; // the next FS_CRCFile finds what was just downloaded
int FS_CRCFile(const char *name, size_t *size)
{
	int crc = nextb() & 65535; size_t n = nextb() % 2 ? nextb() % 3000 : 0;
	if (nextb() % 4 == 0) { crc = wantcrc; n = wantsize; }
	L("crcfile %s = %i %zu", name, crc, n);
	if (size) *size = n;
	return crc;
}
const char *FS_FileExists(const char *name) { int y = nextb() % 3; L("exists %s %i", name, y); return y ? "somewhere" : NULL; }
const char *FS_FileExtension(const char *in) { const char *s = strrchr(in, '/'), *d = strrchr(in, '.'); return !d || d < s ? "" : d + 1; }
void FS_StripExtension(const char *in, char *out, size_t n) { const char *e = FS_FileExtension(in); dpsnprintf(out, n, "%s", in); if (*e && (size_t)(e - 1 - in) < n) out[e - 1 - in] = 0; }
void FS_DefaultExtension(char *path, const char *e, size_t n) { if (!*FS_FileExtension(path)) dp_strlcat(path, e, n); }
qbool FS_HasZlib(void) { return true; }
int FS_CheckNastyPath(const char *p, qbool g) { return strstr(p, "..") != NULL; }
void FS_Rescan(void) { L("rescan"); }
void FS_UnloadPacks_dlcache(void) { L("unload dlcache"); }
qbool FS_ChangeGameDirs(int n, const char **dirs, qbool f) { L("gamedirs %i %s %i", n, dirs[0], f); return nextb() % 32 != 0; }
// "inflates" by writing everything twice
unsigned char *FS_Inflate(const unsigned char *d, size_t n, size_t *out, mempool_t *pool)
{
	unsigned char *o;
	L("inflate %zu", n);
	*out = 0;
	if (nextb() % 4 == 0) return NULL;
	o = Mem_Alloc(pool, 2 * n);
	memcpy(o, d, n); memcpy(o + n, d, n);
	*out = 2 * n;
	return o;
}

static void draw(entity_render_t *ent) { }
static model_t *models; static struct fakesound { long x[4]; } *sounds; // in the arena
static unsigned namehash(const char *s) { unsigned h = 5; while (*s) h = h * 33 + *s++; return h; }
model_t *Mod_FindName(const char *name, const char *parent) { model_t *m = models + namehash(name) % 32; L("findname %s %s", name, parent ? parent : "-"); dpsnprintf(m->name, sizeof(m->name), "%s", name); return m; }
model_t *Mod_ForName(const char *name, qbool crash, qbool disk, const char *parent)
{
	model_t *m;
	L("forname %i%i", crash, disk);
	m = Mod_FindName(name, parent);
	m->Draw = nextb() % 4 ? (void *)draw : NULL;
	m->brush.qw_md4sum2 = namehash(name);
	return strstr(name, "missing") && cls.protocol != PROTOCOL_QUAKEWORLD ? NULL : m;
}
void Mod_ClearUsed(void) { L("mod_clearused"); } void Mod_PurgeUnused(void) { L("mod_purge"); } void Mod_FreeQ3Shaders(void) { L("mod_freeq3"); }
model_t *CL_GetModelByIndex(int i) { L("getmodel %i", i); return i > 0 && i < MAX_MODELS ? cl.model_precache[i] : NULL; }
sfx_t *S_PrecacheSound(const char *name, qbool complain, qbool level) { L("precache %s %i%i", name, complain, level); return strstr(name, "missing") ? NULL : (sfx_t *)(sounds + namehash(name) % 32); }
qbool S_IsSoundPrecached(const sfx_t *s) { return nextb() & 1; }
static void V(const char *w, const float *v) { if (v) { L(" %s %a %a %a", w, v[0], v[1], v[2]); if (!quiet) loglen--; } }
#define P(p) normal((size_t)(p))
void S_ClearUsed(void) { L("s_clearused"); } void S_PurgeUnused(void) { L("s_purge"); } void S_StopAllSounds(void) { L("s_stopall"); }
void S_StopSound(int e, int c) { L("stopsound %i %i", e, c); } void S_PauseGameSounds(qbool p) { L("pausesounds %i", p); }
int S_StartSound(int e, int c, sfx_t *s, vec3_t o, float v, float a) { V("start", o); L(" sound %i %i %zx %a %a", e, c, P(s), v, a); return 0; }
int S_StartSound_StartPosition_Flags(int e, int c, sfx_t *s, vec3_t o, float v, float a, float st, int f, float sp) { V("startsound", o); L(" %i %i %zx %a %a %a %i %a", e, c, P(s), v, a, st, f, sp); return 0; }
void S_StaticSound(sfx_t *s, vec3_t o, float v, float a) { V("static", o); L(" sound %zx %a %a", P(s), v, a); }
void CDAudio_Play(int t, qbool l) { L("cd %i %i", t, l); } void CDAudio_Pause(void) { L("cd pause"); } void CDAudio_Resume(void) { L("cd resume"); }
void CL_ParticleEffect(int e, float n, const vec3_t a, const vec3_t b, const vec3_t c, const vec3_t d, entity_t *ent, int color)
{ V("effect", a); V("", b); V("", c); V("", d); L(" %i %a %zx %i", e, n, P(ent), color); }
void CL_ParticleTrail(int e, float n, const vec3_t a, const vec3_t b, const vec3_t c, const vec3_t d, entity_t *ent, int color, qbool dl, qbool sp, float t1[4], float t2[4], float fade)
{ V("trail", a); V("", b); V("", c); V("", d); L(" %i %a %zx %i %i%i %zx %zx %a", e, n, P(ent), color, dl, sp, P(t1), P(t2), fade); }
void CL_ParticleCube(const vec3_t a, const vec3_t b, const vec3_t d, int n, int color, vec_t g, vec_t r) { V("cube", a); V("", b); V("", d); L(" %i %i %a %a", n, color, g, r); }
void CL_ParticleRain(const vec3_t a, const vec3_t b, const vec3_t d, int n, int color, int type) { V("rain", a); V("", b); V("", d); L(" %i %i %i", n, color, type); }
void CL_ParticleExplosion(const vec3_t o) { V("explosion", o); L("%s", ""); } void CL_ParticleExplosion2(const vec3_t o, int s, int l) { V("explosion2", o); L(" %i %i", s, l); }
void CL_AllocLightFlash(entity_render_t *ent, matrix4x4_t *m, float a, float b, float c, float d, float e, float f, char *t, int st, int sh, vec_t g, vec_t h, vec_t i, vec_t j, vec_t k, int fl)
{ V("light", m->m[0]); L(" %zx %a %a %a %a %a %a %zx %i %i %a %a %a %a %a %i", P(ent), a, b, c, d, e, f, P(t), st, sh, g, h, i, j, k, fl); }
void CL_FindNonSolidLocation(const vec3_t in, vec3_t out, vec_t r) { V("nonsolid", in); L(" %a", r); VectorCopy(in, out); if (nextb() & 1) out[nextb() % 3] += r; }
void CL_Effect(vec3_t o, model_t *m, int s, int n, float r) { V("cl_effect", o); L(" %zx %i %i %a", P(m), s, n, r); }
void CL_UpdateRenderEntity(entity_render_t *e) { S("render", e, sizeof(*e)); }
void Matrix4x4_CreateFromQuakeEntity(matrix4x4_t *o, double x, double y, double z, double p, double w, double r, double s) { memset(o, 0, sizeof(*o)); o->m[0][0] = x; o->m[0][1] = y; o->m[0][2] = z; o->m[1][0] = p; o->m[1][1] = w; o->m[1][2] = r; o->m[2][0] = s; }
void Matrix4x4_CreateTranslate(matrix4x4_t *o, double x, double y, double z) { memset(o, 0, sizeof(*o)); o->m[0][0] = x; o->m[0][1] = y; o->m[0][2] = z; }
void CL_ParseParticleEffect(void) { vec3_t o; MSG_ReadVector(&cl_message, o, cls.protocol); MSG_ReadLong(&cl_message); MSG_ReadByte(&cl_message); L("parse particle %i", cl_message.readcount); }
void V_ParseDamage(void) { vec3_t o; MSG_ReadShort(&cl_message); MSG_ReadVector(&cl_message, o, cls.protocol); L("parse damage %i", cl_message.readcount); }
void SHOWLMP_decodehide(void) { MSG_ReadString(&cl_message, cl_readstring, sizeof(cl_readstring)); L("hidelmp"); }
void SHOWLMP_decodeshow(void) { MSG_ReadString(&cl_message, cl_readstring, sizeof(cl_readstring)); MSG_ReadString(&cl_message, cl_readstring, sizeof(cl_readstring)); MSG_ReadShort(&cl_message); L("showlmp"); }
#define READER(name, bytes) { int i; L("%s %i", name, cl_message.readcount); for (i = 0; i < (bytes); i++) MSG_ReadByte(&cl_message); }
void EntityFrameQuake_ReadEntity(int bits) READER("quake entity", bits & 7)
void EntityFrameQuake_ISeeDeadEntities(void) { L("deadentities"); }
void EntityFrame_CL_ReadFrame(void) READER("frame", 5) void EntityFrame4_CL_ReadFrame(void) READER("frame4", 6) void EntityFrame5_CL_ReadFrame(void) READER("frame5", 7)
void EntityFrameQW_CL_ReadFrame(qbool delta) READER("frameqw", 2 + delta)
void CSQC_ReadEntities(void) READER("csqc", 3)
void EntityStateQW_ReadPlayerUpdate(void) { int i = MSG_ReadByte(&cl_message) & 31; L("player %i", i); cl.entities_active[i + 1] = true; cl.entities[i + 1].state_current.active = true; }
void CL_UpdateMoveVars(void) { L("movevars"); }
void SCR_CenterPrint(const char *s) { L("center \"%s\"", s); } int R_SetSkyBox(const char *s) { L("sky \"%s\"", s); return 1; }
void SCR_PushLoadingScreen(const char *s, float f) { L("push %s %a", s, f); } void SCR_PopLoadingScreen(qbool r) { L("pop %i", r); } void SCR_BeginLoadingPlaque(qbool s) { L("plaque %i", s); }
qbool CL_VM_Event_Sound(int s, float v, int c, float a, int e, vec3_t o, int f, float sp)
{ V("vm_sound", o); L(" %i %a %i %a %i %i %a", s, v, c, a, e, f, sp); if (nextb() % 8 == 0) cl.sound_precache[s] = (sfx_t *)sounds; return nextb() % 8 == 0; }
qbool CL_VM_Parse_TempEntity(void) { L("vm_te %i", cl_message.readcount); return !quiet && nextb() % 64 == 0; }
void CL_VM_Parse_StuffCmd(const char *s, size_t n) { L("stuff %zu \"%s\"", n, s); } void CL_VM_Parse_CenterPrint(const char *s, size_t n) { L("vm_center %zu \"%s\"", n, s); }
void CSQC_AddPrintText(const char *s, size_t n) { L("print %zu \"%s\"", n, s); }
void CL_VM_UpdateIntermissionState(int i) { L("intermission %i", i); } void CSQC_UpdateNetworkTimes(double n, double o) { L("times %a %a", n, o); }
void CL_VM_Init(void) { L("vm_init"); }
void World_SetSize(world_t *w, const char *name, const vec3_t a, const vec3_t b, prvm_prog_t *prog) { V("world", a); V("", b); L(" %s", name); } void World_Start(world_t *w) { L("world_start"); }
void R_Modules_NewMap(void) { L("newmap"); } void FOG_clear(void) { L("fog_clear"); } void CL_Locs_Reload_f(cmd_state_t *cmd) { L("locs"); }
void Curl_CancelAll(void) { L("curl_cancel"); } qbool Curl_Have_forthismap(void) { return nextb() % 8 == 0; } void Curl_Register_predownload(void) { L("curl_predownload"); }
void Collision_Cache_Reset(qbool r) { L("collision_reset"); } void CL_VideoStop(void) { L("videostop"); }
int NetConn_IsLocalGame(void) { return nextb() & 1; } void NetConn_UpdateSockets(void) { L("sockets"); }
void NetConn_ClientFrame(void) { L("clientframe"); }
int NetConn_SendUnreliableMessage(netconn_t *c, sizebuf_t *d, protocolversion_t p, int rate, int burst, qbool q) { L("send %i %i %i %i", p, rate, burst, q); S("sent", d->data, d->cursize); return 0; }
qbool COM_ParseToken_Simple(const char **d, qbool a, qbool b, qbool c) { return false; }
void SZ_HexDumpToConsole(const sizebuf_t *b) { S("hexdump", b->data, b->cursize); }

// as in cl_main.c, with smaller lists
void CL_ClearState(void)
{
	int i;
	levelused = 0;
	memset(&cl, 0, sizeof(cl));
	cl.mviewzoom[0] = cl.mviewzoom[1] = 1;
	cl.statsf = (float *)cl.stats;
	cl.max_entities = 256; cl.max_static_entities = 32; cl.max_beams = 6; cl.max_lightstyle = 64;
	cl.entities = Mem_Alloc(cls.levelmempool, cl.max_entities * sizeof(entity_t));
	cl.entities_active = Mem_Alloc(cls.levelmempool, MAX_EDICTS);
	cl.static_entities = Mem_Alloc(cls.levelmempool, cl.max_static_entities * sizeof(entity_t));
	cl.beams = Mem_Alloc(cls.levelmempool, cl.max_beams * sizeof(beam_t));
	cl.lightstyle = Mem_Alloc(cls.levelmempool, cl.max_lightstyle * sizeof(lightstyle_t));
	for (i = 0; i < cl.max_entities; i++)
		cl.entities[i].state_baseline = cl.entities[i].state_previous = cl.entities[i].state_current = defaultstate;
	cl.entities[0].state_current.active = true;
}
void CL_DisconnectEx(qbool kicked, const char *f, ...)
{
	va_list a;
	L("disconnect %i", kicked);
	if (f) { va_start(a, f); vlog(f, a); va_end(a); L("%s", ""); }
	cl.parsingtextexpectingpingforscores = 0;
	cl.worldmodel = NULL;
	CL_Parse_ErrorCleanUp();
	if (cls.demoplayback) CL_StopPlayback();
	else if (cls.netcon) { if (cls.demorecording) CL_Stop_f(cmd_local); cls.netcon = NULL; }
	cls.state = ca_disconnected;
	cls.signon = 0;
	cls.demoplayback = cls.timedemo = cls.demopaused = false;
}
void CL_Disconnect(void) { CL_DisconnectEx(false, NULL); }

static void message(const unsigned char *data, int n);

// ---- the state

static int steps;
static void logstate(void)
{
	const char *skip = (char *)cl.model_precache; size_t before = skip - (char *)&cl;
	const char *after = (char *)&cl.sound_name[MAX_SOUNDS]; int i;
	if (quiet) return;
	_Static_assert(offsetof(client_state_t, sound_name) - offsetof(client_state_t, model_precache) < 2 * MAX_MODELS * MAX_QPATH, "the big arrays");
	L("read %i/%i %i signon %i state %i proto %i time %a", cl_message.readcount, cl_message.cursize, cl_message.badread, cls.signon, cls.state, cls.protocol, cl.time);
	S("cl", &cl, before);
	S("cl2", after, (char *)&cl + sizeof(cl) - after);
	S("cls", &cls, sizeof(cls));
	S("text", cl_readstring, strlen(cl_readstring) + 1);
	if (cl.scores) S("scores", cl.scores, cl.maxclients * sizeof(*cl.scores));
	if (cl.entities)
	{
		S("beams", cl.beams, cl.max_beams * sizeof(beam_t));
		S("styles", cl.lightstyle, cl.max_lightstyle * sizeof(lightstyle_t));
		S("entities", cl.entities, 40 * sizeof(entity_t));
		S("active", cl.entities_active, 64);
		for (i = max(0, cl.num_static_entities - 2); i < cl.num_static_entities; i++) S("static", cl.static_entities + i, sizeof(entity_t));
	}
	if (++steps % 16 == 0 || clp_verbose)
	{
		S("lists", skip, after - skip);
		S("level", arena, levelused);
	}
	S("replies", replydata, connection.message.cursize);
	for (i = 0; i < 8; i++) if (files[i].name[0]) S(files[i].name, files[i].data, files[i].size);
	if (cls.qw_downloadmemory) S("download", cls.qw_downloadmemory, cls.qw_downloadmemorycursize);
	SZ_Clear(&connection.message);
}

// Runs `f` as a frame of the host does, with the clean-up after an error.
static void frame(void (*f)(void))
{
	if (!setjmp(abortframe)) f();
	else
	{
		logstate();
		CL_Parse_DumpPacket();
		CL_Parse_ErrorCleanUp();
		// (the engine always disconnects here; that would leave few messages for a level that is only half set up)
		if (!cl.scores) CL_Disconnect();
	}
	logstate();
}

// ---- the messages

static unsigned char gendata[NET_MAXMESSAGE]; static sizebuf_t gen;
static void b(int v) { MSG_WriteByte(&gen, v); } static void s(int v) { MSG_WriteShort(&gen, v); } static void l(int v) { MSG_WriteLong(&gen, v); }
static void f(float v) { MSG_WriteFloat(&gen, v); }
static void z(const char *t) { MSG_WriteString(&gen, t); }
static int byte(void) { return R(3) ? R(256) : R(4); }
static float number(void) { return R(4) ? (R(16384) - 8192) * 0.25f : R(8) ? R(100) * 0.01f : -1e30f * R(3); }
static void c(int n) { while (n--) MSG_WriteCoord(&gen, number(), cls.protocol); }
static void v(int n) { c(3 * n); }
static void a(int n) { while (n--) MSG_WriteAngle(&gen, R(720) - 360, cls.protocol); }
static int entity(void) { return R(8) ? R(30) : R(8) ? R(1000) : R(8) ? 32768 + R(32768) : R(32768); }
static int client(void) { return cl.maxclients > 0 && R(60) ? R(cl.maxclients) : byte(); }
static const char *word(void)
{
	static const char *words[] = {"", "maps/dm1.bsp", "progs/player.mdl", "progs/spike.mdl", "progs/flag.mdl", "progs/s_explod.spr", "*1", "*2", "sound", "missing.wav", "missing.mdl", "misc/talk.wav", "base", "%s%n", "a\nb", "\1\2\2x", "Bob", "Eve", "csprogs.dat", "x.pk3", "\1hi", "models/x.md3", "name", "team", "red", "1", "13", "teamplay", "skin", "*spectator", "topcolor", "bottomcolor", "a\\b", "4000000000"};
	static char t[2][1500]; static int which;
	char *o = t[which ^= 1]; int i, n;
	if (R(12)) return words[R(sizeof(words) / sizeof(words[0]))];
	n = R(30) ? R(100) : R(1400);
	for (i = 0; i < n; i++) o[i] = R(20) ? 32 + R(95) : 1 + R(255);
	o[n] = 0;
	return o;
}
static const char *info(void)
{
	static char t[3000]; int i, n = R(5);
	static const char *keys[] = {"name", "topcolor", "bottomcolor", "*spectator", "team", "skin", "junk"};
	t[0] = 0;
	for (i = 0; i < n; i++) dpsnprintf(t + strlen(t), 1600, "\\%s\\%s", keys[R(7)], word());
	return t;
}
static const char *consoletext(void)
{
	static char t[2000]; int i = max(0, min(R(6) ? cl.parsingtextplayerindex : R(8), cl.maxclients - 1));
	const char *name = cl.scores ? cl.scores[i].name : "x";
	int kind = R(14);
	// go on with the report that has begun, mostly
	if (R(3)) switch ((int)cl.parsingtextmode) { case CL_PARSETEXTMODE_STATUS: kind = 8; break; case CL_PARSETEXTMODE_STATUS_PLAYERID: kind = 9; break; case CL_PARSETEXTMODE_STATUS_PLAYERIP: kind = 10; break; }
	switch (kind)
	{
	case 0: case 1: return "Client ping times:\n";
	case 2: case 3: case 4: case 5: dpsnprintf(t, sizeof(t), "%*i %s%s\n", R(6), R(10) ? R(400) : R(30000) - 100, name, R(8) ? "" : " READY"); return t;
	case 6: dpsnprintf(t, sizeof(t), "%*i %s", R(6), R(400), R(3) ? "unconnected\n" : name); return t;
	case 7: return "host:    a server\n";
	case 8: return "players: 3 active\n";
	case 9: dpsnprintf(t, sizeof(t), "#%i%s name 1 2\n", R(8) ? 1 + R(6) : R(300) - 9, R(9) ? "" : "x"); return t;
	case 10: case 11: dpsnprintf(t, sizeof(t), "   %s%s", R(4) ? "10.0.0.1:26000" : "botclient", R(6) ? "\n" : ""); return t;
	case 12: return "version: 1\n";
	default: return word();
	}
}
static int isq(void) { return cls.protocol == PROTOCOL_QUAKE || cls.protocol == PROTOCOL_QUAKEDP || cls.protocol == PROTOCOL_NEHAHRAMOVIE || cls.protocol == PROTOCOL_NEHAHRABJP || cls.protocol == PROTOCOL_NEHAHRABJP2 || cls.protocol == PROTOCOL_NEHAHRABJP3; }

static void gen_te(int qw)
{
	static const unsigned char types[] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 16, 17, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 70, 72, 73, 74, 75, 76, 77, 78, 79};
	int t = R(200) == 0 ? R(256) : qw ? R(14) : types[R(sizeof(types))], i;
	b(t);
	if (qw && (t == 2 || t == 12)) { b(byte()); v(1); return; }
	switch (t)
	{
	case 5: case 6: case 9: s(entity()); v(2); break;
	case 13: if (!qw) s(entity()), v(2); else v(1); break;
	case 12: v(1); b(byte()); b(byte()); break;
	case 16: v(1); c(3); break;
	case 17: z(word()); s(entity()); v(2); break;
	case 50: case 51: v(1); l(nexta() * 2); break;
	case 52: v(2); c(1); s(R(1000)); break;
	case 53: v(1); b(byte()); b(byte()); b(byte()); break;
	case 54: v(3); s(R(1000)); b(byte()); b(R(2)); c(1); break;
	case 55: case 56: v(3); s(R(1000)); b(byte()); break;
	case 73: v(1); for (i = 0; i < 5; i++) b(byte()); break;
	case 74: v(2); b(byte()); break;
	case 76: v(3); break;
	case 77: case 79: v(2); b(byte()); break;
	default: v(1);
	}
}
static void gen_names(int max)
{
	int i, n = R(200) ? R(max) : 300;
	if (R(200) == 0) for (n = R(2) ? 9000 : MAX_SOUNDS - 1, i = 0; i < n; i++) z("x");
	else for (i = 0; i < n; i++) { const char *w = word(); z(*w ? w : "x"); }
	b(0);
}
static void gen_serverinfo(void)
{
	static const int numbers[] = {15, 3500, 97, 96, 250, 3502, 3503, 3504, 3505, 3506, 3507, 28, 10000, 10001, 10002, 3501, 100, 98};
	protocolversion_t p = R(8) ? (int)cls.protocol : R(30) ? (int)Protocol_EnumForNumber(numbers[R(18)]) : 0;
	int i;
	l(p ? Protocol_NumberForEnum(p) : R(20000));
	if (p == PROTOCOL_QUAKEWORLD)
	{
		l(R(1000)); z(word()); b(R(40) ? R(32) | R(2) << 7 : byte()); z(word());
		for (i = 0; i < 10; i++) f(number());
		return;
	}
	b(R(12) ? 1 + R(16) : R(2) ? 0 : byte()); b(R(2)); z(word());
	z("maps/dm1.bsp"); gen_names(6); gen_names(6);
}
static void gen_clientdata(void)
{
	int q = isq(), old = cls.protocol >= PROTOCOL_DARKPLACES4 && cls.protocol <= PROTOCOL_DARKPLACES1, five = cls.protocol == PROTOCOL_DARKPLACES5, i;
	int bits = nexta() & nexta() & 0xfffff;
	if (bits >> 16) bits |= 1 << 15;
	s(bits);
	if (bits & 1 << 15) b(bits >> 16);
	if (bits & 1 << 23) b(0);
	if (bits & 1) b(byte());
	if (bits & 2) b(byte());
	for (i = 0; i < 3; i++)
	{
		if (bits & 4 << i) { if (q) b(byte()); else s(R(65536)); }
		if (bits & 0x10000 << i) { if (old) s(R(65536)); else f(number()); }
		if (bits & 32 << i) { if (q || old) b(byte()); else f(number()); }
	}
	if (bits & 512 || q || old || five) l(R(2) ? 1 << R(32) : nexta());
	if (five) { for (i = 12; i < 15; i++) if (bits & 1 << i) s(R(300)); for (i = 0; i < 7; i++) s(R(200)); }
	else if (q || old) { for (i = 12; i < 15; i++) if (bits & 1 << i) { if (i == 14 && cls.protocol >= PROTOCOL_NEHAHRABJP) s(R(300)); else b(byte()); } s(R(200)); for (i = 0; i < 6; i++) b(byte()); }
	if (bits & 1 << 19) { if (cls.protocol >= PROTOCOL_DARKPLACES4 && cls.protocol <= PROTOCOL_DARKPLACES2) b(byte()); else s(R(300)); }
}
static void gen_sound(int large)
{
	int mask = R(3) ? R(4) : R(64), bjp = cls.protocol == PROTOCOL_NEHAHRABJP2 || cls.protocol == PROTOCOL_NEHAHRABJP3;
	int sound = R(30) ? R(20) : R(65536);
	if (cls.protocol == PROTOCOL_QUAKEWORLD)
	{
		int channel = R(4) << 14 | R(40) << 3 | R(8);
		s(channel); if (channel & 1 << 15) b(byte()); if (channel & 1 << 14) b(byte()); b(sound); v(1);
		return;
	}
	b(mask);
	if (mask & 1) b(byte());
	if (mask & 2) b(byte());
	if (mask & 32) s(R(9000));
	if (mask & 8) { s(entity()); b(byte()); } else s(R(40) << 3 | R(8));
	if (large || mask & 16 || bjp) s(sound); else b(sound);
	v(1);
}
static void gen_baseline(int large)
{
	int i;
	if (large) { s(R(9)); s(R(300)); } else { if (cls.protocol >= PROTOCOL_NEHAHRABJP) s(R(9)); else b(R(9)); b(byte()); }
	b(byte()); b(byte());
	for (i = 0; i < 3; i++) { c(1); a(1); }
}
static void gen_download(void)
{
	int left = cls.qw_downloadmemorymaxsize, start = left > 0 && R(20) ? R(left) : R(9) - 3, n = R(300), i;
	if (R(20) && left > start) n = min(n, left - start);
	if (R(4) == 0) { start = cls.qw_downloadmemorycursize; n = max(0, min(n, left - start)); }
	l(start); s(n);
	for (i = 0; i < n; i++) b(nexta());
}
static double sendtime = 1;
static void gen_nq(void)
{
	static const unsigned char commands[] = {1, 3, 4, 5, 6, 6, 6, 7, 7, 7, 8, 8, 8, 8, 9, 10, 12, 13, 13, 14, 15, 15, 15, 16, 17, 18, 19, 20, 22, 23, 23, 23, 23, 23, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 50, 50, 51, 52, 53, 54, 54, 55, 56, 57, 58, 59, 60, 61, 62, 11, 2};
	int k = commands[R(sizeof(commands))], big = cls.protocol == PROTOCOL_NEHAHRABJP2 || cls.protocol == PROTOCOL_NEHAHRABJP3;
	if ((k == 11 || k == 2 || k == 4 || k == 25) && R(6)) k = 7;
	if (R(400) == 0) k = R(128);
	if (R(10) == 0) { k = 128 | R(128); b(k); for (; k & 7; k--) b(byte()); return; }
	b(k);
	switch (k)
	{
	case 2: if (cls.protocol == PROTOCOL_DARKPLACES8) z(word()); break;
	case 3: b(byte()); l(R(2) ? R(100) : nexta()); break;
	case 4: l(R(40) ? Protocol_NumberForEnum(cls.protocol) : R(20000)); break;
	case 5: s(entity()); break;
	case 6: gen_sound(big); break;
	case 7: sendtime += R(10) ? R(100) * 0.001 : R(10) - 3; f(sendtime); break;
	case 8: z(consoletext()); break;
	case 9: case 26: case 31: case 34: case 37: z(word()); break;
	case 10: a(3); break;
	case 11: gen_serverinfo(); break;
	case 12: b(R(60) ? R(64) : byte()); z(word()); break;
	case 13: b(client()); z(word()); break;
	case 14: b(client()); s(R(65536)); break;
	case 15: gen_clientdata(); break;
	case 16: s(R(65536)); break;
	case 17: b(client()); b(byte()); break;
	case 18: v(1); l(nexta()); b(byte()); break;
	case 19: s(R(65536)); v(1); break;
	case 20: gen_baseline(0); break;
	case 22: s(R(100) ? R(400) : entity()); gen_baseline(0); break;
	case 23: gen_te(0); break;
	case 24: b(R(2)); break;
	case 25: b(R(20) ? min(cls.signon + 1, 4) : R(6)); break;
	case 29: v(1); if (big) s(R(20)); else b(R(20)); b(byte()); b(byte()); break;
	case 32: b(byte()); b(byte()); break;
	case 35: if (gamemode == GAME_TENEBRAE) c(3), b(0); else z(word()); z(word()); if (gamemode != GAME_TENEBRAE) s(R(100)); break;
	case 36: if (gamemode == GAME_TENEBRAE) c(6), b(0), l(1), l(1); z(word()); break;
	case 50: gen_download(); break;
	case 51: b(byte()); b(byte()); break;
	case 52: v(1); b(R(9)); b(byte()); b(byte()); b(byte()); break;
	case 53: v(1); s(R(9)); s(byte()); b(byte()); b(byte()); break;
	case 54:
		if (cls.protocol >= PROTOCOL_DARKPLACES3 && cls.protocol <= PROTOCOL_DARKPLACES1) gen_sound(1);
		else { s(R(20) ? R(2) << 15 | R(300) : R(65536)); z(word()); }
		break;
	case 55: s(R(400)); gen_baseline(1); break;
	case 56: gen_baseline(1); break;
	case 57: l(0); l(0); break;
	case 58: s(0); b(0); break;
	case 59: v(1); s(R(20) ? R(20) : R(65536)); b(byte()); b(byte()); break;
	case 60: s(entity()); s(R(100)); v(2); break;
	case 61: s(R(100)); v(2); s(R(1000)); break;
	case 62: s(R(100)); v(1); break;
	}
}
static void gen_qw(void)
{
	static const unsigned char commands[] = {1, 3, 6, 6, 6, 8, 8, 8, 8, 9, 10, 12, 14, 16, 19, 20, 22, 23, 23, 23, 24, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 40, 40, 41, 41, 41, 42, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 51, 52, 53, 11, 2};
	int k = commands[R(sizeof(commands))], i, n;
	if ((k == 11 || k == 2) && R(4)) k = 40;
	if (R(400) == 0) k = R(256);
	b(k);
	switch (k)
	{
	case 3: b(byte()); b(byte()); break;
	case 6: gen_sound(0); break;
	case 8: b(R(4)); z(consoletext()); break;
	case 9: case 26: case 31: z(word()); break;
	case 10: a(3); break;
	case 11: { protocolversion_t p = cls.protocol; gen_serverinfo(); cls.protocol = p; } break;
	case 12: b(R(60) ? R(64) : byte()); z(word()); break;
	case 14: case 36: b(client()); s(R(65536)); break;
	case 16: s(R(65536)); break;
	case 19: s(R(65536)); v(1); break;
	case 20: gen_baseline(0); break;
	case 22: s(R(400)); gen_baseline(0); break;
	case 23: gen_te(1); break;
	case 24: b(R(2)); break;
	case 29: v(1); b(R(20)); b(byte()); b(byte()); break;
	case 30: v(1); a(3); break;
	case 32: b(byte()); break;
	case 37: b(client()); f(number()); break;
	case 38: b(byte()); l(nexta()); break;
	case 39: s(entity()); break;
	case 40: b(client()); l(R(1000)); z(info()); break;
	case 41: n = R(12) ? R(400) : R(4) ? -1 : -R(32768); s(n); b(R(3) ? R(100) : 100); for (i = 0; i < n; i++) b(nexta()); break;
	case 42: b(R(32)); break;
	case 43: n = R(12) ? R(9) : 60; b(n); for (i = 0; i < n * 6; i++) b(nexta()); break;
	case 44: b(0); break;
	case 45: case 46: b(R(4) ? 0 : byte()); gen_names(8); b(R(3) ? 0 : byte()); break;
	case 47: s(0); break;
	case 48: s(0); b(0); break;
	case 49: case 50: f(R(3) ? number() : 0); break;
	case 51: b(client()); { const char *keys[] = {"name", "topcolor", "bottomcolor", "*spectator", "team", "skin", "junk"}; z(R(8) ? keys[R(7)] : word()); } z(word()); break;
	case 52: z(R(2) ? "teamplay" : word()); z(word()); break;
	case 53: b(client()); b(byte()); break;
	}
}

static void message(const unsigned char *data, int n)
{
	memset(messagedata, 0x5a, n + 64 < NET_MAXMESSAGE ? n + 64 : NET_MAXMESSAGE);
	memcpy(messagedata, data, n);
	cl_message.data = messagedata; cl_message.maxsize = NET_MAXMESSAGE; cl_message.cursize = n;
	MSG_BeginReading(&cl_message);
}
static void generate(void)
{
	int i, n = 1 + R(8);
	gen.data = gendata; gen.maxsize = sizeof(gendata); gen.allowoverflow = true; SZ_Clear(&gen);
	for (i = 0; i < n && gen.cursize < 20000; i++) { if (cls.protocol == PROTOCOL_QUAKEWORLD) gen_qw(); else gen_nq(); }
	// damaged
	n = gen.cursize;
	if (R(6) == 0 && n) n = R(n);
	if (R(12) == 0 && n) for (i = 1 + R(4); i; i--) gendata[R(n)] ^= 1 << R(8);
	if (R(80) == 0) { n = R(300); for (i = 0; i < n; i++) gendata[i] = nexta(); }
	message(gendata, n);
}

// ---- drivers

static void begin(unsigned long long seed)
{
	static int once; int i;
	loglen = 0;
	if (!once)
	{
		once = 1;
#define X(name, value) Cvar_RegisterVariable(&name);
		CVARS
#undef X
		CL_Parse_Init(); CL_Demo_Init();
		for (i = 0; i < 768; i++) palette_rgb[i / 3][i % 3] = i * 7;
		defaultstate.scale = 16; defaultstate.alpha = 255; defaultstate.colormod[0] = 32;
	}
	rnga = seed * 77777 + 1; rngb = seed * 99991 + 5; nexta(); nextb();
	quiet = 1;
	for (i = 0; i < cvarcount; i++) set(cvarlist[i], cvarlist[i]->defstring);
	quiet = 0;
	for (i = 0; i < 8; i++) files[i].name[0] = 0, files[i].size = 0;
	memset(&cls, 0, sizeof(cls)); memset(&host, 0, sizeof(host)); memset(&sv, 0, sizeof(sv)); memset(&connection, 0, sizeof(connection));
	memset(cl_readstring, 0, sizeof(cl_readstring)); message(gendata, 0);
	cls.levelmempool = (mempool_t *)24; cls.permanentmempool = (mempool_t *)32;
	permused = LEVELSIZE; cl_iplog_items = NULL; cl_iplog_numitems = cl_iplog_maxitems = 0;
	models = Mem_Alloc(temppool, 32 * sizeof(*models)); sounds = Mem_Alloc(temppool, 32 * sizeof(*sounds));
	connection.message.data = replydata; connection.message.maxsize = sizeof(replydata);
	permstart = permused; dirtytime = 100; sendtime = 1; host.realtime = 1000; steps = 0; cls.demonum = -1; cls.forcetrack = -1; sys.argc = 3; sys.argv = (void *)argv;
	parsingerror = false; parm_benchmark = 0;
	CL_ClearState();
}
// a level in progress
static void level(protocolversion_t p)
{
	int i;
	quiet = 1;
	cls.protocol = p; cls.state = ca_connected; cls.netcon = &connection; cls.signon = R(4) ? SIGNONS : R(5);
	cls.demoplayback = false; cls.demorecording = false; cls.timedemo = false;
	if (R(3) == 0) { cls.demoplayback = true; cls.demofile = &nofile; cls.netcon = NULL; cls.timedemo = R(8) == 0; }
	else if (R(8) == 0) { cls.demorecording = true; cls.demofile = FS_OpenRealFile("rec.dem", "wb", false); }
	cls.demonum = R(4) ? -1 : 0; dpsnprintf(cls.demos[0], sizeof(cls.demos[0]), "one"); cls.forcetrack = R(3) - 1;
	CL_ClearState();
	cl.maxclients = p == PROTOCOL_QUAKEWORLD ? 32 : 1 + R(12);
	cl.scores = Mem_Alloc(cls.levelmempool, cl.maxclients * sizeof(scoreboard_t));
	for (i = 0; i < cl.maxclients; i++) if (R(4)) dpsnprintf(cl.scores[i].name, sizeof(cl.scores[i].name), "%s%i", word(), i);
	for (i = 1; i < 12; i++) { cl.model_precache[i] = models + i; cl.sound_precache[i] = (sfx_t *)(sounds + i); }
	cl.model_bolt = models + 20; cl.model_bolt2 = models + 21; cl.model_bolt3 = models + 22; cl.model_beam = models + 23;
	cl.sfx_tink1 = (sfx_t *)(sounds + 20); cl.sfx_ric1 = (sfx_t *)(sounds + 21); cl.sfx_ric2 = (sfx_t *)(sounds + 22); cl.sfx_ric3 = (sfx_t *)(sounds + 23); cl.sfx_r_exp3 = (sfx_t *)(sounds + 24); cl.sfx_wizhit = (sfx_t *)(sounds + 25); cl.sfx_knighthit = (sfx_t *)(sounds + 26);
	cl.movevars_timescale = 1; cl.movevars_ticrate = R(2) ? 0.0138889f : 0; cl.mtime[0] = cl.time = sendtime; cl.mtime[1] = sendtime - 0.05; cl.worldmodel = models + 1;
	cl.num_entities = 40;
	for (i = 1; i < 40; i++) { cl.entities_active[i] = R(3) == 0; cl.entities[i].persistent.lerpdeltatime = 0.05; }
	quiet = 0;
}
static void settings(void)
{
	static const int modes[] = {GAME_NORMAL, GAME_HIPNOTIC, GAME_ROGUE, GAME_QUOTH, GAME_NEHAHRA, GAME_NEXUIZ, GAME_XONOTIC, GAME_XONOTIC, GAME_TENEBRAE, GAME_VORETOURNAMENT};
	char t[32];
#define SET(name, format, value) dpsnprintf(t, sizeof(t), format, value); set(&name, t)
	gamemode = modes[R(10)];
	vid_activewindow = R(2);
	SET(cl_shownet, "%i", R(4) ? 0 : R(3)); SET(developer_extra, "%i", R(2)); SET(cl_sound_ric_gunshot, "%i", R(4)); SET(cl_lerpexcess, "%g", R(2) * 0.5);
	SET(cl_nettimesyncboundmode, "%i", R(12) - 2); SET(cl_nettimesyncfactor, "%g", R(5) * 0.3 - 0.1); SET(cl_nettimesyncboundtolerance, "%g", R(5) * 0.25);
	SET(snd_cdautopause, "%i", R(2)); SET(bgmvolume, "%i", R(2)); SET(snd_initialized, "%i", R(2)); SET(cl_serverextension_download, "%i", R(3)); SET(cl_autodemo, "%i", R(3) == 0); SET(cl_autodemo_delete, "%i", R(4));
	SET(cl_joinbeforedownloadsfinish, "%i", R(2));
}
static void step(void)
{
	if (!cls.qw_downloadmemory && !cls.caughtcsprogsdata) { permused = permstart; cl_iplog_items = NULL; cl_iplog_numitems = cl_iplog_maxitems = 0; } // (all that is in that pool)
	cl.oldtime = cl.time;
	cl.time += R(30) * 0.001;
	host.realtime += R(30) * 0.001;
	connection.qw.incoming_sequence++;
	if (R(20) == 0) memset(cls.dp_downloadack, 0, sizeof(cls.dp_downloadack));
}

void clp_fuzz_messages(unsigned long long seed, int rounds)
{
	protocolversion_t p = 1 + seed % 15;
	begin(seed);
	while (rounds--)
	{
		if (cls.state != ca_connected || cls.protocol != p || levelused > 64 << 20 || R(150) == 0) { settings(); level(p); }
		if (R(10) == 0) settings();
		step();
		generate();
		frame(CL_ParseServerMessage);
	}
}

static const char *a1, *a2, *a3, *commandname; static int argcount;
static void runit(void) { run(commandname, argcount, a1, a2, a3); }
static void command(const char *name, int n, const char *x, const char *y, const char *w) { commandname = name; argcount = n; a1 = x; a2 = y; a3 = w; frame(runit); }

// svc_downloaddata from start to end, with the commands around it
void clp_fuzz_download(unsigned long long seed, int rounds)
{
	begin(seed);
	while (rounds--)
	{
		static const char *names[] = {"csprogs.dat", "maps/a.bsp", "x.pk3", "a.PAK", "b.dpk", "../x", "sound/missing.wav"};
		static unsigned char content[5000]; char size[32], crc[32], text[64]; int n = R(10) ? R(5000) : 0, at = 0, i, deflate;
		if (cls.state != ca_connected || R(6) == 0) { settings(); level(1 + R(11)); }
		if (cls.demoplayback) { cls.demoplayback = false; cls.netcon = &connection; }
		for (i = 0; i < n; i++) content[i] = nexta();
		dpsnprintf(size, sizeof(size), "%i", R(20) ? n : R(4000) - 9);
		dpsnprintf(text, sizeof(text), "%s", names[R(7)]);
		deflate = R(3) == 0;
		command("cl_downloadbegin", deflate ? 4 : 3, size, text, "deflate");
		if (!n)
		{
			// an empty file: there is no memory for it, and still no error
			L("empty file");
			gen.data = gendata; gen.maxsize = sizeof(gendata); SZ_Clear(&gen);
			b(50); l(0); s(0);
			message(gendata, gen.cursize);
			step();
			frame(CL_ParseServerMessage);
		}
		while (at < n && R(100))
		{
			int k = min(n - at, 1 + R(1400));
			gen.data = gendata; gen.maxsize = sizeof(gendata); SZ_Clear(&gen);
			b(50); l(at); s(k); SZ_Write(&gen, content + at, k);
			if (R(30) == 0) gen.cursize -= R(k);
			else if (R(20) == 0) { b(50); l(n); s(0); } // nothing, at the very end
			message(gendata, gen.cursize);
			step();
			frame(CL_ParseServerMessage);
			at += k;
		}
		wantcrc = CRC_Block(content, n); wantsize = n;
		dpsnprintf(size, sizeof(size), "%i", R(12) ? n : R(3000)); dpsnprintf(crc, sizeof(crc), "%i", R(12) ? wantcrc : R(65536));
		if (R(6) == 0) command("cl_begindownloads", 1, "", "", "");
		if (R(10) == 0) command("stopdownload", 1, "", "", "");
		else command("cl_downloadfinished", R(20) ? 3 : 2, size, crc, "");
	}
}

// a QuakeWorld connection: serverdata, soundlist, downloads, modellist, downloads, skins
void clp_fuzz_quakeworld(unsigned long long seed, int rounds)
{
	int stage = 0;
	begin(seed); settings(); level(PROTOCOL_QUAKEWORLD);
	cls.demoplayback = false; cls.netcon = &connection;
	while (rounds--)
	{
		if (cls.state != ca_connected || !cls.netcon || cls.protocol != PROTOCOL_QUAKEWORLD || levelused > 64 << 20 || R(300) == 0) { settings(); level(PROTOCOL_QUAKEWORLD); cls.demoplayback = false; cls.netcon = &connection; stage = 0; }
		step();
		gen.data = gendata; gen.maxsize = sizeof(gendata); SZ_Clear(&gen);
		if (cls.qw_downloadname[0])
		{
			int n = R(20) ? R(1400) : -1, i;
			b(41); s(n); b(R(3) ? R(100) : 100);
			for (i = 0; i < n; i++) b(nexta());
		}
		else switch (stage++ % 5)
		{
		case 0: b(11); gen_serverinfo(); break;
		case 1: b(46); b(0); gen_names(8); b(R(4) ? 0 : 9); break;
		case 2: b(45); b(0); z("maps/dm1.bsp"); gen_names(8); b(R(4) ? 0 : 9); break;
		case 3: { int i; for (i = 0; i < 4; i++) { b(40); b(R(32)); l(R(100)); z(info()); } } break;
		default: message(gendata, 0); command("skins", 1, "", "", ""); continue;
		}
		message(gendata, gen.cursize);
		frame(CL_ParseServerMessage);
	}
}

// Demos: one is recorded (with CL_CutDemo and CL_PasteDemo in between), damaged now and then and played. `out` and
// `in`: the recorded file, to give it to the other copy.
static void cutpaste(void) { unsigned char *buf; fs_offset_t n; CL_CutDemo(&buf, &n); S("cut", buf, n); CL_PasteDemo(&buf, &n); }
void clp_demo_record(unsigned long long seed, int messages, const unsigned char **out, size_t *size)
{
	protocolversion_t p = 1 + seed % 15;
	begin(seed); settings(); level(p);
	cls.demoplayback = false; cls.demorecording = false; cls.netcon = &connection; cls.state = ca_disconnected;
	command("record", 2, "rec", "", "");
	cls.state = ca_connected;
	cls.demorecording = cls.demofile != NULL;
	while (messages-- && levelused < 64 << 20)
	{
		step(); generate();
		cl.viewangles[0] = number(); cl.viewangles[1] = number();
		cls.demopaused = R(40) == 0;
		if (R(20) == 0) CL_WriteDemoMessage(&cl_message);
		else if (cls.demorecording) frame(CL_ParseServerMessage);
		if (R(20) == 0 && cls.demorecording) cutpaste();
		if (!cls.demorecording || cls.state != ca_connected) break;
	}
	if (cls.demorecording) command("stop", 1, "", "", "");
	*out = file("rec.dem")->data; *size = file("rec.dem")->size;
}
static const char *demoname; static void playit(void) { CL_PlayDemo(demoname); }
void clp_demo_play(unsigned long long seed, const unsigned char *data, size_t n, int timedemo)
{
	struct qfile_s *file; int frames = 400;
	begin(seed); settings(); level(PROTOCOL_QUAKE);
	cls.demoplayback = false; cls.netcon = &connection;
	file = FS_OpenRealFile("in.dem", "wb", false);
	fwritten(file, data, n);
	if (seed % 3 == 0 && file->size) file->size = R(file->size);
	if (seed % 5 == 0 && file->size) file->data[R(file->size)] ^= 1 << R(8);
	if (timedemo) command("timedemo", 2, "in", "", "");
	else { demoname = "in"; frame(playit); }
	cls.signon = R(3) ? SIGNONS : 0; // (else hardly any demo here gets there)
	if (R(2)) cls.protocol = 1 + R(15);
	while (cls.demoplayback && frames--)
	{
		cl.time += R(100) * 0.001; host.realtime += (1 + R(200)) * 0.001; cl.loadcsqc = cl.loadcsqc && R(4);
		if (R(50) == 0) command("pausedemo", 1, "", "", "");
		if (R(4) == 0) L("signon %i", cls.signon);
		frame(CL_ReadDemoMessage);
		if (cls.signon < SIGNONS && R(6) == 0) cls.signon++;
	}
	if (cls.demoplayback) { cls.demopaused = false; frame(CL_Disconnect); }
}
// five runs of a benchmark
void clp_fuzz_benchmark(unsigned long long seed, int rounds)
{
	begin(seed);
	while (rounds--)
	{
		int i;
		parm_skipfirst = R(2); argv[2] = (char *[]){"1", "2", "3", "4", "5"}[parm_skipfirst + R(4)];
		benchmark_runs = 0;
		for (i = 0; i < atoi(argv[2]); i++)
		{
			parm_benchmark = 1; cls.timedemo = true; cls.demoplayback = true; cls.demofile = &nofile;
			cls.td_frames = R(300); cls.td_starttime = host.realtime - R(1000) * 0.013; cls.td_onesecondminfps = R(50) * 1.7; cls.td_onesecondmaxfps = 50 + R(500) * 0.3;
			cls.td_onesecondavgcount = R(6); cls.td_onesecondavgfps = R(3000) * 0.7;
			frame(CL_StopPlayback);
		}
	}
}

// ---- benchmarks

static unsigned char *benchdata; static int benchsize[4096], benchcount;
// messages like those of a game in `p`; with `kind` 1 only sounds, effects and the like, 2 downloads, 3 the lists
void clp_bench_setup(int p, int kind)
{
	int i, at = 0, n = kind == 3 ? 1 : 2000;
	begin(3); quiet = 1; settings(); set(&cl_shownet, "0"); set(&developer_extra, "0"); set(&cl_autodemo, "0"); level(p); quiet = 1;
	cls.demoplayback = cls.demorecording = cls.timedemo = false; cls.netcon = &connection; cls.signon = SIGNONS; set(&cl_nettimesyncboundmode, "6");
	benchdata = realloc(benchdata, 64 << 20); benchcount = n;
	for (i = 0; i < n; i++)
	{
		int j;
		gen.data = gendata; gen.maxsize = sizeof(gendata); SZ_Clear(&gen);
		b(7); f(i * 0.014 + 1);
		if (kind == 0) { gen_clientdata_bench: b(15); gen_clientdata(); b(3); b(R(200)); l(R(100)); b(51); b(R(200)); b(R(200)); if (R(8) == 0) { b(6); gen_sound(0); } b(57); l(0); s(0); b(0); }
		else if (kind == 1) for (j = 0; j < 40; j++) switch (R(5)) { case 0: b(6); b(0); s(R(200)); b(R(12)); v(1); break; case 1: b(61); s(3); v(2); s(9); break; case 2: b(23); b(2); v(1); break; case 3: b(62); s(R(100)); v(1); break; default: b(52); v(1); b(3); b(1); b(1); b(1); }
		else if (kind == 2) { b(50); l(i * 1000); s(1000); for (j = 0; j < 1000; j++) b(nexta()); }
		else { SZ_Clear(&gen); b(11); l(Protocol_NumberForEnum(p)); b(16); b(1); z("A level"); for (j = 0; j < 900; j++) { char t[64]; dpsnprintf(t, 64, "models/weapons/g_model%i.md3", j); z(t); } b(0); for (j = 0; j < 900; j++) { char t[64]; dpsnprintf(t, 64, "weapons/sound%i.wav", j); z(t); } b(0); }
		if (0) goto gen_clientdata_bench;
		memcpy(benchdata + at, gendata, gen.cursize); at += gen.cursize; benchsize[i] = gen.cursize;
	}
	if (kind == 2) { dpsnprintf(cls.qw_downloadname, sizeof(cls.qw_downloadname), "x"); cls.qw_downloadmemorymaxsize = 2000 * 1000; cls.qw_downloadmemory = Mem_Alloc(cls.permanentmempool, 2000 * 1000); }
}
void clp_bench_run(void)
{
	int i, at = 0;
	quiet = 1;
	if (setjmp(abortframe)) { fprintf(stderr, "error in the benchmark\n"); abort(); }
	for (i = 0; i < benchcount; at += benchsize[i++])
	{
		cl_message.data = benchdata + at; cl_message.maxsize = NET_MAXMESSAGE; cl_message.cursize = benchsize[i]; cl_message.readcount = 0; cl_message.badread = false;
		CL_ParseServerMessage();
		cl.time += 0.014;
	}
}
void clp_bench_demo(void)
{
	static struct qfile_s demo; int i, at = 0;
	quiet = 1;
	if (setjmp(abortframe)) { fprintf(stderr, "error in the benchmark\n"); abort(); }
	demo.at = demo.size = 0; cls.demofile = &demo; cls.demopaused = false;
	for (i = 0; i < benchcount; at += benchsize[i++]) { cl_message.data = benchdata + at; cl_message.cursize = benchsize[i]; CL_WriteDemoMessage(&cl_message); }
	demo.at = 0; cls.demoplayback = true; cls.signon = SIGNONS; cl.time = 1e9; cl.mtime[0] = 0;
	cl_message.data = messagedata; cl_message.maxsize = NET_MAXMESSAGE;
	cls.timedemo = true; cls.td_frames = 0;
	for (i = 0; i < benchcount; i++) CL_ReadDemoMessage();
	cls.demoplayback = cls.timedemo = false;
}
