// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/particles_spawn_diff.rs. The whole of cl_particles.c is compiled twice: as the original C (C_*)
// and with XRS_RUST (R_*), so the glue is tested too. Every engine function it calls is a static stand-in here that
// logs its arguments; traces and contents are made up from a hash of the arguments. Vector, matrix, noise and token
// functions are the engine's own.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

const STUBS: &str = r#"
#include <stdarg.h>
#include <stdio.h>
#include "quakedef.h"
#include "cl_collision.h"
#include "image.h"
#include "r_shadow.h"
#include "cl_particles.h"
#include "palette.h"
#undef vsnprintf
#undef snprintf

typedef struct { int kind, i[7]; float f[20]; } ps_log_t;
static ps_log_t *ps_log; static int ps_nlog, ps_maxlog, ps_logging = 1;
static ps_log_t ps_dummy;
static char ps_text[1 << 20]; static int ps_ntext;
static ps_log_t *ps_add(int kind)
{
	if (!ps_logging) return &ps_dummy;
	if (ps_nlog == ps_maxlog) { ps_maxlog = ps_maxlog * 2 + 1024; ps_log = realloc(ps_log, ps_maxlog * sizeof(*ps_log)); }
	memset(&ps_log[ps_nlog], 0, sizeof(*ps_log)); ps_log[ps_nlog].kind = kind;
	return &ps_log[ps_nlog++];
}
static void ps_print(const char *s) { int n = strlen(s); if (ps_ntext + n + 1 < (int)sizeof(ps_text)) { memcpy(ps_text + ps_ntext, s, n + 1); ps_ntext += n; } }
static int ps_vprint(const char *f, va_list a) { char b[MAX_INPUTLINE]; int n = vsnprintf(b, sizeof(b), f, a); ps_print(b); return n; }
static void ps_Con_Printf(const char *f, ...) { va_list a; va_start(a, f); ps_vprint(f, a); va_end(a); }
static void ps_Con_DPrintf(const char *f, ...) { va_list a; va_start(a, f); ps_print("developer: "); ps_vprint(f, a); va_end(a); }
#define Con_Printf ps_Con_Printf
#define Con_DPrintf ps_Con_DPrintf
#undef Sys_Error
#define Sys_Error(...) abort()
static char *ps_va(char *b, size_t n, const char *f, ...) { va_list a; va_start(a, f); vsnprintf(b, n, f, a); va_end(a); return b; }
#define va ps_va
static int ps_dpsnprintf(char *b, size_t n, const char *f, ...) { int r; va_list a; va_start(a, f); r = vsnprintf(b, n, f, a); va_end(a); return r; }
#define dpsnprintf ps_dpsnprintf
static unsigned ps_hash(const float *a, int n) { unsigned h = 2166136261u, u; int k; for (k = 0; k < n; k++) { memcpy(&u, a + k, 4); if (a[k] != a[k]) u = 0x7fc00000; h = (h ^ (u >> 8)) * 16777619u; h ^= h >> 15; } return h; }
static int ps_bytes(const void *p, int n) { unsigned h = 2166136261u; int k; for (k = 0; k < n; k++) h = (h ^ ((const unsigned char *)p)[k]) * 16777619u; return h; }

static client_state_t ps_cl; static client_static_t ps_cls; static r_refdef_t ps_refdef; static model_t ps_world; static entity_t ps_ents[256]; static viddef_t ps_vid; static gamemode_t ps_gamemode; static sizebuf_t ps_message;
static char ps_com_token[MAX_INPUTLINE]; static unsigned ps_com_token_len; static int ps_image_width, ps_image_height; static unsigned char ps_palette[256][3];
static mempool_t *ps_tempmempool; static cvar_t ps_extend, ps_swim, ps_edges;
#define cl ps_cl
#define cls ps_cls
#define r_refdef ps_refdef
#define vid ps_vid
#define gamemode ps_gamemode
#define cl_message ps_message
#define com_token ps_com_token
#define com_token_len ps_com_token_len
#define image_width ps_image_width
#define image_height ps_image_height
#define palette_rgb ps_palette
#define tempmempool ps_tempmempool
#define collision_extendmovelength ps_extend
#define sv_gameplayfix_swiminbmodels ps_swim
#define r_showparticleedges ps_edges
#define MSG_ReadVector(a, b, c) VectorClear(b)

