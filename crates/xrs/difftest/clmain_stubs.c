// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// The start of the reference that difftest/clmain.rs puts together: the state both sides work on, and the engine
// functions they call that the test doesn't have.

#include <time.h>
#include "quakedef.h"
#include "cl_collision.h"
#include "image.h"
#include "r_shadow.h"
#include "cl_particles.h"
#include "csprogs.h"
#include "palette.h"
#undef vsnprintf
#undef snprintf
#undef sprintf
#undef strcpy

// The client, and all it points to that is written. One of it for both sides: the C runs, its result is kept, the
// state from before comes back, and the Rust runs.
#define CLM_ENTITIES 256
#define CLM_STATICS 24
#define CLM_EFFECTS 24
#define CLM_BEAMS 24
#define CLM_DLIGHTS 40
#define CLM_TEMPS 160
#define CLM_LIST 420
#define CLM_CSQC 8
typedef struct clm_world_s
{
	client_state_t client;
	r_refdef_t refdef;
	entity_t entities[CLM_ENTITIES], statics[CLM_STATICS], mesh[NUM_MESHENTITIES];
	entity_render_t csqc[CLM_CSQC], temps[CLM_TEMPS], *list[CLM_LIST];
	cl_effect_t effects[CLM_EFFECTS];
	beam_t beams[CLM_BEAMS];
	dlight_t dlights[CLM_DLIGHTS];
	lightstyle_t styles[MAX_LIGHTSTYLES];
	scoreboard_t scores[16];
	int brushmodels[CLM_ENTITIES];
	unsigned char active[CLM_ENTITIES];
	float dmg_time, dmg_roll, dmg_pitch;
	int punchangle_applied;
	cshift_t vcshift;
	matrix4x4_t nobob, withbob;
}
clm_world_t;
static clm_world_t clm, clm_start, clm_result;
#define cl clm.client
#define r_refdef clm.refdef
#define cl_meshentities clm.mesh
#define v_dmg_time clm.dmg_time
#define v_dmg_roll clm.dmg_roll
#define v_dmg_pitch clm.dmg_pitch
#define cl_punchangle_applied clm.punchangle_applied
#define v_cshift clm.vcshift
#define viewmodelmatrix_nobob clm.nobob
#define viewmodelmatrix_withbob clm.withbob

// only read
#define cls clm_cls
static client_static_t cls;
#define vid clm_vid
static viddef_t vid;
#define gamemode clm_gamemode
static gamemode_t gamemode;
#define noclip_anglehack clm_noclip_anglehack
static qbool noclip_anglehack;
#define palette_rgb clm_palette_rgb
#define palette_rgb_pantscolormap clm_palette_rgb_pantscolormap
#define palette_rgb_shirtcolormap clm_palette_rgb_shirtcolormap
static unsigned char palette_rgb[256][3], palette_rgb_pantscolormap[16][3], palette_rgb_shirtcolormap[16][3];
#define vec3_origin clm_vec3_origin
static const vec3_t vec3_origin = {0, 0, 0};
// (its structs have members with some of these names)
#include "xrs_clmain.h"
static model_t clm_models[24]; static animscene_t clm_scenes[24][130]; static texture_t clm_textures[24];

// the log of calls, as numbers
#define CLM_LOG (1 << 20)
static unsigned clm_log[2][CLM_LOG]; static int clm_loglen[2], clm_side, clm_quiet;
static void clm_data(const void *data, size_t size)
{
	if (clm_quiet) return;
	if (clm_loglen[clm_side] + size / 4 > CLM_LOG) abort();
	memcpy(clm_log[clm_side] + clm_loglen[clm_side], data, size); clm_loglen[clm_side] += size / 4;
}
static void clm_int(int i) { clm_data(&i, 4); }
static void clm_float(float f) { clm_data(&f, 4); }
static void clm_pointer(const void *p) { clm_data(&p, sizeof(p)); }

