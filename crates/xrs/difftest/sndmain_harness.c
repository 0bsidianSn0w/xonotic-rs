// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// Around the reference copies of snd_main.c, snd_mem.c, snd_wav.c and snd_ogg.c (difftest/sndmain.rs): the part of
// the engine they need, as functions that write their arguments to a log, and scenarios of random calls that write
// all state to it. Compiled twice, around the original C (SIDE C) and around the C that calls sndmain/*.rs (SIDE R).
// The random numbers are the same for both, so the logs must be too.
// The first half comes before the engine's sources, the second one after it.

// ---- before ----
#include "quakedef.h"
#include "snd_main.h"
#include "snd_ogg.h"
#include "snd_wav.h"
#include "snd_xmp.h"
#include "csprogs.h"
#include "cl_collision.h"
#include "cdaudio.h"
#include "sound.h"
#include <setjmp.h>
#include <signal.h>
#include <sys/mman.h>
#include <dlfcn.h>
#include <stdlib.h>
#undef snprintf
#undef vsnprintf
#define USEXMP

// ---- log
#define LOGMAX (1 << 21)
static unsigned sndm_logbuf[LOGMAX];
static size_t sndm_logn;
static void put(unsigned v) { if (sndm_logn < LOGMAX) sndm_logbuf[sndm_logn++] = v; }
static void putf(float f) { unsigned u; memcpy(&u, &f, 4); put(f != f ? 0x7fc00000 : u); }
static void putd(double d) { unsigned u[2]; memcpy(u, &d, 8); if (d != d) u[0] = u[1] = 0x7fc00000; put(u[0]); put(u[1]); }
static void puts_(const char *s) { unsigned h = 5381; for (; *s; s++) h = h * 33 + (unsigned char)*s; put(h); }
static void putmem(const void *p, size_t n) { const unsigned char *b = p; unsigned h = 5381; for (size_t i = 0; i < n; i++) h = h * 33 + b[i]; put(h); }
static int sndm_verbose;
static void sndm_printf(const char *f, ...) { static char b[65536]; va_list a; va_start(a, f); vsnprintf(b, sizeof(b), f, a); va_end(a); if (sndm_verbose) fprintf(stderr, "%s", b); puts_(b); }
static void sndm_dprintf(const char *f, ...) { static char b[65536]; va_list a; put(0xd); va_start(a, f); vsnprintf(b, sizeof(b), f, a); va_end(a); puts_(b); }
#undef Con_Printf
#undef Con_DPrintf
#define Con_Printf sndm_printf
#define Con_DPrintf sndm_dprintf
#define Con_Print(s) sndm_printf("%s", s)
#define Con_DPrint(s) sndm_dprintf("%s", s)

// ---- random numbers of the scenarios (rand() is the engine's)
static unsigned long long sndm_rng;
static unsigned r32(void) { sndm_rng = sndm_rng * 6364136223846793005ULL + 1442695040888963407ULL; return sndm_rng >> 33; }
static int rn(int n) { return r32() % n; }
static float rf(float a, float b) { return a + (b - a) * (r32() / 2147483648.0f); }
#define pick(...) (((const float[]){__VA_ARGS__})[rn(sizeof((const float[]){__VA_ARGS__}) / sizeof(float))])