static cvar_t *ps_cvars[64]; static int ps_ncvars;
static void ps_setcvar(cvar_t *c, const char *s) { c->value = atof(s); c->integer = (int)c->value; }
static void ps_RegisterVariable(cvar_t *c) { ps_cvars[ps_ncvars++] = c; ps_setcvar(c, c->string); }
#define Cvar_RegisterVariable ps_RegisterVariable
#define Cmd_AddCommand(a, b, c, d) ((void)(c))
static void (*ps_start)(void), (*ps_newmap)(void);
#define R_RegisterModule(name, start, shutdown, newmap, a, b) (ps_start = start, ps_newmap = newmap, (void)shutdown)
#undef Mem_Alloc
#undef Mem_Free
#define Mem_Alloc(pool, size) calloc(1, size)
#define Mem_Free(p) free(p)

// files
static struct { char name[64]; char *data; int len; } ps_files[4];
static unsigned char *ps_LoadFile(const char *path, mempool_t *pool, qbool quiet, fs_offset_t *size)
{
	int k; ps_print("load "); ps_print(path); ps_print("\n");
	for (k = 0; k < 4; k++) if (ps_files[k].data && !strcmp(ps_files[k].name, path))
	{
		unsigned char *p = calloc(1, ps_files[k].len + 1); memcpy(p, ps_files[k].data, ps_files[k].len);
		if (size) *size = ps_files[k].len;
		return p;
	}
	return NULL;
}
#define FS_LoadFile ps_LoadFile

// textures: numbers instead of pointers
static int ps_hasfont, ps_hasbeam;
static skinframe_t *ps_External(const char *name, int flags, qbool complain, qbool fallback)
{
	static skinframe_t s[16]; static int n; skinframe_t *f; ps_log_t *l = ps_add(20);
	l->i[0] = ps_bytes(name, strlen(name)); l->i[1] = flags; l->i[2] = complain * 2 + fallback;
	if (!fallback && !ps_hasfont) return NULL;
	image_width = 1024; image_height = 2048;
	f = &s[n++ & 15]; f->base = (rtexture_t *)(size_t)(ps_bytes(name, strlen(name)) & 0xffff);
	return f;
}
#define R_SkinFrame_LoadExternal ps_External
static skinframe_t *ps_Internal(const char *name, int flags, const unsigned char *data, int w, int h, int a, int b, int c, qbool srgb)
{
	static skinframe_t s; ps_log_t *l = ps_add(21);
	l->i[0] = ps_bytes(name, strlen(name)); l->i[1] = flags; l->i[2] = ps_bytes(data, w * h * 4); l->i[3] = w; l->i[4] = h; l->i[5] = srgb;
	s.base = (rtexture_t *)(size_t)77; return &s;
}
#define R_SkinFrame_LoadInternalBGRA ps_Internal
#define R_SkinFrame_MarkUsed(s) ps_add(22)
static rtexture_t *ps_textureimage(rtexturepool_t *pool, const char *name, qbool complain, int flags, qbool fix, qbool srgb)
{
	ps_log_t *l = ps_add(23); l->i[0] = ps_bytes(name, strlen(name)); l->i[1] = flags; l->i[2] = complain * 4 + fix * 2 + srgb;
	return ps_hasbeam ? (rtexture_t *)(size_t)88 : NULL;
}
#define loadtextureimage ps_textureimage
static rtexture_t *ps_Texture2D(rtexturepool_t *pool, const char *name, int w, int h, const unsigned char *data, textype_t type, int flags, int mip, const unsigned int *pal)
{
	ps_log_t *l = ps_add(24); l->i[0] = ps_bytes(name, strlen(name)); l->i[1] = flags; l->i[2] = ps_bytes(data, w * h * 4); l->i[3] = w; l->i[4] = h; l->i[5] = type; l->i[6] = mip;
	return (rtexture_t *)(size_t)99;
}
#define R_LoadTexture2D ps_Texture2D
#define R_AllocTexturePool() NULL
#define R_FreeTexturePool(p) ((void)(p))