#undef Con_Printf
#undef Con_DPrintf
#define Con_Printf(...) ((void)0)
#define Con_DPrintf(...) ((void)0)
#define Host_Error(...) abort()
#define Sys_Error(...) abort()

// memory from the same place for both sides
#define CLM_HEAP (24 << 20)
static unsigned char clm_heap[2][CLM_HEAP]; static size_t clm_heaplen[2];
static void *clm_alloc(size_t size)
{
	size_t at = clm_heaplen[clm_side]; size = (size + 63) & ~(size_t)63;
	if (at + size > CLM_HEAP) abort();
	clm_heaplen[clm_side] += size; memset(clm_heap[0] + at, 0, size);
	return clm_heap[0] + at;
}
#undef Mem_Alloc
#undef Mem_Realloc
#undef Mem_Free
#undef Mem_EmptyPool
#define Mem_Alloc(pool, size) clm_alloc(size)
#define Mem_Realloc(pool, p, size) (abort(), (p))
#define Mem_Free(p) clm_pointer(p)
#define Mem_EmptyPool(p) clm_int(100)
#define CL_VM_ShutDown() clm_int(101)
#define S_StopAllSounds() clm_int(102)
#define R_ResetSkyBox() clm_int(103)
#define IN_BestWeapon_ResetData() clm_int(104)
#define CL_Screen_NewMap() clm_int(105)

static unsigned clm_hash(unsigned a, unsigned b) { a = (a ^ b) * 16777619u; a ^= a >> 13; a *= 2654435761u; return a ^ a >> 16; }
static unsigned clm_hash3(unsigned h, const float *v)
{
	int i; unsigned u;
	for (i = 0;i < 3;i++) { memcpy(&u, v + i, 4); h = clm_hash(h, v[i] != v[i] ? 1 : u); }
	return h;
}
// the same as ents_tagmatrix in difftest/clents.rs, which the Rust gets
static int clm_tagmatrix(const model_t *model, const frameblend_t *blend, const skeleton_t *skeleton, int tag, matrix4x4_t *out)
{
	unsigned h = clm_hash(tag, (unsigned)blend->subframe * 7 + (skeleton != NULL)); int i, j;
	if (tag % 5 == 4) return 1;
	for (i = 0;i < 3;i++) for (j = 0;j < 4;j++) { h = clm_hash(h, i * 4 + j); out->m[i][j] = ((int)(h & 1023) - 512) * (j == 3 ? 0.1f : 0.002f); }
	out->m[3][0] = out->m[3][1] = out->m[3][2] = 0; out->m[3][3] = 1;
	return 0;
}
#define Mod_Alias_GetTagMatrix clm_tagmatrix
static int clm_multi(const model_t *m, int f) { return f >= 0 && f < m->numframes && m->animscenes[f].framecount > 1; }

