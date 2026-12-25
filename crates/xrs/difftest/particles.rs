// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/particles_diff.rs. R_DrawParticles and R_DrawParticle_TransparentCallback are compiled twice
// from the same source: as the original C (C_*), and with XRS_RUST (R_*), so the glue that fills the records for the
// Rust is tested too. Every engine function they call is a static stub here that logs its arguments; traces and
// contents are made up from a hash of the arguments.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

const STUBS: &str = r#"
#include "quakedef.h"
#include "cl_collision.h"
#include "image.h"
#include "r_shadow.h"
#include "cl_particles.h"

typedef struct { int kind, i[8]; float f[8]; } pt_log_t;
static pt_log_t *pt_log; static int pt_nlog, pt_maxlog, pt_logging = 1;
static pt_log_t pt_dummy;
static pt_log_t *pt_add(int kind)
{
	if (!pt_logging) return &pt_dummy;
	if (pt_nlog == pt_maxlog) { pt_maxlog = pt_maxlog * 2 + 1024; pt_log = realloc(pt_log, pt_maxlog * sizeof(*pt_log)); }
	memset(&pt_log[pt_nlog], 0, sizeof(*pt_log)); pt_log[pt_nlog].kind = kind;
	return &pt_log[pt_nlog++];
}
static unsigned pt_hash(const float *a, int n) { unsigned h = 2166136261u, u; int k; for (k = 0; k < n; k++) { memcpy(&u, a + k, 4); h = (h ^ (u >> 8)) * 16777619u; h ^= h >> 15; } return h; }

static client_state_t pt_cl; static r_refdef_t pt_refdef; static model_t pt_world; static entity_render_t pt_worldent;
static cvar_t pt_cv[24];
#define cl pt_cl
#define r_refdef pt_refdef
#define cl_particles_alpha pt_cv[0]
#define cl_particles_size pt_cv[1]
#define r_drawparticles_nearclip_min pt_cv[2]
#define r_drawparticles_nearclip_max pt_cv[3]
#define r_showparticleedges pt_cv[4]
#define r_drawparticles pt_cv[5]
#define r_drawparticles_drawdistance pt_cv[6]
#define cl_particles_collisions pt_cv[7]
#define collision_extendmovelength pt_cv[8]
#define cl_decals pt_cv[9]
#define cl_decals_newsystem_bloodsmears pt_cv[10]
#define cl_particles_blood_decal_scalemin pt_cv[11]
#define cl_particles_blood_decal_scalemax pt_cv[12]
#define cl_particles_blood_decal_alpha pt_cv[13]
#define cl_particles_visculling pt_cv[14]
#define sv_gameplayfix_swiminbmodels pt_cv[15]