// ---- memory: blocks that end where unmapped memory starts, so reading behind one is noticed. A crash (or an
// impossible size, where the engine gives up) of the original C jumps back to the scenario.
static sigjmp_buf sndm_crash;
static volatile int sndm_guarded;
static void crashed(void) { if (!sndm_guarded) abort(); siglongjmp(sndm_crash, 1); }
#ifndef XRS_RUST
static void onsignal(int s) { if (!sndm_guarded) { signal(s, SIG_DFL); raise(s); return; } siglongjmp(sndm_crash, 1); }
#endif
static int sndm_blocks;
typedef struct { void *map; size_t len; size_t size; int guard; } block_t;
static block_t blocks[8192];
static int sndm_guardalloc;
static void *sndm_alloc(size_t size)
{
	if (size == 0) return NULL;
	if (size > 1 << 28) crashed();
	int i;
	for (i = 0; blocks[i].map; i++) if (i == 8191) abort();
	block_t *b = &blocks[i];
	b->size = size;
	b->guard = sndm_guardalloc;
	sndm_blocks++;
	if (!b->guard) return b->map = calloc(1, size);
	size_t body = (size + 4095) & ~(size_t)4095;
	b->len = body + 4096;
	b->map = mmap(NULL, b->len, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	mprotect((char *)b->map + body, 4096, PROT_NONE);
	return (char *)b->map + body - size;
}
static void sndm_free(void *p)
{
	if (!p) { put(0xf0); return; }
	for (int i = 0; i < 8192; i++)
	{
		block_t *b = &blocks[i];
		if (!b->map || (b->guard ? (char *)b->map + b->len - 4096 - b->size : (char *)b->map) != p) continue;
		if (b->guard) munmap(b->map, b->len); else free(b->map);
		b->map = NULL;
		sndm_blocks--;
		return;
	}
	abort(); // not an allocated block
}
static size_t blocksize(void *p) { for (int i = 0; p && i < 8192; i++) if (blocks[i].map && blocks[i].guard && (char *)blocks[i].map + blocks[i].len - 4096 - blocks[i].size == p) return blocks[i].size; return 0; }
static void freeall(void) { for (int i = 0; i < 8192; i++) if (blocks[i].map) { if (blocks[i].guard) munmap(blocks[i].map, blocks[i].len); else free(blocks[i].map); blocks[i].map = NULL; } sndm_blocks = 0; }
#undef Mem_Alloc
#undef Mem_Free
#undef Mem_AllocPool
#undef Mem_FreePool
#define Mem_Alloc(pool, size) sndm_alloc(size)
#define Mem_Free(p) sndm_free(p)
#define Mem_AllocPool(...) NULL
#define Mem_FreePool(p) (void)0

// ---- engine state (the names are taken by other references)
static client_state_t sndm_cl;
static client_static_t sndm_cls;
static host_static_t sndm_host;
static prvm_prog_t sndm_prog;
static cvar_state_t sndm_cvars;
static qbool sndm_active = true, sndm_hidden;
static cvar_t sndm_v_flipped, sndm_move, sndm_loading;
static entity_t sndm_entities[64];
static model_t sndm_world, sndm_model;
#define cl sndm_cl
#define cls sndm_cls
#define host sndm_host
#undef CLVM_prog
#define CLVM_prog (&sndm_prog)
#define cvars_all sndm_cvars
#define vid_activewindow sndm_active
#define vid_hidden sndm_hidden
#define v_flipped sndm_v_flipped
#define cl_gameplayfix_soundsmovewithentities sndm_move
#define developer_loading sndm_loading
#undef mem_bigendian
#define mem_bigendian false
#define vec3_origin sndm_origin
static vec3_t sndm_origin;

static void setcvar(cvar_t *c, float v) { c->value = v; c->integer = (int)v; }
#define Cvar_RegisterVariable(c) (void)0
#undef Cvar_SetValueQuick
#define Cvar_SetValueQuick(c, v) (put(0xc0), puts_((c)->name), putf(v), setcvar(c, v))
static float sndm_cvarvalue(const char *name, float def, unsigned flags) { put(0xc1); puts_(name); putf(def); put(flags); return strlen(name) & 1 ? def : 0.75f; }
#define Cvar_VariableValueOr(s, name, def, flags) sndm_cvarvalue(name, def, flags)
#define va sndm_va
static char *sndm_va(char *buf, size_t n, const char *f, ...) { va_list a; va_start(a, f); vsnprintf(buf, n, f, a); va_end(a); return buf; }
#undef dp_strlcpy
#undef dp_strlcat
#define dp_strlcpy(d, s, n) snprintf(d, n, "%s", s)
#define dp_strlcat(d, s, n) (void)snprintf((d) + strlen(d), (n) - strlen(d), "%s", s)
#undef dpsnprintf
#define dpsnprintf snprintf
#undef Cmd_AddCommand
#define Cmd_AddCommand(...) (void)0
#define Cmd_Argc(c) 1
#define Cmd_Argv(c, i) ""
#define Sys_CheckParm(p) 0
#define CDAudio_Startup() (void)0
#define CDAudio_Shutdown() (void)0
#define CDAudio_Init() (void)0
#define CDAudio_Stop() put(0xcd)
#undef R_TimeReport
#define R_TimeReport(s) (void)0
#define SCR_PushLoadingScreen sndm_push
#define SCR_PopLoadingScreen sndm_pop
#define S_SetUnderwaterIntensity() put(0xe0)

static unsigned sndm_time;
static int sndm_locked, sndm_lockfails;
#define SndSys_GetSoundTime sndm_gettime
#define SndSys_LockRenderBuffer sndm_lock
#define SndSys_UnlockRenderBuffer sndm_unlock
#define SndSys_Submit sndm_submit
#define SndSys_Init sndm_sysinit
#define SndSys_Shutdown sndm_sysshutdown
static unsigned sndm_gettime(void) { put(0xb0); return sndm_time; }
static qbool sndm_lock(void) { put(0xb1); if (sndm_lockfails) return false; if (sndm_locked++) abort(); return true; }
// S_StopChannel unlocks even if the lock failed
static void sndm_unlock(void) { put(0xb2); if (sndm_locked) sndm_locked--; }
static void sndm_submit(void) { put(0xb3); }
static qbool sndm_sysinit(snd_format_t *f) { return false; }
static void sndm_sysshutdown(void) {}
#define S_MixToBuffer sndm_mix
static void sndm_mix(void *stream, unsigned int frames);

static qbool sndm_entityorigin(int entnum, vec3_t out)
{
	put(0xa0); put(entnum);
	if (entnum % 5 == 1) return false;
	for (int i = 0; i < 3; i++) out[i] = (entnum * (i * 7 + 3)) % 2000 - 1000;
	return true;
}
#define CL_VM_GetEntitySoundOrigin sndm_entityorigin
static int sndm_viewentity(void) { return cl.csqc_server2csqcentitynumber[cl.viewentity] ? cl.csqc_server2csqcentitynumber[cl.viewentity] + MAX_EDICTS : cl.viewentity; }
#define CL_VM_GetViewEntity sndm_viewentity
static model_t *sndm_getmodel(int i) { put(0xa1); put(i); return i ? &sndm_model : NULL; }
#undef CL_GetModelByIndex
#define CL_GetModelByIndex sndm_getmodel

static mleaf_t sndm_leaf;
static mleaf_t *sndm_pointinleaf(model_t *m, const vec3_t p) { put(0xa2); putf(p[0]); sndm_leaf.clusterindex = ((int)bound(-1000, p[0], 1000) + 1000) / 16 - 3; return &sndm_leaf; }
static qbool sndm_sight(model_t *m, const vec3_t a, const vec3_t b, const vec3_t c, const vec3_t d) { put(0xa3); putf(a[0]); putf(b[1]); putf(c[2]); putf(d[0]); return b[1] > 0; }
static size_t sndm_fatpvs(model_t *m, const vec3_t org, vec_t radius, unsigned char **buf, mempool_t *pool, qbool merge)
{
	put(0xa4); putf(org[0]);
	if (!*buf) *buf = sndm_alloc(12);
	for (int i = 0; i < 12; i++) (*buf)[i] = 0x5a + i * 37;
	return 12;
}
static unsigned char sndm_levels[4];
static void sndm_ambient(model_t *m, const vec3_t p, unsigned char *out, int n) { put(0xa5); putf(p[2]); put(n); memcpy(out, sndm_levels, 4); }

static void sndm_push(const char *s, float f) { put(0xe1); puts_(s); }
static void sndm_pop(qbool b) { put(0xe2); }

// ---- files
static const unsigned char *sndm_file;
static size_t sndm_filesize;
static size_t sndm_slack; // zeros behind the file that may be read
static int sndm_fileopen; // which of the names tried is the file
static unsigned char *sndm_loadfile(const char *name, mempool_t *pool, qbool quiet, fs_offset_t *size)
{
	put(0xe3); puts_(name);
	if (sndm_fileopen-- != 0) return NULL;
	unsigned char *b = sndm_alloc(sndm_filesize + 1 + sndm_slack);
	memcpy(b, sndm_file, sndm_filesize);
	memset(b + sndm_filesize, 0, 1 + sndm_slack);
	*size = sndm_filesize;
	return b;
}
#define FS_LoadFile sndm_loadfile
static void XMP_none(void) {}
#define XMP_OpenLibrary XMP_none
#define XMP_CloseLibrary XMP_none
#define XMP_LoadModFile sndm_xmp
static qbool sndm_xmp(const char *name, sfx_t *sfx) { put(0xe4); puts_(name); return sndm_fileopen-- == 0; }

// ---- libvorbisfile: the real one, or one that makes up samples. A made up file: channels, rate, frames, the seed
// of the sizes read, then tags (name=value, zero ended).
static int sndm_reallib;
#undef LINK_TO_LIBVORBIS
#define Sys_LoadDependency(names, handle, functions) sndm_library(handle, functions)
#define Sys_FreeLibrary(h) (void)0
static qbool sndm_library(dllhandle_t *handle, const dllfunction_t *f);

// ---- after ----
typedef struct { int channels, rate, frames, seed; } fakehead_t;
typedef struct { fakehead_t h; int64_t pos; unsigned step; void *source; vorbis_info vi; vorbis_comment vc; } fakevf_t;
_Static_assert(sizeof(fakevf_t) <= sizeof(OggVorbis_File), "");

static int fake_open(void *source, OggVorbis_File *vf, char *initial, long n, ov_callbacks c)
{
	fakevf_t *v = (fakevf_t *)vf;
	char junk[64];
	memset(vf, 0, sizeof(*vf));
	v->source = source;
	// the file functions, also with sizes and positions that don't work
	put(c.read_func(&v->h, 1, sizeof(v->h), source) == sizeof(v->h));
	put(c.tell_func(source));
	for (int i = 0; i < 6; i++)
	{
		memset(junk, 0, sizeof(junk));
		put(c.seek_func(source, (int)((v->h.seed >> i) % 200) - 100, (v->h.seed + i) % 5 - 1));
		put(c.tell_func(source));
		int size = i % 3 + 1;
		put(c.read_func(junk, size, 64 / size, source));
		putmem(junk, 64);
		put(c.tell_func(source));
	}
	v->vi.channels = v->h.channels; v->vi.rate = v->h.rate;
	return v->h.channels == 77 ? -1 : 0;
}
static int fake_clear(OggVorbis_File *vf) { put(0x91); return 0; }
static vorbis_info *fake_info(OggVorbis_File *vf, int link) { return &((fakevf_t *)vf)->vi; }
static vorbis_comment *fake_comment(OggVorbis_File *vf, int link) { fakevf_t *v = (fakevf_t *)vf; v->vc.vendor = v->source; return v->h.seed % 13 == 5 ? NULL : &v->vc; }
static char *fake_query(vorbis_comment *vc, const char *tag, int count)
{
	// the tags are in the file that is open
	const char *t = (const char *)sndm_file + sizeof(fakehead_t), *end = (const char *)sndm_file + sndm_filesize;
	size_t n = strlen(tag);
	put(0x92); puts_(tag); put(count);
	for (; t < end; t += strlen(t) + 1)
		if (!strncmp(t, tag, n) && t[n] == '=') return (char *)t + n + 1;
	return NULL;
}
static int fake_seek(OggVorbis_File *vf, int64_t pos) { fakevf_t *v = (fakevf_t *)vf; put(0x93); put(pos); if ((pos * 31 + v->h.seed) % 7 == 3) return -1; v->pos = pos; return 0; }
static int64_t fake_total(OggVorbis_File *vf, int i) { fakevf_t *v = (fakevf_t *)vf; return v->h.frames < 0 ? 0x100000000LL + v->h.frames : v->h.frames; }
static long fake_read(OggVorbis_File *vf, char *out, int length, int be, int word, int sgned, int *bs)
{
	fakevf_t *v = (fakevf_t *)vf;
	int f = 2 * v->h.channels, n = length / f;
	int64_t frames = v->h.frames < 0 ? 5000 : v->h.frames;
	put(0x94); put(length); put(be); put(word); put(sgned); put(*bs);
	*bs = v->pos;
	v->step = v->step * 1103515245 + 12345 + v->h.seed;
	if (v->step % 97 == 5) return v->step & 256 ? 0 : -3;
	n = min(n, (int)(v->step >> 16) % 4096 + 1);
	n = min(n, frames - v->pos);
	if (n <= 0) return 0;
	for (int i = 0; i < n * v->h.channels; i++) ((short *)out)[i] = (v->pos * v->h.channels + i) * 40503u >> 5;
	v->pos += n;
	return n * f;
}
static qbool sndm_library(dllhandle_t *handle, const dllfunction_t *f)
{
	static const struct { const char *name; void *f; } fake[] = {{"ov_clear", fake_clear}, {"ov_info", fake_info}, {"ov_comment", fake_comment}, {"ov_open_callbacks", fake_open}, {"ov_pcm_seek", fake_seek}, {"ov_pcm_total", fake_total}, {"ov_read", fake_read}, {"vorbis_comment_query", fake_query}};
	static void *lib;
	if (sndm_reallib && !lib && !(lib = dlopen("libvorbisfile.so.3", RTLD_NOW | RTLD_GLOBAL))) return false;
	for (; f->name; f++)
		for (int i = 0; i < 8; i++)
			if (!strcmp(f->name, fake[i].name))
			{
				*f->funcvariable = sndm_reallib ? dlsym(RTLD_DEFAULT, f->name) : fake[i].f;
				if (!*f->funcvariable) return false;
			}
	*handle = (dllhandle_t)1;
	return true;
}

// ---- state to the log
static sfx_t sfxs[16];
static int stops;
static void mock_stop(channel_t *ch) { put(0x81); put(ch - channels); stops++; }
static void mock_free(sfx_t *sfx) { put(0x82); }
static const snd_fetcher_t mock_fetcher = {NULL, mock_stop, mock_free};
static snd_ringbuffer_t *ring;
static unsigned ringsize;

static unsigned mixes;
static void sndm_mix(void *stream, unsigned int frames)
{
	unsigned n = frames * ring->format.width * ring->format.channels;
	put(0x83); put((unsigned char *)stream - ring->ring); put(frames);
	if ((unsigned char *)stream < ring->ring || (unsigned char *)stream + n > ring->ring + ringsize) abort();
	memset(stream, 1 + mixes++ % 250, n);
}

static int sfxindex(const sfx_t *s) { return s ? s - sfxs : -1; }
static void logchannel(int i)
{
	channel_t *c = &channels[i];
	put(i); put(sfxindex(c->sfx)); putf(c->basevolume); put(c->flags); put(c->entnum); put(c->entchannel);
	for (int k = 0; k < 3; k++) putf(c->origin[k]);
	putf(c->distfade); put(c->prologic_invert); putf(c->basespeed); putf(c->mixspeed);
	for (int k = 0; k < 8; k++) putf(c->volume[k]);
	putd(c->position);
}
static void logstate(void)
{
	put(0x5555); put(total_channels);
	for (int i = 0; i < (int)total_channels; i++)
		if (channels[i].sfx || channels[i].entnum || channels[i].entchannel || channels[i].basevolume) logchannel(i);
	put(cls.soundstats.mixedsounds); put(cls.soundstats.totalsounds); put(cls.soundstats.latency_milliseconds);
	put(soundtime); put(extrasoundtime); put(recording_sound); put(snd_usethreadedmixing); put(snd_blocked);
	put(ring->startframe); put(ring->endframe); putmem(ring->ring, ringsize); put(sndm_locked);
	put(current_swapstereo); put(current_channellayout); put(current_channellayout_used); put(snd_channellayout.integer);
	puts_(snd_speakerlayout.name ? snd_speakerlayout.name : ""); put(snd_speakerlayout.channels);
	for (int i = 0; i < 8; i++) { listener_t *l = &snd_speakerlayout.listeners[i]; put(l->channel_unswapped); putf(l->yawangle); putf(l->dotscale); putf(l->dotbias); putf(l->ambientvolume); }
	put(rand()); // as many calls before
}

// ---- scenario: channels
#define ALLVOLUMES(X) X(ent) X(world) X(player) X(csqc) X()
static void randomcvars(void)
{
	int odd = rn(3) == 0;
	setcvar(&volume, pick(0.7f, 1, 0.3f)); setcvar(&mastervolume, pick(0.7f, 1, 2)); setcvar(&snd_staticvolume, pick(1, 0.5f));
	setcvar(&snd_soundradius, pick(1200, 1000, 300));
	setcvar(&snd_attenuation_exponent, odd ? pick(0, 1, 2, 0.5f, -1, 4) : 1); setcvar(&snd_attenuation_decibel, odd ? pick(0, 0, 10, -5) : 0);
	setcvar(&snd_spatialization_min_radius, pick(10000, 1, 0, 500)); setcvar(&snd_spatialization_max_radius, pick(100, 500, 0.5f, 0));
	setcvar(&snd_spatialization_min, pick(0.7f, 0, -0.5f)); setcvar(&snd_spatialization_max, pick(0.95f, 1));
	setcvar(&snd_spatialization_power, pick(0, 0, 1, 0.5f, -1, 2)); setcvar(&snd_spatialization_control, pick(0, 0, 1, 1));
	setcvar(&snd_spatialization_prologic, rn(4) == 0); setcvar(&snd_spatialization_prologic_frontangle, pick(30, 0, 60, 180, 200));
	setcvar(&snd_spatialization_occlusion, pick(0, 1, 2, 3)); setcvar(&snd_maxchannelvolume, pick(0, 10, 0.2f, 0.01f, -1));
	setcvar(&snd_startloopingsounds, rn(8) != 0); setcvar(&snd_startnonloopingsounds, rn(8) != 0);
	setcvar(&snd_identicalsoundrandomization_time, pick(0.1f, -0.1f, 0, 2)); setcvar(&snd_identicalsoundrandomization_tics, pick(0, 1, -2, 100));
	setcvar(&ambient_level, 0.3f); setcvar(&ambient_fade, pick(100, 1000, 0, -20));
	setcvar(&snd_mutewhenidle, rn(4)); setcvar(&_snd_mixahead, pick(0.15f, 0, 0.5f, 2, -1)); setcvar(&snd_show, rn(6) == 0);
	setcvar(&sndm_move, rn(5) != 0);
#define X(kind) setcvar(&snd_##kind##channel0volume, rf(0, 1.5f)); setcvar(&snd_##kind##channel1volume, rf(0, 1)); setcvar(&snd_##kind##channel2volume, 1); setcvar(&snd_##kind##channel3volume, rf(0, 1)); setcvar(&snd_##kind##channel4volume, rf(0, 1)); setcvar(&snd_##kind##channel5volume, rf(0, 1)); setcvar(&snd_##kind##channel6volume, rf(-1, 1)); setcvar(&snd_##kind##channel7volume, rf(0, 1));
	ALLVOLUMES(X)
#undef X
}
static float coord(void) { int k = rn(400); return k == 0 ? NAN : k == 1 ? INFINITY : k == 2 ? 3e19f : k < 8 ? rf(-1e9f, 1e9f) : k < 40 ? 0 : rf(-1500, 1500); }
static int entity(void) { int k = rn(12); return k < 2 ? 0 : k < 6 ? rn(8) : k < 9 ? rn(60) : k == 9 ? MAX_EDICTS : k == 10 ? MAX_EDICTS + 1 + rn(20) : -rn(5); }
static int entitychannel(void) { int k = rn(10); return k < 4 ? rn(8) : k < 6 ? 0 : k < 8 ? -rn(9) : rn(130); }

static void randomclient(void)
{
	cl.viewentity = rn(6); cl.maxclients = rn(3) * 4;
	cls.state = rn(4) ? ca_connected : ca_disconnected;
	cls.protocol = rn(3) ? PROTOCOL_DARKPLACES7 : PROTOCOL_QUAKE;
	cl.mtime[1] = rf(0, 100); cl.mtime[0] = cl.mtime[1] + pick(0, 0.05f, 0.0139f);
	cl.oldtime = rf(0, 100); cl.time = cl.oldtime + pick(0.01f, 0.1f, 0, -1);
	sndm_prog.loaded = rn(3) != 0;
	for (int i = 0; i < 64; i++)
	{
		entity_t *e = &sndm_entities[i];
		e->state_current.active = rn(3) != 0; e->state_current.modelindex = rn(3);
		for (int k = 0; k < 3; k++) { e->render.mins[k] = rf(-500, 0); e->render.maxs[k] = rf(0, 500); }
		Matrix4x4_CreateFromQuakeEntity(&e->render.matrix, coord(), coord(), rf(-100, 100), 0, rf(0, 360), 0, 1);
		cl.csqc_server2csqcentitynumber[i] = rn(3) ? 0 : rn(30);
	}
	sndm_model.soundfromcenter = rn(2);
	cl.worldmodel = rn(5) ? &sndm_world : NULL;
	sndm_world.brush.FatPVS = rn(6) ? sndm_fatpvs : NULL; sndm_world.brush.num_pvsclusterbytes = 12; sndm_world.brush.PointInLeaf = sndm_pointinleaf;
	sndm_world.brush.TraceLineOfSight = rn(6) ? sndm_sight : NULL; sndm_world.brush.AmbientSoundLevelsForPoint = rn(6) ? sndm_ambient : NULL;
	for (int i = 0; i < 4; i++) sndm_levels[i] = rn(3) ? rn(256) : rn(12);
}
static void randomcapture(void)
{
	cls.timedemo = rn(6) == 0;
	cls.capturevideo.soundrate = rn(4) ? 0 : 48000; cls.capturevideo.realtime = rn(2); cls.capturevideo.frame = rn(5000); cls.capturevideo.framerate = pick(30, 60, 25);
	cls.capturevideo.active = cls.capturevideo.soundrate != 0 && rn(3);
	snd_threaded = rn(3) != 0; simsound = rn(5) == 0; sndm_active = rn(4) != 0; sndm_hidden = rn(5) == 0;
	sndm_lockfails = rn(12) == 0;
}
static void randomring(void)
{
	snd_format_t f = {(unsigned)pick(48000, 44100, 8000, 192000), rn(3) == 0 ? 1 : rn(2) ? 2 : 4, (unsigned)pick(1, 2, 2, 2, 4, 6, 8, 3)};
	if (ring) { Mem_Free(ring->ring); Mem_Free(ring); }
	ring = snd_renderbuffer = Snd_CreateRingBuffer(&f, rn(2) ? 0 : 1 + rn(3000), NULL);
	ringsize = ring->maxframes * f.width * f.channels;
	ring->startframe = ring->endframe = soundtime;
}
static void randomchannel(int i)
{
	channel_t *c = &channels[i];
	memset(c, 0, sizeof(*c));
	c->sfx = rn(20) ? &sfxs[rn(12)] : NULL;
	c->basevolume = pick(1, 0.5f, 0, 0.3f); c->flags = rn(4) ? 0 : rn(32); c->entnum = entity(); c->entchannel = entitychannel();
	for (int k = 0; k < 3; k++) c->origin[k] = coord();
	c->distfade = pick(0, 1 / 1200.0f, 0.5f / 1200, 1); c->basespeed = pick(1, 1, 0.5f, 2);
	c->position = rn(3) ? rf(0, 100000) : rn(2) ? 0 : pick(-3000, 1e10f, -1e10f);
}
static void allplaying(void)
{
#ifdef XRS_RUST
	memset(playing_channels, 0, sizeof(playing_channels));
	for (int i = 0; i < MAX_DYNAMIC_CHANNELS; i++)
		if (channels[NUM_AMBIENTS + i].sfx || i % 7 == 3) playing_channels[i / 64] |= 1ULL << (i % 64);
#endif
}
static void listenermatrix(matrix4x4_t *m)
{
	Matrix4x4_CreateFromQuakeEntity(m, rn(5) ? rf(-1000, 1000) : 0, rn(5) ? rf(-1000, 1000) : 0, rf(-100, 100), rf(-90, 90), rf(0, 360), rn(3) ? 0 : rf(-20, 20), rn(8) ? 1 : 0.5f);
	if (rn(50) == 0) m->m[rn(3)][rn(4)] = coord();
}

static void scenario_channels(void)
{
	vec3_t o;
	matrix4x4_t m;
	sndm_guardalloc = 1;
	setcvar(&snd_initialized, 1); setcvar(&nosound, 0);
	memset(channels, 0, sizeof(channels)); total_channels = NUM_AMBIENTS + MAX_DYNAMIC_CHANNELS;
	cl.entities = sndm_entities;
	for (int i = 0; i < 16; i++)
	{
		sfx_t *s = &sfxs[i];
		memset(s, 0, sizeof(*s));
		snprintf(s->name, sizeof(s->name), "sound/%i.wav", i);
		s->format.speed = pick(44100, 48000, 11025); s->format.width = 2; s->format.channels = 1 + rn(2);
		s->total_length = rn(12) ? rn(200000) : 0; s->loopstart = rn(3) ? s->total_length : rn(100000);
		s->fetcher = i == 11 ? NULL : &mock_fetcher; s->volume_mult = pick(1, 0.5f, 2); s->volume_peak = pick(0, 0, 1, 0.3f, 1.2f);
	}
	sndm_time = soundtime = rn(100000); extrasoundtime = 0; snd_starttime = 0; host.realtime = rf(0, 100); oldpaintedtime = 0;
	randomcvars(); randomclient(); randomcapture(); randomring();
	setcvar(&snd_channellayout, rn(5) - 1); setcvar(&snd_swapstereo, rn(2)); current_channellayout_used = rn(3);
	S_SetChannelLayout();
	int full = rn(4);
	if (full)
	{
		for (int i = 0; i < NUM_AMBIENTS + MAX_DYNAMIC_CHANNELS; i++) if (full == 1 ? channels[i].sfx = NULL, rn(10) == 0 : 1) randomchannel(i);
		if (full == 3) for (int i = 0; i < NUM_AMBIENTS + MAX_DYNAMIC_CHANNELS; i++) if (!channels[i].sfx) channels[i].sfx = &sfxs[rn(11)];
		for (int i = rn(300); i > 0; i--) { randomchannel(total_channels++); channels[total_channels - 1].entnum = 0; }
	}
	allplaying();
	logstate();
	for (int step = 0; step < 30; step++)
	{
		int op = rn(20);
		put(0x7777); put(op);
		for (int k = 0; k < 3; k++) o[k] = coord();
		switch (op)
		{
			case 0: case 1: case 2: case 3: case 4:
			{
				int again = rn(3) + 1, e = entity(), c = entitychannel(), s = rn(12); // the same one again: it gets an offset
				while (again--) put(S_StartSound_StartPosition_Flags(rn(2) ? e : entity(), c, &sfxs[s], o, pick(1, 0.5f, 0), pick(1, 0, 0.5f, 2), rn(3) ? 0 : rf(-1, 3), rn(3) ? 0 : rn(32), rn(4) ? 1 : 1.5f));
				break;
			}
			case 5: put(S_StartSound_StartPosition_Flags(entity(), entitychannel(), &changevolume_sfx, o, rf(0, 1), pick(1, 0), 0, rn(6) ? rn(32) : (int)(r32() * 2), rf(0.5f, 2))); break;
			case 6: put(S_StartSound(entity(), entitychannel(), rn(10) ? &sfxs[rn(12)] : NULL, o, 1, 1)); break;
			case 7: case 8: S_StaticSound(rn(10) ? &sfxs[rn(4)] : &sfxs[11], o, rf(0, 1), pick(1, 3, 0)); break;
			case 9: S_StopSound(entity(), entitychannel()); break;
			case 10: putf(S_GetEntChannelPosition(entity(), entitychannel())); putf(S_GetChannelPosition(rn(total_channels))); break;
			case 11: S_StopChannel(rn(total_channels + 2), rn(2), false); break;
			case 12: S_PauseGameSounds(rn(2)); put(S_SetChannelFlag(rn(total_channels), 1 << rn(6), rn(2))); break;
			case 13: randomcvars(); randomclient(); break;
			case 14: randomcapture(); if (rn(3) == 0) setcvar(&snd_swapstereo, rn(2)); if (rn(3) == 0) setcvar(&snd_channellayout, rn(5) - 1); if (rn(6) == 0) setcvar(&sndm_v_flipped, rn(2)); break;
			case 15: if (rn(6) == 0) S_StopAllSounds(); else if (rn(3) == 0) { randomring(); S_SetChannelLayout(); } break;
			default:
				// what the mixer does meanwhile
				for (int k = rn(6); k > 0; k--) S_StopChannel(rn(total_channels), false, false);
				for (int k = 0; k < (int)total_channels; k++) if (channels[k].sfx && rn(2)) channels[k].position += rn(5000);
				for (int k = 0; k < 4; k++) channels[k].basevolume = rn(5) ? channels[k].basevolume : rf(0, 1);
				if (rn(20) == 0) sndm_time -= rn(3000); else sndm_time += rn(4000);
				if (rn(30) == 0) sndm_time = 0xfffffff0u + rn(8);
				host.realtime += rf(0, 0.1f); cl.mtime[0] += rf(0, 0.1f); cls.capturevideo.frame += rn(3); cl.oldtime = cl.time; cl.time += rf(0, 0.1f);
				if (rn(3) == 0 && ring->startframe != ring->endframe) ring->startframe += rn(ring->endframe - ring->startframe > 5000 ? 5000 : 100);
				listenermatrix(&m);
				S_Update(&m);
		}
		logstate();
	}
	Mem_Free(ring->ring); Mem_Free(ring); ring = snd_renderbuffer = NULL;
	if (listener_pvs) { Mem_Free(listener_pvs); listener_pvs = NULL; }
	put(sndm_blocks);
}

// ---- scenario: the list of sounds
static void scenario_names(void)
{
	char name[200];
	int many = rn(6) == 0 ? 2200 : 40 + rn(400);
	sndm_guardalloc = 0;
	setcvar(&snd_initialized, 1); setcvar(&nosound, 0); setcvar(&snd_precache, 0);
	total_channels = NUM_AMBIENTS + MAX_DYNAMIC_CHANNELS;
	memset(channels, 0, sizeof(channels));
	known_sfx = NULL;
#ifdef XRS_RUST
	memset(&known_sfx_index, 0, sizeof(known_sfx_index));
#endif
	static sfx_t precached[8];
	for (int i = 0; i < MAX_SOUNDS; i++) cl.sound_precache[i] = &precached[i % 8];
	for (int i = 0; i < 8; i++) snprintf(precached[i].name, 128, "%s", i & 1 ? "precached" : "");
	static sfx_t *last[64];
	memset(last, 0, sizeof(last));
	for (int step = 0; step < many * 3; step++)
	{
		int k = rn(40), i = rn(many);
		sfx_t *s = NULL;
		if (k == 0) name[0] = 0;
		else if (k < 4) snprintf(name, sizeof(name), "#%i", rn(3) ? rn(20) : rn(2) ? -rn(5) : MAX_SOUNDS + rn(3) - 1);
		else if (k == 4) snprintf(name, sizeof(name), "%0*i", 125 + rn(5), i);
		else if (k == 5) snprintf(name, sizeof(name), "Sound/%i.wav", i % 20);
		else snprintf(name, sizeof(name), "sound/weapons/%i.wav", i);
		if (k == 6 && known_sfx)
		{
			for (s = known_sfx, i = rn(50); i && s->next; i--) s = s->next;
			for (i = 0; i < 64; i++) if (last[i] == s) last[i] = NULL;
			if (rn(3) == 0) { channels[4 + rn(20)].sfx = s; }
			S_FreeSfx(s, rn(2));
			for (i = 0; i < 64; i++) channels[i].sfx = NULL;
			s = NULL;
			put(0x61);
		}
		else if (k == 7) { s = S_PrecacheSound(name, true, rn(2)); put(0x62); }
		else if (k == 8) { putf(S_SoundLength(name)); }
		else if (k == 9 && rn(20) == 0) { S_ClearUsed(); ambient_sfxs[0] = ambient_sfxs[1] = NULL; S_PurgeUnused(); put(0x63); memset(last, 0, sizeof(last)); memset(channels, 0, sizeof(channels)); }
		else s = S_FindName(name);
		put(s ? 1 : 0);
		if (s) { puts_(s->name); put(s->memsize); put(s->flags); put(s == known_sfx); put(s == &changevolume_sfx); put(s - precached < 8u); }
		if (step % 64 == 0 || step == many * 3 - 1) for (s = known_sfx; s; s = s->next) puts_(s->name);
	}
	sfx_t stray = {"not in the list"};
	S_FreeSfx(&stray, true);
	while (known_sfx) S_FreeSfx(known_sfx, true);
	put(S_FindName("sound/again.wav") == known_sfx);
	S_FreeSfx(known_sfx, true);
	put(sndm_blocks);
}

// ---- scenario: one file. 0: refused, 1: loaded, 2: crashed (original C only)
static int loadfile(const unsigned char *data, size_t size, const char *name, int open, int streaming, unsigned seed)
{
	static float out[40000];
	static channel_t ch;
	sfx_t s = {""};
	int ok = 0;
	
#ifndef XRS_RUST
	struct sigaction old[3], act = {.sa_handler = onsignal, .sa_flags = SA_NODEFER | SA_ONSTACK};
#endif
	static snd_ringbuffer_t rb;
	sndm_logn = 0; sndm_rng = seed; sndm_guardalloc = 1; snd_renderbuffer = &rb; sndm_file = data; sndm_filesize = size; sndm_fileopen = open;
	setcvar(&sndm_loading, seed % 3); setcvar(&snd_streaming, streaming); setcvar(&snd_streaming_length, pick(1, 0.01f));
#ifndef XRS_RUST
	sigaction(SIGSEGV, &act, &old[0]); sigaction(SIGFPE, &act, &old[1]); sigaction(SIGBUS, &act, &old[2]);
#endif
	// in the Rust version this is only for allocating too much (see sndm_alloc), where the engine would give up
	sndm_guarded = 1;
	if (sigsetjmp(sndm_crash, 1)) { ok = 2; goto done; }
	vf_dll = NULL;
	OGG_OpenLibrary();
	snprintf(s.name, sizeof(s.name), "%s", name);
	ok = S_LoadSound(&s, true);
	// a length that is more than what was allocated for it (its size overflowed): the mixer would read past the end
	if (ok && s.fetcher == &wav_fetcher && (uint64_t)(unsigned)s.total_length * (s.format.width == 2 ? 2 : 1) * s.format.channels > blocksize(s.fetcher_data))
#ifdef XRS_RUST
		abort();
#else
		{ ok = 2; goto done; }
#endif
	put(ok); put(s.flags);
	if (ok && s.fetcher)
	{
		put(s.format.speed); put(s.format.width); put(s.format.channels); put(s.loopstart); put(s.total_length); put(s.memsize); putf(s.volume_mult); putf(s.volume_peak); put(s.fetcher == &wav_fetcher);
		memset(&ch, 0, sizeof(ch));
		// the samples, as the mixer asks for them: in order with gaps and loops, and at the end
		int length = s.total_length;
		int from = 0;
		for (int i = 0; i < 24 && length > 0; i++)
		{
			int n = rn(4) ? 1 + rn(4096) : 1 + rn(20000);
			if (i == 23 || rn(8) == 0) from = max(0, length - n);
			else if (rn(6) == 0) from = rn(length);
			else if (rn(6) == 0) { from += rn(300); from = min(length - 1, from); }
			n = min(n, length - from);
			int check = min(40000, n * s.format.channels + 4096); // what is asked for, and that nothing is written behind it
			for (int k = 0; k < check; k++) out[k] = -7;
			s.fetcher->getsamplesfloat(&ch, &s, from, n, out);
			put(0x84); put(from); put(n);
			putmem(out, check * sizeof(float));
			from += n;
			if (from >= length) from = rn(length);
		}
		// and all of it once
		if (s.fetcher == &wav_fetcher)
			for (int at = 0; at < length; at += 16384) { int n = min(16384, length - at); s.fetcher->getsamplesfloat(&ch, &s, at, n, out); putmem(out, n * s.format.channels * 4); }
		if (s.fetcher->stopchannel) s.fetcher->stopchannel(&ch);
		s.fetcher->freesfx(&s);
	}
	put(sndm_blocks);
done:
#ifndef XRS_RUST
	sigaction(SIGSEGV, &old[0], NULL); sigaction(SIGFPE, &old[1], NULL); sigaction(SIGBUS, &old[2], NULL);
#endif
	sndm_guarded = 0;
	snd_renderbuffer = NULL;
	if (ok == 2) freeall();
	return ok;
}

static void scenario_ring(void)
{
	for (int i = 0; i < 200; i++)
	{
		snd_format_t f = {rn(2) ? rn(192000) : (unsigned)rn(3), rn(5), rn(9)};
		static unsigned char given[16];
		snd_ringbuffer_t *r = Snd_CreateRingBuffer(&f, rn(2) ? 0 : rn(5000), rn(5) ? NULL : given);
		put(r != NULL);
		if (!r) continue;
		put(r->maxframes); put(r->format.speed); put(r->format.width); put(r->format.channels); put(r->startframe + r->endframe);
		for (int k = 0; k < 8192; k++) if (blocks[k].map && r->ring && r->ring != given && (char *)r->ring == (char *)blocks[k].map + blocks[k].len - 4096 - blocks[k].size) put(blocks[k].size);
		if (r->ring && r->ring != given) Mem_Free(r->ring);
		Mem_Free(r);
	}
}

// ---- interface
#define NAME2(a, b) a##_sndm_##b
#define NAME1(a, b) NAME2(a, b)
#define NAME(b) NAME1(SIDE, b)
const unsigned *NAME(log)(size_t *n) { *n = sndm_logn; return sndm_logbuf; }
void NAME(scenario)(int which, unsigned long long seed)
{
	sndm_logn = 0; sndm_rng = seed * 0x9E3779B97F4A7C15ULL + which; srand(seed);
	if (which == 0) scenario_channels(); else if (which == 1) scenario_names(); else { sndm_guardalloc = 1; scenario_ring(); }
}
void NAME(slack)(size_t n) { sndm_slack = n; }
int NAME(file)(const unsigned char *data, size_t size, const char *name, int open, int streaming, unsigned seed, int reallib) { sndm_reallib = reallib; return loadfile(data, size, name, open, streaming, seed); }

/// what to measure: 0 S_Update as in a game with default cvars, 1 S_FindName of 400 known sounds, 2 starting sounds,
/// 3 samples of a WAV file, 4 the same with 8 bits. Prepares it when n is 0.
void NAME(bench)(int which, int n)
{
	// at the same place within a page for both versions
	static float out[4096] __attribute__((aligned(4096)));
	static short samples[65536] __attribute__((aligned(4096)));
	static sfx_t wav;
	matrix4x4_t m;
	char name[64];
	if (n == 0)
	{
		sndm_logn = 0; sndm_rng = 7; sndm_guardalloc = 0;
		setcvar(&snd_initialized, 1); setcvar(&nosound, 0);
		memset(channels, 0, sizeof(channels)); total_channels = NUM_AMBIENTS + MAX_DYNAMIC_CHANNELS;
		cl.entities = sndm_entities; randomcvars(); randomclient(); randomcapture();
		setcvar(&snd_attenuation_exponent, 1); setcvar(&snd_attenuation_decibel, 0); setcvar(&snd_spatialization_control, 0); setcvar(&snd_spatialization_prologic, 0); setcvar(&snd_spatialization_occlusion, 1);
		setcvar(&snd_soundradius, 1200); setcvar(&snd_maxchannelvolume, 10); setcvar(&snd_show, 0); setcvar(&snd_startloopingsounds, 1); setcvar(&snd_startnonloopingsounds, 1); setcvar(&sndm_move, 1);
		cl.viewentity = 1; cl.maxclients = 16; cls.state = ca_connected; cl.worldmodel = &sndm_world; sndm_world.brush.FatPVS = sndm_fatpvs; memset(cl.csqc_server2csqcentitynumber, 0, sizeof(cl.csqc_server2csqcentitynumber));
		cls.timedemo = false; cls.capturevideo.soundrate = 0; cls.capturevideo.active = false; simsound = false; snd_threaded = true; sndm_lockfails = 0;
		snd_format_t f = {48000, 4, 2};
		ring = snd_renderbuffer = Snd_CreateRingBuffer(&f, 0, NULL);
		setcvar(&snd_channellayout, 1); setcvar(&snd_swapstereo, 0); setcvar(&sndm_v_flipped, 0); S_SetChannelLayout();
		for (int i = 0; i < 16; i++) { sfx_t *s = &sfxs[i]; memset(s, 0, sizeof(*s)); s->format.speed = 48000; s->format.width = 2; s->format.channels = 1; s->total_length = s->loopstart = 100000; s->fetcher = &mock_fetcher; s->volume_peak = i & 1; s->volume_mult = 0.8f; }
		vec3_t o;
		for (int i = 0; i < 150; i++) { for (int k = 0; k < 3; k++) o[k] = rf(-4000, 4000); S_StaticSound(&sfxs[i % 5], o, 1, 1); }
		for (int i = 0; i < 24; i++) { for (int k = 0; k < 3; k++) o[k] = rf(-1000, 1000); S_StartSound(2 + i, 1 + i % 4, &sfxs[5 + i % 10], o, 1, 0.5f); }
		if (which == 1) for (int i = 0; i < 400; i++) { snprintf(name, sizeof(name), "sound/weapons/%i.wav", i); S_FindName(name); }
		for (int i = 0; i < 65536; i++) samples[i] = i * 40503;
		wav.format.width = which == 4 ? 1 : 2; wav.format.channels = 1; wav.fetcher_data = samples; wav.total_length = 65536;
		return;
	}
	Matrix4x4_CreateFromQuakeEntity(&m, 10, 20, 30, 5, 40, 0, 1);
	for (int i = 0; i < n; i++)
	{
		sndm_logn = 0;
		if (which == 0) S_Update(&m);
		else if (which == 1) { static const char *const names[4] = {"sound/weapons/17.wav", "sound/weapons/390.wav", "sound/weapons/201.wav", "sound/weapons/333.wav"}; if (!S_FindName(names[i & 3])) abort(); }
		else if (which == 2) { vec3_t o = {i & 255, 100, 0}; S_StartSound(2 + i % 24, 1 + i % 4, &sfxs[5 + i % 10], o, 1, 0.5f); }
		else wav_fetcher.getsamplesfloat(NULL, &wav, (i * 512) & 32767, 512, out);
	}
}
void NAME(benchend)(void) { while (known_sfx) S_FreeSfx(known_sfx, true); memset(channels, 0, sizeof(channels)); freeall(); ring = snd_renderbuffer = NULL; listener_pvs = NULL; }