// the world
static int ps_contents(unsigned h)
{
	static const int c[16] = {0, 0, 0, 0, 0, 0, 0, 2, 2, 4, 8, 1, 0x80, 0x10, 3, 0x22};
	return c[(h >> 7) & 15];
}
static trace_t ps_TracePoint(const vec3_t p, int type, prvm_edict_t *e, int a, int b, int c, qbool d, qbool f, int *g, qbool h)
{
	trace_t t; ps_log_t *l = ps_add(1);
	VectorCopy(p, l->f); l->i[0] = type; l->i[1] = a; l->i[2] = b; l->i[3] = c; l->i[4] = d * 4 + f * 2 + h;
	memset(&t, 0, sizeof(t)); t.startsupercontents = ps_contents(ps_hash(p, 3));
	return t;
}
#define CL_TracePoint ps_TracePoint
static trace_t ps_TraceLine(const vec3_t s, const vec3_t e, int type, prvm_edict_t *ed, int hit, int skip, int skipm, float extend, qbool a, qbool b, int *ent, qbool c, qbool d)
{
	trace_t t; ps_log_t *l = ps_add(2); float both[6]; unsigned h; int k;
	VectorCopy(s, l->f); VectorCopy(e, l->f + 3); l->f[6] = extend; l->i[0] = type; l->i[1] = hit; l->i[2] = skip; l->i[3] = skipm; l->i[4] = a * 8 + b * 4 + c * 2 + d; l->i[5] = ent != NULL;
	VectorCopy(s, both); VectorCopy(e, both + 3); h = ps_hash(both, 6);
	memset(&t, 0, sizeof(t));
	t.fraction = (h & 3) ? ((h >> 2) & 1023) / 1023.7 : 1;
	for (k = 0; k < 3; k++) t.endpos[k] = s[k] + t.fraction * (e[k] - (double)s[k]);
	t.plane.normal[(h >> 12) % 3] = ((h >> 14) & 1) ? 1 : -1;
	if ((h >> 15) & 1) { t.plane.normal[0] = 0.6f; t.plane.normal[1] = 0; t.plane.normal[2] = 0.8f; }
	if (!((h >> 16) & 15)) t.hitq3surfaceflags |= Q3SURFACEFLAG_NOIMPACT;
	if (!((h >> 20) & 3)) t.hitq3surfaceflags |= Q3SURFACEFLAG_NOMARKS;
	if (!((h >> 22) & 15)) t.startsupercontents |= SUPERCONTENTS_NODROP;
	if (!((h >> 28) & 15)) t.startsupercontents |= SUPERCONTENTS_SOLID;
	if (ent) *ent = h >> 24;
	return t;
}
#define CL_TraceLine ps_TraceLine
static void ps_Stain(const vec3_t o, float radius, int a, int b, int c, int d, int e, int f, int g, int h)
{
	ps_log_t *l = ps_add(3); VectorCopy(o, l->f); l->f[3] = radius; l->f[4] = h;
	l->i[0] = a; l->i[1] = b; l->i[2] = c; l->i[3] = d; l->i[4] = e; l->i[5] = f; l->i[6] = g;
}
#define R_Stain ps_Stain
static void ps_Splat(const vec3_t o, const vec3_t n, float r, float g, float b, float a, float s1, float t1, float s2, float t2, float size)
{
	ps_log_t *l = ps_add(4); float v[9] = {r, g, b, a, s1, t1, s2, t2, size}; VectorCopy(o, l->f); VectorCopy(n, l->f + 3); memcpy(l->f + 6, v, sizeof(v));
	if (ps_logging) l->i[0] = rand(); // the real one uses it too
}
#define R_DecalSystem_SplatEntities ps_Splat
static void ps_light(ps_log_t *l, matrix4x4_t *m, const char *name, int shadow)
{
	VectorCopy(m->m[0], l->f); VectorCopy(m->m[1], l->f + 3); VectorCopy(m->m[2], l->f + 6); l->f[9] = m->m[0][3]; l->f[10] = m->m[1][3]; l->f[11] = m->m[2][3];
	l->i[0] = name ? ps_bytes(name, strlen(name)) : 0; l->i[1] = shadow;
}
static void ps_LightFlash(entity_render_t *ent, matrix4x4_t *m, float radius, float red, float green, float blue, float decay, float lifetime, char *name, int style, int shadow, vec_t corona, vec_t coronasize, vec_t ambient, vec_t diffuse, vec_t specular, int flags)
{
	ps_log_t *l = ps_add(5); float v[6] = {radius, red, green, blue, decay, lifetime}; ps_light(l, m, name, shadow); memcpy(l->f + 12, v, sizeof(v)); l->i[2] = style; l->i[3] = flags; l->i[4] = ent != NULL;
	l = ps_add(6); l->f[0] = corona; l->f[1] = coronasize; l->f[2] = ambient; l->f[3] = diffuse; l->f[4] = specular;
}
#define CL_AllocLightFlash ps_LightFlash
static void ps_RTLight(rtlight_t *light, int isstatic, matrix4x4_t *m, vec3_t color, int style, const char *name, int shadow, vec_t corona, vec_t coronasize, vec_t ambient, vec_t diffuse, vec_t specular, int flags)
{
	ps_log_t *l = ps_add(7); ps_light(l, m, name, shadow); VectorCopy(color, l->f + 12); l->i[2] = style; l->i[3] = flags; l->i[4] = isstatic; l->i[5] = light - r_refdef.scene.templights;
	l = ps_add(6); l->f[0] = corona; l->f[1] = coronasize; l->f[2] = ambient; l->f[3] = diffuse; l->f[4] = specular;
}
#define R_RTLight_Update ps_RTLight
static void ps_Explosion(const vec3_t o) { ps_log_t *l = ps_add(8); VectorCopy(o, l->f); }
#define R_NewExplosion ps_Explosion
#define R_MeshQueue_AddTransparent(a, b, c, d, e, f) ((void)(c))