static int pt_contents(unsigned h)
{
	static const int c[16] = {0, 0, 0, 0, 0, 0, 0, 2, 2, 4, 8, 1, 0x80, 0x10, 3, 0x22};
	return c[(h >> 7) & 15];
}
static trace_t pt_TracePoint(const vec3_t p, int type, prvm_edict_t *e, int a, int b, int c, qbool d, qbool f, int *g, qbool h)
{
	trace_t t; pt_log_t *l = pt_add(1);
	VectorCopy(p, l->f); l->i[0] = type; l->i[1] = a; l->i[2] = b; l->i[3] = c; l->i[4] = d * 4 + f * 2 + h;
	memset(&t, 0, sizeof(t)); t.startsupercontents = pt_contents(pt_hash(p, 3));
	return t;
}
#define CL_TracePoint pt_TracePoint
static trace_t pt_TraceLine(const vec3_t s, const vec3_t e, int type, prvm_edict_t *ed, int hit, int skip, int skipm, float extend, qbool a, qbool b, int *ent, qbool c, qbool d)
{
	trace_t t; pt_log_t *l = pt_add(2); float both[6]; unsigned h; int k;
	VectorCopy(s, l->f); VectorCopy(e, l->f + 3); l->f[6] = extend; l->i[0] = type; l->i[1] = hit; l->i[2] = skip; l->i[3] = skipm; l->i[4] = a * 8 + b * 4 + c * 2 + d;
	VectorCopy(s, both); VectorCopy(e, both + 3); h = pt_hash(both, 6);
	memset(&t, 0, sizeof(t));
	t.fraction = (h & 3) ? ((h >> 2) & 1023) / 1024.0 : 1;
	for (k = 0; k < 3; k++) t.endpos[k] = s[k] + t.fraction * (e[k] - (double)s[k]);
	t.plane.normal[(h >> 12) % 3] = ((h >> 14) & 1) ? 1 : -1;
	if ((h >> 15) & 1) { t.plane.normal[0] = 0.6f; t.plane.normal[1] = 0; t.plane.normal[2] = 0.8f; }
	if (!((h >> 16) & 15)) t.hitq3surfaceflags |= Q3SURFACEFLAG_NOIMPACT;
	if (!((h >> 20) & 3)) t.hitq3surfaceflags |= Q3SURFACEFLAG_NOMARKS;
	if (!((h >> 22) & 15)) t.startsupercontents |= SUPERCONTENTS_NODROP;
	if (!((h >> 25) & 15)) t.hitsupercontents |= SUPERCONTENTS_NODROP;
	if (!((h >> 28) & 15)) t.startsupercontents |= SUPERCONTENTS_SOLID;
	*ent = h >> 24;
	return t;
}
#define CL_TraceLine pt_TraceLine
static void pt_Stain(const vec3_t o, float radius, int a, int b, int c, int d, int e, int f, int g, int h)
{
	pt_log_t *l = pt_add(3); VectorCopy(o, l->f); l->f[3] = radius;
	l->i[0] = a; l->i[1] = b; l->i[2] = c; l->i[3] = d; l->i[4] = e; l->i[5] = f; l->i[6] = g; l->i[7] = h;
}
#define R_Stain pt_Stain
static void pt_Decal(int ent, const vec3_t o, const vec3_t n, int c1, int c2, int tex, float size, float alpha)
{
	pt_log_t *l = pt_add(4); VectorCopy(o, l->f); VectorCopy(n, l->f + 3); l->f[6] = size; l->f[7] = alpha;
	l->i[0] = ent; l->i[1] = c1; l->i[2] = c2; l->i[3] = tex; l->i[4] = rand(); // the real one uses it too
}
#define CL_SpawnDecalParticleForSurface pt_Decal
// not inlined, as in the engine, where it is in another file
static __attribute__((noinline)) void pt_AddTransparent(int cat, const vec3_t c, void (*cb)(const entity_render_t *, const rtlight_t *, int, int *), const entity_render_t *e, int i, const rtlight_t *r)
{
	pt_log_t *l = pt_add(5); VectorCopy(c, l->f); l->i[0] = cat; l->i[1] = cb != NULL; l->i[2] = e != NULL; l->i[3] = i; l->i[4] = r != NULL;
	pt_dummy.i[3] += i;
}
#define R_MeshQueue_AddTransparent pt_AddTransparent
static mleaf_t pt_leafs[64];
static mleaf_t *pt_PointInLeaf(model_t *m, const vec3_t p) { unsigned h = pt_hash(p, 3) >> 9 & 63; return h ? pt_leafs + h : NULL; }
static float pt_Fog(const float *v) { pt_log_t *l = pt_add(6); VectorCopy(v, l->f); return (pt_hash(v, 3) & 255) / 255.0f; }
#define RSurf_FogVertex pt_Fog
static void pt_Light(float *a, float *d, float *dir, const vec3_t p, const int flags, float li, float ai)
{
	pt_log_t *l = pt_add(7); unsigned h = pt_hash(p, 3); int k; VectorCopy(p, l->f); l->f[3] = li; l->f[4] = ai; l->i[0] = flags;
	for (k = 0; k < 3; k++) { a[k] = ((h >> k * 5) & 31) / 31.0f; d[k] = ((h >> (15 + k * 5)) & 31) / 31.0f; dir[k] = 0; }
}
#define R_CompleteLightPoint pt_Light
static void pt_Line(vec3_t a, vec3_t b) { pt_log_t *l = pt_add(8); VectorCopy(a, l->f); VectorCopy(b, l->f + 3); }
#define R_DebugLine pt_Line
#define RSurf_ActiveModelEntity(a, b, c, d) (pt_add(9)->i[0] = (a) == &pt_worldent)
#define GL_DepthMask(a) (pt_add(10)->i[0] = (a))
#define GL_DepthRange(a, b) (pt_add(11)->f[1] = (b))
#define GL_PolygonOffset(a, b) pt_add(12)
#define GL_DepthTest(a) (pt_add(13)->i[0] = (a))
#define GL_CullFace(a) (pt_add(14)->i[0] = (a))
#define GL_BlendFunc(a, b) do { pt_log_t *l = pt_add(15); l->i[0] = (a); l->i[1] = (b); } while (0)
#define R_SetupShader_Generic(t, a, b, c) (pt_add(16)->i[0] = (int)(size_t)(t))
#define R_Mesh_PrepareVertices_Generic_Arrays(n, v, c, t) (pt_add(17)->i[0] = (n))
#define R_Mesh_Draw(a, b, c, d, e, f, g, h, i_, j) do { pt_log_t *l = pt_add(18); l->i[0] = (a); l->i[1] = (b); l->i[2] = (c); l->i[3] = (d); } while (0)
#undef Mem_Alloc
#undef Mem_Free
#define Mem_Alloc(pool, size) calloc(1, size)
#define Mem_Free(p) free(p)