static void clm_trail(int effect, float count, const vec3_t omins, const vec3_t omaxs, const vec3_t vmins, const vec3_t vmaxs, entity_t *ent, int color, qbool light, qbool particles, float *a, float *b, float fade)
{
	clm_int(1); clm_int(effect); clm_float(count); clm_data(omins, 12); clm_data(omaxs, 12); clm_data(vmins, 12); clm_data(vmaxs, 12); clm_pointer(ent); clm_int(color); clm_int(light); clm_int(particles); clm_pointer(a); clm_pointer(b); clm_float(fade);
}
#define CL_ParticleTrail clm_trail
#define CL_EntityParticles(e) (clm_int(2), clm_pointer(e))
#define R_DecalSystem_Reset(d) (clm_int(3), clm_pointer(d), memset(d, 0, sizeof(*(d))))
#define CL_Beam_AddPolygons(b) (clm_int(4), clm_pointer(b))
static void clm_light(rtlight_t *l, int isstatic, matrix4x4_t *m, vec3_t color, int style, const char *cube, int shadow, vec_t corona, vec_t a, vec_t b, vec_t c, vec_t d, int flags)
{
	char name[64]; memset(name, 0, sizeof(name)); if (cube) snprintf(name, sizeof(name), "%s", cube);
	clm_int(5); clm_pointer(l); clm_int(isstatic); clm_data(m, 64); clm_data(color, 12); clm_int(style); clm_int(cube != NULL); clm_data(name, 64); clm_int(shadow);
	clm_float(corona); clm_float(a); clm_float(b); clm_float(c); clm_float(d); clm_int(flags);
	l->matrix_lighttoworld = *m; VectorCopy(color, l->color); l->corona_visibility += 1;
}
#define R_RTLight_Update clm_light
static void clm_nonsolid(const vec3_t in, vec3_t out, vec_t radius)
{
	unsigned h = clm_hash3(7, in); clm_int(6); clm_data(in, 12); clm_float(radius);
	out[0] = in[0] + (h & 7); out[1] = in[1] - (h >> 8 & 7); out[2] = in[2] + (h >> 16 & 3) * 0.3f;
}
#undef va
#define va(b, n, ...) (snprintf(b, n, __VA_ARGS__), (b))
#undef dp_strlcpy
#define dp_strlcpy(to, from, n) snprintf(to, n, "%s", from)
#define CL_FindNonSolidLocation clm_nonsolid
static trace_t clm_trace(const vec3_t a, const vec3_t b, int type, prvm_edict_t *pass, int hit, int skip, int skipmaterial, float extend, qbool brush, qbool players, int *net, qbool csqc, qbool surfaces)
{
	trace_t t; unsigned h = clm_hash3(clm_hash3(hit, a), b); int i;
	clm_int(7); clm_data(a, 12); clm_data(b, 12); clm_int(type); clm_pointer(pass); clm_int(hit); clm_int(skip); clm_int(skipmaterial); clm_float(extend); clm_int(brush); clm_int(players); clm_pointer(net); clm_int(csqc); clm_int(surfaces);
	memset(&t, 0, sizeof(t));
	t.fraction = h % 3 ? (h >> 4 & 0xffff) / 65535.0 : 1;
	for (i = 0;i < 3;i++) { t.endpos[i] = a[i] + t.fraction * ((double)b[i] - a[i]); h = clm_hash(h, i); t.plane.normal[i] = ((int)(h & 255) - 128) * 0.0078125f; }
	return t;
}
#define CL_TraceLine clm_trace
// depends on nothing but the arguments, as the Rust may ask once for two entities at the same place
static void clm_lightpoint(float *ambient, float *diffuse, float *dir, const vec3_t p, int flags, float lightmapintensity, float ambientintensity)
{
	unsigned h = clm_hash3(flags * 5 + 3, p); int i;
	for (i = 0;i < 3;i++)
	{
		h = clm_hash(h, i); ambient[i] = (h & 255) * 0.01f * ambientintensity; diffuse[i] = (h >> 8 & 255) * 0.01f * lightmapintensity;
		dir[i] = (h >> 24) < 40 ? 0 : ((int)(h >> 16 & 255) - 128) * 0.02f;
	}
	if (h % 7 == 0) VectorClear(dir);
}
#define R_CompleteLightPoint clm_lightpoint
#undef CL_PointSuperContents
static int clm_contents;
#define CL_PointSuperContents(p) (clm_int(8), clm_data(p, 12), clm_contents)

static int clm_damage[2]; static vec3_t clm_damagefrom; static int clm_read;
#undef MSG_ReadByte
#undef MSG_ReadVector
#define MSG_ReadByte(m) (clm_damage[clm_read++ & 1])
#define MSG_ReadVector(m, v, p) VectorCopy(clm_damagefrom, v)
#define CL_VM_UpdateDmgGlobals(a, b, v) (clm_int(9), clm_int(a), clm_int(b), clm_data(v, 12))
#undef Cmd_Argc
#undef Cmd_Argv
#define Cmd_Argc(cmd) 1
#define Cmd_Argv(cmd, n) ""