// drawing is tested by tests/particles_diff.rs
#define RSurf_FogVertex ((float (*)(const float *))NULL)
#define R_CompleteLightPoint(...) ((void)0)
#define R_DebugLine ((void (*)(vec3_t, vec3_t))NULL)
#define RSurf_ActiveModelEntity(a, b, c, d) ((void)0)
#define GL_DepthMask(a) ((void)0)
#define GL_DepthRange(a, b) ((void)0)
#define GL_PolygonOffset(a, b) ((void)0)
#define GL_DepthTest(a) ((void)0)
#define GL_CullFace(a) ((void)0)
#define GL_BlendFunc(a, b) ((void)0)
#define R_SetupShader_Generic(t, a, b, c) ((void)0)
#define R_Mesh_PrepareVertices_Generic_Arrays(n, v, c, t) ((void)0)
#define R_Mesh_Draw(a, b, c, d, e, f, g, h, i_, j) ((void)0)
#define R_CalcBeam_Vertex3f(a, b, c, d) ((void)0)
"#;

/// the engine's noise, or with ps_dim darkened at random, so that smoke pictures come out too faint and are redone
const DIM_NOISE: &str = r#"
static int ps_dim;
static void ps_noise(unsigned char *n, int size, int grid)
{
	int k, scale; ps_fractalnoise(n, size, grid);
	if (ps_dim) for (k = 0, scale = 90 + rand() % 166; k < size * size; k++) n[k] = n[k] * scale / 255;
}
#undef fractalnoise
#define fractalnoise ps_noise
"#;