static particletype_t particletype[pt_total];
static int particlepalette[256];
static float particle_vertex3f[MESHQUEUE_TRANSPARENT_BATCHSIZE*12], particle_texcoord2f[MESHQUEUE_TRANSPARENT_BATCHSIZE*8], particle_color4f[MESHQUEUE_TRANSPARENT_BATCHSIZE*16];
static unsigned short particle_elements[MESHQUEUE_TRANSPARENT_BATCHSIZE*6];
"#;

const DRIVER: &str = r#"
typedef struct { float f[24]; int i[16]; double time, updatetime; } pt_setup_t;
static unsigned char pt_pvs[8];
void xrs_pt_setup(const pt_setup_t *s, const float *tex, const int *palette, int lighting, const unsigned char *pvs)
{
	int k;
	for (k = 0; k < 16; k++) { pt_cv[k].value = s->f[k]; pt_cv[k].integer = (int)s->f[k]; }
	VectorSet(r_refdef.view.origin, s->f[16], s->f[17], s->f[18]);
	{ vec3_t angles; VectorSet(angles, s->f[19], s->f[20], s->f[21]); double p = angles[0], y = angles[1];
	  VectorSet(r_refdef.view.forward, cos(p) * cos(y), cos(p) * sin(y), -sin(p));
	  VectorSet(r_refdef.view.left, -sin(y), cos(y), 0);
	  VectorSet(r_refdef.view.up, sin(p) * cos(y), sin(p) * sin(y), cos(p)); }
	r_refdef.view.colorscale = s->f[22]; r_refdef.view.quality = s->f[23];
	r_refdef.view.useperspective = s->i[0]; r_refdef.fogenabled = s->i[1];
	r_refdef.viewcache.world_novis = s->i[2]; r_refdef.scene.worldmodel = s->i[3] ? &pt_world : NULL;
	pt_world.brush.PointInLeaf = s->i[4] ? pt_PointInLeaf : NULL;
	r_refdef.viewcache.world_pvsbits = pt_pvs; memcpy(pt_pvs, pvs, 8);
	r_refdef.scene.worldentity = &pt_worldent; r_refdef.scene.lightmapintensity = 0.7f; r_refdef.scene.ambientintensity = 0.2f;
	VectorSet(r_refdef.fogcolor, 0.3f, 0.5f, 0.77f);
	r_refdef.scene.time = s->time;
	for (k = 0; k < 64; k++) pt_leafs[k].clusterindex = k - 3;
	cl.time = s->time; cl.particles_updatetime = s->updatetime; cl.movevars_gravity = 800;
	for (k = 0; k < 256; k++) { particlepalette[k] = palette[k]; particletexture[k].texture = (rtexture_t *)(size_t)(k / 40 + 1); particletexture[k].s1 = tex[k*4]; particletexture[k].t1 = tex[k*4+1]; particletexture[k].s2 = tex[k*4+2]; particletexture[k].t2 = tex[k*4+3]; }
	for (k = 0; k < pt_total; k++) particletype[k].lighting = (lighting >> k) & 1;
	r_refdef.stats[r_stat_particles] = 0;
}
void xrs_pt_clock(double time, double updatetime) { cl.time = time; cl.particles_updatetime = updatetime; }
// loads the particles, runs one side, returns what it left: counts, updatetime, next rand(), log
void xrs_pt_sim(int rust, const particle_t *p, int num, int freep, int maxp, unsigned seed, particle_t *out, int *counts, double *updatetime, const pt_log_t **log)
{
	cl.particles = calloc(maxp, sizeof(particle_t)); memcpy(cl.particles, p, num * sizeof(particle_t));
	cl.num_particles = num; cl.free_particle = freep; cl.max_particles = maxp; pt_nlog = 0;
	srand(seed);
	if (rust) R_R_DrawParticles(); else C_R_DrawParticles();
	counts[0] = cl.num_particles; counts[1] = cl.free_particle; counts[2] = cl.max_particles; counts[3] = rand(); counts[4] = pt_nlog;
	*updatetime = cl.particles_updatetime; *log = pt_log;
	memcpy(out, cl.particles, num * sizeof(particle_t)); free(cl.particles); cl.particles = NULL;
}
void xrs_pt_verts(int rust, const particle_t *p, int *list, int n, float *v, float *t, float *c, int *counts, const pt_log_t **log)
{
	cl.particles = (particle_t *)p; pt_nlog = 0; r_refdef.stats[r_stat_particles] = 0;
	memset(particle_vertex3f, 0x41, sizeof(particle_vertex3f)); memset(particle_texcoord2f, 0x41, sizeof(particle_texcoord2f)); memset(particle_color4f, 0x41, sizeof(particle_color4f));
	if (rust) R_R_DrawParticle_TransparentCallback(NULL, NULL, n, list); else C_R_DrawParticle_TransparentCallback(NULL, NULL, n, list);
	memcpy(v, particle_vertex3f, sizeof(particle_vertex3f)); memcpy(t, particle_texcoord2f, sizeof(particle_texcoord2f)); memcpy(c, particle_color4f, sizeof(particle_color4f));
	counts[0] = pt_nlog; counts[1] = r_refdef.stats[r_stat_particles]; *log = pt_log; cl.particles = NULL;
}
// benchmarks: seconds for `rounds` runs, without logging
static double pt_now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec * 1e-9; }
// p has other particles for every round: the branches of a list that repeats are predicted, those of a game are not
double xrs_pt_bench_sim(int rust, const particle_t *p, int num, int rounds)
{
	double t = 0, a, time = cl.time; int k; particle_t *w = malloc((num + 1) * sizeof(*w));
	pt_logging = 0;
	for (k = 0; k < rounds; k++)
	{
		memcpy(w, p + (size_t)k * num, num * sizeof(*w)); cl.particles = w; cl.num_particles = num; cl.free_particle = 0; cl.max_particles = num + 1; cl.particles_updatetime = time - 0.01;
		a = pt_now(); if (rust) R_R_DrawParticles(); else C_R_DrawParticles(); t += pt_now() - a;
	}
	free(w); cl.particles = NULL; pt_logging = 1;
	return t;
}
double xrs_pt_bench_verts(int rust, const particle_t *p, int *list, int num, int rounds)
{
	double a; int k, i;
	pt_logging = 0; cl.particles = (particle_t *)p; a = pt_now();
	for (k = 0; k < rounds; k++) for (i = 0; i + 256 <= num; i += 256)
	{
		if (rust) R_R_DrawParticle_TransparentCallback(NULL, NULL, 256, list + i); else C_R_DrawParticle_TransparentCallback(NULL, NULL, 256, list + i);
	}
	a = pt_now() - a; cl.particles = NULL; pt_logging = 1;
	return a;
}
"#;

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    let src = read("cl_particles.c");
    let rmain = read("gl_rmain.c");
    let mathlib = read("mathlib.c");
    read("cl_particles.h");
    read("mathlib.h");

    let mut c = String::from("#include <time.h>\n");
    c += STUBS;
    c += &span(&src, "typedef struct particletexture_s", "particletexture_t;\n");
    c += "static particletexture_t particletexture[MAX_PARTICLETEXTURES];\n";
    c += "static ";
    c += &span(&src, "int\t\tramp1[8]", "};\n");
    c += "static ";
    c += &span(&src, "int\t\tramp2[8]", "};\n");
    c += &span(&src, "static const int tex_blooddecal[8]", "};\n");
    for (text, name) in [(function(&mathlib, "void VectorVectors("), "VectorVectors"), (function(&rmain, "void R_CalcBeam_Vertex3f ("), "R_CalcBeam_Vertex3f")] {
        c += &format!("#define {name} pt_{name}\nstatic {text}");
    }
    // everything from the glue before the callback to the end of R_DrawParticles
    let a = src.find("#ifdef XRS_RUST\n// xonotic-rs: the vertices of the transparent callback").unwrap();
    let last = function(&src, "void R_DrawParticles (void)");
    let b = src.find(&last).unwrap() + last.len();
    for (side, def) in [("C_", ""), ("R_", "#define XRS_RUST\n")] {
        c += &format!("#undef XRS_RUST\n{def}#define R_DrawParticle_TransparentCallback {side}R_DrawParticle_TransparentCallback\n");
        c += &src[a..b].replace("void R_DrawParticles (void)", &format!("static void {side}R_DrawParticles (void)"));
        c += "#undef R_DrawParticle_TransparentCallback\n";
    }
    c += DRIVER;
    compile_engine_c(engine, out, "xrs_c_particles", &c);
}