const DRIVER: &str = r#"
typedef struct { int op, i[8]; unsigned seed; float a[3], b[3], c[3], d[3], f[24]; } ps_op_t;
typedef struct { const particle_t *particles; const ps_log_t *log; const char *text; const char *names; int num, free, max, nlog, next, numlights; float trail; float tex[256][5]; } ps_result_t;
static void ps_clear(void) { ps_nlog = 0; ps_ntext = 0; ps_text[0] = 0; }
static void ps_result(ps_result_t *r, int next)
{
	int k;
	r->particles = cl.particles; r->log = ps_log; r->text = ps_text; r->names = particleeffectname[0]; r->num = cl.num_particles; r->free = cl.free_particle; r->max = cl.max_particles; r->nlog = ps_nlog; r->next = next;
	r->numlights = r_refdef.scene.numlights; r->trail = ps_ents[1].persistent.trail_time;
	for (k = 0; k < 256; k++) { r->tex[k][0] = (float)(size_t)particletexture[k].texture; r->tex[k][1] = particletexture[k].s1; r->tex[k][2] = particletexture[k].t1; r->tex[k][3] = particletexture[k].s2; r->tex[k][4] = particletexture[k].t2; }
}
void SIDE(ps_init)(const unsigned char *palette)
{
	memcpy(ps_palette, palette, sizeof(ps_palette)); CL_Particles_Init(); R_Particles_Init(); ps_extend.value = 16; r_refdef.view.quality = 1; r_refdef.view.forward[0] = 1;
}
int SIDE(ps_cvar)(const char *name, const char *value)
{
	int k; for (k = 0; k < ps_ncvars; k++) if (!strcmp(ps_cvars[k]->name, name)) { ps_setcvar(ps_cvars[k], value); return 1; }
	return 0;
}
void SIDE(ps_file)(int k, const char *name, const char *data, int len) { free(ps_files[k].data); ps_files[k].data = NULL; if (!data) return; memcpy(ps_files[k].name, name, strlen(name) + 1); ps_files[k].data = malloc(len + 1); memcpy(ps_files[k].data, data, len); ps_files[k].len = len; }
// world and settings: i: game mode, srgb, has a world, number of lights, swim fix, room for particles (0: keep them)
void SIDE(ps_world)(const int *i, const float *f, double time, double oldtime, unsigned allow)
{
	int k; ps_gamemode = i[0]; vid.sRGB3D = i[1]; cl.worldmodel = i[2] ? &ps_world : NULL; r_refdef.scene.numlights = i[3]; ps_swim.integer = i[4];
	if (i[5]) { free(cl.particles); cl.particles = calloc(i[5], sizeof(particle_t)); cl.max_particles = i[5]; cl.num_particles = 0; cl.free_particle = 0; }
	VectorCopy(f, ps_world.normalmins); VectorCopy(f + 3, ps_world.normalmaxs); cl.movevars_gravity = f[6];
	cl.time = time; cl.oldtime = oldtime; cl.particles_updatetime = oldtime; cl.entities = ps_ents;
	for (k = 0; k < 256; k++) ps_ents[k].render.allowdecals = (allow >> (k & 31)) & 1;
	memcpy(cl.worldbasename, "test", 5); memcpy(cl.worldnamenoextension, "maps/test", 10); if (!i[2]) cl.worldbasename[0] = 0;
}
void SIDE(ps_load)(int start, int font, int beam, unsigned seed, ps_result_t *r) { ps_clear(); srand(seed); ps_hasfont = font; ps_hasbeam = beam; ps_dim = seed & 1; if (start) ps_start(); else ps_newmap(); ps_result(r, rand()); }
int SIDE(ps_index)(const char *name) { return CL_ParticleEffectIndexForName(name); }
static void ps_run(const ps_op_t *o)
{
	const int *i = o->i; const float *f = o->f; float tint[2][4]; particle_t *p; ps_log_t *l;
	memcpy(tint, f + 2, sizeof(tint));
	switch (o->op)
	{
	case 0: (i[1] ? CL_ParticleTrail : CL_ParticleBox)(i[0], f[0], o->a, o->b, o->c, o->d, i[2] ? &ps_ents[1] : NULL, i[3], i[4], i[5], i[6] ? tint[0] : NULL, i[6] ? tint[1] : NULL, f[1]); break;
	case 1: CL_ParticleEffect(i[0], f[0], o->a, o->b, o->c, o->d, NULL, i[3]); break;
	case 2:
		p = CL_NewParticle(o->a, i[0], i[1], i[2], i[3], f[0], f[1], f[2], f[3], f[4], f[5], o->b[0], o->b[1], o->b[2], o->c[0], o->c[1], o->c[2], f[6], f[7], f[8], f[9], i[4] & 1, f[10], f[11], (pblend_t)((i[4] >> 1) & 3), (porientation_t)((i[4] >> 3) % 5), i[5], i[6], i[7], f[12], f[13], f[14], f[15], i[4] & 64 ? tint[0] : NULL);
		l = ps_add(30); l->i[0] = p ? p - cl.particles : -1; break;
	case 3: CL_ParticleExplosion(o->a); break;
	case 4: CL_ParticleExplosion2(o->a, i[0], i[1]); break;
	case 5: CL_ParticleCube(o->a, o->b, o->c, i[0], i[1], f[0], f[1]); break;
	case 6: CL_ParticleRain(o->a, o->b, o->c, i[0], i[1], i[2]); break;
	case 7: Matrix4x4_CreateFromQuakeEntity(&ps_ents[2].render.matrix, o->a[0], o->a[1], o->a[2], 10, 20, 30, 1); CL_EntityParticles(&ps_ents[2]); break;
	case 8: CL_SpawnDecalParticleForSurface(i[0], o->a, o->b, i[1], i[2], i[3], f[0], f[1]); break;
	case 9: CL_SpawnDecalParticleForPoint(o->a, f[2], f[0], f[1], i[3], i[1], i[2]); break;
	case 10: CL_NewQuakeParticle(o->a, i[0], i[1], i[2], f[0], o->b[0], o->b[1], o->b[2], o->c[0], o->c[1], o->c[2], f[1], f[2], f[3], f[4], f[5]); break;
	case 11: cl.time += f[0]; R_DrawParticles(); break;
	}
}
void SIDE(ps_call)(const ps_op_t *o, float trail, ps_result_t *r)
{
	ps_clear(); ps_ents[1].persistent.trail_time = trail; srand(o->seed); ps_run(o); ps_result(r, rand());
}
// benchmark: seconds for `n` ops, over and over; the particles start at none each round
double SIDE(ps_bench)(const ps_op_t *o, int n, int rounds)
{
	struct timespec a, b; int k, r; ps_logging = 0; srand(1);
	clock_gettime(CLOCK_MONOTONIC, &a);
	for (r = 0; r < rounds; r++) { memset(cl.particles, 0, cl.num_particles * sizeof(particle_t)); cl.num_particles = cl.free_particle = 0; for (k = 0; k < n; k++) ps_run(o + k); }
	clock_gettime(CLOCK_MONOTONIC, &b); ps_logging = 1;
	return (b.tv_sec - a.tv_sec) + (b.tv_nsec - a.tv_nsec) * 1e-9;
}
"#;

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    let src = read("cl_particles.c");
    let (common, mathlib, matrixlib, noise) = (read("common.c"), read("mathlib.c"), read("matrixlib.c"), read("fractalnoise.c"));
    read("cl_particles.h");
    read("mathlib.h");

    // the names the file exports, which both copies define
    let mut names: Vec<&str> = src.lines().filter_map(|l| l.strip_prefix("cvar_t ")?.split_whitespace().next()).collect();
    names.extend("particletype particleeffectname numparticleeffectinfo particleeffectinfo ramp1 ramp2 ramp3 decalskinframe baselineparticleeffectinfo particlefontwidth particlefontheight particlefontcellwidth particlefontcellheight particlefontrows particlefontcols particle_elements particle_vertex3f particle_texcoord2f particle_color4f".split(' '));
    names.extend("CL_ParticleEffectIndexForName CL_ParticleEffectNameForIndex CL_ReadPointFile_f CL_Particles_Init CL_Particles_Shutdown CL_SpawnDecalParticleForSurface CL_SpawnDecalParticleForPoint CL_NewParticle CL_NewQuakeParticle CL_ParticleTrail CL_ParticleBox CL_ParticleEffect CL_EntityParticles CL_ParseParticleEffect CL_ParticleExplosion CL_ParticleExplosion2 CL_ParticleCube CL_ParticleRain R_Particles_Init R_DrawParticles".split(' '));
    for (side, def) in [("C", ""), ("R", "#define XRS_RUST\n")] {
        let mut c = String::from("#include <time.h>\n");
        for n in &names {
            c += &format!("#define {n} {side}_ps_{n}\n");
        }
        c += STUBS;
        for (text, name) in [
            (function(&mathlib, "void AngleVectors ("), "AngleVectors"),
            // its debugging block in #if 0 ends with a brace at the start of a line, where function() stops
            (function(&mathlib, "void AnglesFromVectors (") + "\n#endif\n}\n", "AnglesFromVectors"),
            (function(&mathlib, "float VectorNormalizeLength ("), "VectorNormalizeLength"),
            (function(&mathlib, "void VectorVectors("), "VectorVectors"),
            (function(&matrixlib, "void Matrix4x4_CreateTranslate ("), "Matrix4x4_CreateTranslate"),
            (function(&matrixlib, "void Matrix4x4_CreateFromQuakeEntity("), "Matrix4x4_CreateFromQuakeEntity"),
            (function(&matrixlib, "void Matrix4x4_OriginFromMatrix ("), "Matrix4x4_OriginFromMatrix"),
            (function(&matrixlib, "void Matrix4x4_Scale ("), "Matrix4x4_Scale"),
            (function(&noise, "void fractalnoise("), "fractalnoise"),
            (function(&common, "qbool COM_ParseToken_Simple("), "COM_ParseToken_Simple"),
            (function(&common, "size_t dp__strlcpy("), "dp__strlcpy"),
        ] {
            c += &format!("#define {name} ps_{name}\nstatic {text}");
        }
        c += DIM_NOISE;
        c += "#define m_bytenormals ps_bytenormals\nstatic ";
        c += &span(&mathlib, "float m_bytenormals[NUMVERTEXNORMALS][3] =", "};\n");
        c += def;
        c += &src;
        c += &format!("\n#define SIDE(x) {side}_##x\n");
        c += DRIVER;
        compile_engine_c(engine, out, &format!("xrs_{}_particles_spawn", side.to_lowercase()), &c);
    }
}
