// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// Behind sv_phys.c and sv_move.c in both reference builds (difftest/svphys.rs): the bits of engine they need, random
// maps made of brushes, entities of all kinds, and QuakeC functions that do random things to them. Everything random
// comes from one generator per side, so both sides do the same as long as they behave the same. What happens is logged,
// and pointers are dumped as numbers that mean the same on both sides.

#include <setjmp.h>

server_t sv;
server_static_t svs;
client_state_t cl;
client_t *host_client;
prvm_prog_t prvm_prog_list[PRVM_PROG_MAX];
prvm_eval_t prvm_badvalue;
gamemode_t gamemode;
cvar_t cl_gameplayfix_nudgeoutofsolid_separation;
cvar_t developer_extra;
cvar_t sv_areagrid_mingridsize;

#define CVARS(X) X(sv_areadebug) X(sv_areagrid_link_SOLID_NOT) X(sv_debugmove) X(sv_freezenonclients) X(sv_gameplayfix_consistentplayerprethink) \
	X(sv_gameplayfix_delayprojectiles) X(sv_gameplayfix_downtracesupportsongroundflag) X(sv_gameplayfix_easierwaterjump) \
	X(sv_gameplayfix_fixedcheckwatertransition) X(sv_gameplayfix_gravityunaffectedbyticrate) X(sv_gameplayfix_grenadebouncedownslopes) \
	X(sv_gameplayfix_impactbeforeonground) X(sv_gameplayfix_multiplethinksperframe) X(sv_gameplayfix_noairborncorpse) \
	X(sv_gameplayfix_noairborncorpse_allowsuspendeditems) X(sv_gameplayfix_nogravityonground) X(sv_gameplayfix_nosquashentities) \
	X(sv_gameplayfix_nostepmoveonsteepslopes) X(sv_gameplayfix_nudgeoutofsolid) X(sv_gameplayfix_slidemoveprojectiles) X(sv_gameplayfix_stepdown) \
	X(sv_gameplayfix_stepmultipletimes) X(sv_gameplayfix_swiminbmodels) X(sv_gameplayfix_unstickentities) X(sv_gameplayfix_unstickplayers) \
	X(sv_gameplayfix_upwardvelocityclearsongroundflag) X(sv_jumpstep) X(sv_legacy_bbox_expand) X(sv_nostep) X(sv_wallfriction)
cvar_t sv_areadebug;
cvar_t sv_areagrid_link_SOLID_NOT;
cvar_t sv_debugmove;
cvar_t sv_freezenonclients;
cvar_t sv_gameplayfix_consistentplayerprethink;
cvar_t sv_gameplayfix_delayprojectiles;
cvar_t sv_gameplayfix_downtracesupportsongroundflag;
cvar_t sv_gameplayfix_easierwaterjump;
cvar_t sv_gameplayfix_fixedcheckwatertransition;
cvar_t sv_gameplayfix_gravityunaffectedbyticrate;
cvar_t sv_gameplayfix_grenadebouncedownslopes;
cvar_t sv_gameplayfix_impactbeforeonground;
cvar_t sv_gameplayfix_multiplethinksperframe;
cvar_t sv_gameplayfix_noairborncorpse;
cvar_t sv_gameplayfix_noairborncorpse_allowsuspendeditems;
cvar_t sv_gameplayfix_nogravityonground;
cvar_t sv_gameplayfix_nosquashentities;
cvar_t sv_gameplayfix_nostepmoveonsteepslopes;
cvar_t sv_gameplayfix_nudgeoutofsolid;
cvar_t sv_gameplayfix_slidemoveprojectiles;
cvar_t sv_gameplayfix_stepdown;
cvar_t sv_gameplayfix_stepmultipletimes;
cvar_t sv_gameplayfix_swiminbmodels;
cvar_t sv_gameplayfix_unstickentities;
cvar_t sv_gameplayfix_unstickplayers;
cvar_t sv_gameplayfix_upwardvelocityclearsongroundflag;
cvar_t sv_jumpstep;
cvar_t sv_legacy_bbox_expand;
cvar_t sv_nostep;
cvar_t sv_wallfriction;
// these are not switches
cvar_t sv_gameplayfix_nudgeoutofsolid_separation;
cvar_t sv_gravity;
cvar_t sv_maxvelocity;
cvar_t sv_stepheight;
cvar_t sv_sound_land;
cvar_t sv_sound_watersplash;

#define MODELS 14
#define CLIENTS 3
#define SPARECLIENTS 6
#define LIMIT 224
#define FUNCS 16
#define GLOBALS_AT 64
#define NUMFIELDS ((int)(sizeof(((prvm_prog_t *)0)->fieldoffsets) / sizeof(int)))
#define NUMGLOBALS ((int)(sizeof(((prvm_prog_t *)0)->globaloffsets) / sizeof(int)))

static unsigned long long seed, randseed;
static jmp_buf errorjump;
static qbool quiet; // for the benchmark: functions do nothing, nothing is logged
static int oddness; // one in this many numbers is a strange one, 0: none
static int budget, depth;
static unsigned int numcalls;
static qbool verbose; // whole dumps instead of hashes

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
	static const float strange[] = {NAN, -NAN, INFINITY, -INFINITY, 1e30f, -1e30f, 3e9f, -3e9f, 1e-40f, 0.0f, -0.0f, 40000, -70000, 1e-5f};
	if (oddness && rnd(oddness) == 0)
		return strange[rnd(sizeof(strange) / sizeof(strange[0]))];
	return rnd(4) ? range(a, b) : floor(range(a, b));
}
static void numbers(float *v, float a, float b) { v[0] = number(a, b);v[1] = number(a, b);v[2] = number(a, b); }

#define MAXLOG (1 << 22)
static unsigned int logged[MAXLOG];
static int numlogged;
static void put(unsigned int u) { if (!quiet && numlogged < MAXLOG) logged[numlogged++] = u; }
/// all NaNs are the same: sign and payload depend on the order of the operands, which a compiler may choose
static unsigned int nan1(unsigned int u) { return (u & 0x7fffffff) > 0x7f800000 ? 0x7fc00000 : u; }
static void putf(float f) { unsigned int u; memcpy(&u, &f, 4); put(nan1(u)); }
static void putd(double d) { unsigned int u[2]; if (d != d) d = NAN; memcpy(u, &d, 8); if (d != d) u[1] = 0x7ff80000; put(u[0]); put(u[1]); }
static void putv(const float *v) { putf(v[0]); putf(v[1]); putf(v[2]); }
static void puts1(const char *s) { for (;*s;s++) put((unsigned char)*s); }

int rand(void) { randseed = randseed * 6364136223846793005ULL + 1442695040888963407ULL; return (int)(randseed >> 33); }

static void print(int level, const char *fmt, va_list args)
{
	char s[1024];
	if (quiet)
		return;
	__builtin_vsnprintf(s, sizeof(s), fmt, args);
	// the sign of a NaN is not compared
	{ char *n; while ((n = strstr(s, "-nan"))) memmove(n, n + 1, strlen(n)); }
	put(0xC0000000 + level);
	puts1(s);
}
void Con_Printf(const char *fmt, ...) { va_list a; va_start(a, fmt); print(0, fmt, a); va_end(a); }
void Con_DPrintf(const char *fmt, ...) { va_list a; va_start(a, fmt); print(1, fmt, a); va_end(a); }
void VM_Warning(prvm_prog_t *prog, const char *fmt, ...) { va_list a; va_start(a, fmt); print(2, fmt, a); va_end(a); }

/// Host_Error
unsigned int PRVM_EDICT_NUM_ERROR(prvm_prog_t *prog, unsigned int n, const char *filename, int fileline)
{
	put(0xE0000000);
	put(n);
	longjmp(errorjump, 1);
}
const char *PRVM_GetString(prvm_prog_t *prog, int num) { static char s[16]; __builtin_snprintf(s, sizeof(s), "s%i", num); return s; }
int PRVM_SetTempString(prvm_prog_t *prog, const char *s, size_t slen) { put(0xD0000009); prog->tempstringsbuf.cursize += (int)slen + 1; return prog->tempstringsbuf.cursize; }
void PRVM_GarbageCollection(prvm_prog_t *prog) { put(0xD0000000); }
qbool PRVM_ED_CanAlloc(prvm_prog_t *prog, prvm_edict_t *e) { put(0xD0000001); return e->free && e - prog->edicts > CLIENTS && e->freetime < sv.time - 0.3; }

/// These count their calls and keep what they were given. They are called for every entity a trace gets to.
void VM_GenerateFrameGroupBlend(prvm_prog_t *prog, framegroupblend_t *blend, const prvm_edict_t *ed)
{
	blend[0].frame = (int)PRVM_serveredictfloat(ed, frame);
	blend[0].start += 1;
}
void VM_FrameBlendFromFrameGroupBlend(frameblend_t *frameblend, const framegroupblend_t *blend, const model_t *model, double curtime)
{
	frameblend[0].subframe = blend[0].frame;
	frameblend[0].lerp = curtime;
	frameblend[1].subframe = model ? (int)model->numframes : -1;
	frameblend[2].subframe++;
}
void VM_UpdateEdictSkeleton(prvm_prog_t *prog, prvm_edict_t *ed, const model_t *model, const frameblend_t *frameblend)
{
	ed->priv.server->skeleton.model = model;
	frameblend_t *f = ed->priv.server->frameblend;
	f[3].subframe = frameblend[0].subframe + 7;
}
static void any_function(prvm_prog_t *prog, int self, int count);
void SV_StartSound(prvm_edict_t *entity, int channel, const char *sample, int volume, float attenuation, qbool reliable, float speed)
{
	put(0xD0000002); put(entity - SVVM_prog->edicts); put(channel); puts1(sample); put(volume); putf(attenuation); put(reliable); putf(speed);
}
void SV_PlayerPhysics(void)
{
	prvm_prog_t *prog = SVVM_prog;
	put(0xD0000003);
	put(host_client - svs.clients);
	putf(PRVM_serverglobalfloat(frametime));
	if (!quiet)
		any_function(prog, PRVM_NUM_FOR_EDICT(host_client->edict), 1);
}

// not reached: the client's part of phys.c
trace_t CL_TraceBox(const vec3_t start, const vec3_t mins, const vec3_t maxs, const vec3_t end, int type, prvm_edict_t *passedict, int hitsupercontentsmask, int skipsupercontentsmask, int skipmaterialflagsmask, float extend, qbool hitnetworkbrushmodels, qbool hitnetworkplayers, int *hitnetworkentity, qbool hitcsqcentities) { abort(); }
void Sys_Error(const char *error, ...) { abort(); }
size_t dp__strlcpy(char *dst, const char *src, size_t dsize, const char *func, unsigned line) { return __builtin_snprintf(dst, dsize, "%s", src); }

// ---------------------------------------------------------------- models: convex brushes

typedef struct
{
	int contents, numplanes;
	float planes[8][4];
	const texture_t *texture;
}
testbrush_t;
typedef struct
{
	model_t m; // first
	int numbrushes;
	testbrush_t b[24];
}
testmodel_t;
static testmodel_t testmodels[MODELS];
static texture_t testtexture;

static void addbox(testmodel_t *m, int contents, float x0, float y0, float z0, float x1, float y1, float z1)
{
	testbrush_t *b = m->b + m->numbrushes++;
	const float d[6] = {x1, -x0, y1, -y0, z1, -z0};
	int i;
	memset(b, 0, sizeof(*b));
	b->contents = contents;
	b->texture = rnd(2) ? &testtexture : NULL;
	b->numplanes = 6;
	for (i = 0;i < 6;i++)
	{
		b->planes[i][i >> 1] = i & 1 ? -1 : 1;
		b->planes[i][3] = d[i];
	}
}
/// cuts the last box with a plane through a point
static void cut(testmodel_t *m, float nx, float ny, float nz, float x, float y, float z)
{
	float *p = m->b[m->numbrushes - 1].planes[m->b[m->numbrushes - 1].numplanes++];
	float l = 1.0f / sqrt(nx * nx + ny * ny + nz * nz);
	p[0] = nx * l;p[1] = ny * l;p[2] = nz * l;
	p[3] = p[0] * x + p[1] * y + p[2] * z;
}

static void test_trace(testmodel_t *m, trace_t *trace, const float *startpoints, const float *endpoints, int numpoints, int hit, int skip)
{
	int i, j, k;
	qbool insideall = false;
	memset(trace, 0, sizeof(*trace));
	trace->fraction = 1;
	trace->hitsupercontentsmask = hit;
	trace->skipsupercontentsmask = skip;
	for (i = 0;i < m->numbrushes;i++)
	{
		testbrush_t *b = m->b + i;
		double enter = -1, leave = 1, depth = -999999;
		int plane = -1, depthplane = 0;
		qbool startout = false, endout = false, miss = false;
		for (j = 0;j < b->numplanes;j++)
		{
			float *p = b->planes[j];
			double d1 = 1e38, d2 = 1e38;
			for (k = 0;k < numpoints;k++)
			{
				double a = DotProduct(startpoints + k * 3, p), c = DotProduct(endpoints + k * 3, p);
				if (d1 > a) d1 = a;
				if (d2 > c) d2 = c;
			}
			d1 -= p[3];
			d2 -= p[3];
			if (d1 > depth) { depth = d1; depthplane = j; }
			if (d1 > 0) startout = true;
			if (d2 > 0) endout = true;
			if (d1 > 0 && d2 >= d1) { miss = true; break; }
			if (d1 <= 0 && d2 <= 0) continue;
			if (d1 > d2)
			{
				double f = (d1 - 0.03125) / (d1 - d2);
				if (f > enter) { enter = f; plane = j; }
			}
			else
			{
				double f = d1 / (d1 - d2);
				if (f < leave) leave = f;
			}
		}
		if (miss)
			continue;
		if (!startout)
		{
			trace->startsupercontents |= b->contents;
			if ((b->contents & hit) && !(b->contents & skip))
			{
				trace->startsolid = true;
				if (!endout)
					insideall = true;
				if (trace->startdepth > depth || !trace->startdepth)
				{
					trace->startdepth = depth;
					VectorCopy(b->planes[depthplane], trace->startdepthnormal);
				}
			}
			continue;
		}
		if (!(b->contents & hit) || (b->contents & skip))
			continue;
		if (enter < leave && enter > -1 && enter < trace->fraction && plane >= 0)
		{
			trace->fraction = enter < 0 ? 0 : enter;
			VectorCopy(b->planes[plane], trace->plane.normal);
			trace->plane.dist = b->planes[plane][3];
			trace->hitsupercontents = b->contents;
			trace->hittexture = b->texture;
			trace->hitq3surfaceflags = i;
		}
	}
	trace->allsolid = insideall;
	if (insideall)
		trace->fraction = 0;
}
static void test_tracebrush(model_t *model, const frameblend_t *frameblend, const skeleton_t *skeleton, trace_t *trace, colbrushf_t *start, colbrushf_t *end, int hit, int skip, int skipmaterial)
{
	float a[8][3], b[8][3];
	int i;
	for (i = 0;i < 8;i++)
	{
		VectorCopy(start->points[i].v, a[i]);
		VectorCopy(end->points[i].v, b[i]);
	}
	test_trace((testmodel_t *)model, trace, a[0], b[0], 8, hit, skip);
}
void Mod_CollisionBIH_TraceBox(model_t *model, const frameblend_t *frameblend, const skeleton_t *skeleton, trace_t *trace, const vec3_t start, const vec3_t boxmins, const vec3_t boxmaxs, const vec3_t end, int hit, int skip, int skipmaterial)
{
	float a[8][3], b[8][3];
	int i, k;
	for (i = 0;i < 8;i++)
		for (k = 0;k < 3;k++)
		{
			float o = (i >> k) & 1 ? boxmaxs[k] : boxmins[k];
			a[i][k] = start[k] + o;
			b[i][k] = end[k] + o;
		}
	test_trace((testmodel_t *)model, trace, a[0], b[0], 8, hit, skip);
}
/// like the traces with hulls: only that it is another function matters
static void test_tracebox(model_t *model, const frameblend_t *frameblend, const skeleton_t *skeleton, trace_t *trace, const vec3_t start, const vec3_t boxmins, const vec3_t boxmaxs, const vec3_t end, int hit, int skip, int skipmaterial)
{
	Mod_CollisionBIH_TraceBox(model, frameblend, skeleton, trace, start, boxmins, boxmaxs, end, hit, skip, skipmaterial);
	trace->inopen = true;
	trace->startdepth = 0;
}
static void test_traceline(model_t *model, const frameblend_t *frameblend, const skeleton_t *skeleton, trace_t *trace, const vec3_t start, const vec3_t end, int hit, int skip, int skipmaterial)
{
	test_trace((testmodel_t *)model, trace, start, end, 1, hit, skip);
}
static void test_tracepoint(model_t *model, const frameblend_t *frameblend, const skeleton_t *skeleton, trace_t *trace, const vec3_t start, int hit, int skip, int skipmaterial)
{
	test_trace((testmodel_t *)model, trace, start, start, 1, hit, skip);
}
static int test_pointcontents(model_t *model, int frame, const vec3_t point)
{
	testmodel_t *m = (testmodel_t *)model;
	int i, j, contents = 0;
	put(0xD0000004); put(frame); putv(point);
	for (i = 0;i < m->numbrushes;i++)
	{
		for (j = 0;j < m->b[i].numplanes && DotProduct(point, m->b[i].planes[j]) <= m->b[i].planes[j][3];j++);
		if (j == m->b[i].numplanes)
			contents |= m->b[i].contents;
	}
	return contents;
}
static void test_roundup(model_t *model, const vec3_t inmins, const vec3_t inmaxs, vec3_t outmins, vec3_t outmaxs)
{
	float s = inmaxs[0] - inmins[0];
	VectorCopy(inmins, outmins);
	if (s < 3)
		VectorCopy(inmins, outmaxs);
	else if (s <= 32.1)
		VectorSet(outmaxs, inmins[0] + 32, inmins[1] + 32, inmins[2] + 56);
	else
		VectorSet(outmaxs, inmins[0] + 64, inmins[1] + 64, inmins[2] + 88);
}

static void make_models(void)
{
	int i, n;
	testmodel_t *m = testmodels + 1;
	memset(testmodels, 0, sizeof(testmodels));
	memset(sv.models, 0, sizeof(sv.models));
	// the world: a box with floor and walls, ramps, stairs, blocks, liquids
	addbox(m, SUPERCONTENTS_SOLID, -400, -400, -64, 400, 400, 0);
	addbox(m, SUPERCONTENTS_SOLID, -400, -400, 256, 400, 400, 300);
	addbox(m, SUPERCONTENTS_SOLID, -400, -400, 0, -384, 400, 256);
	addbox(m, SUPERCONTENTS_SOLID, 384, -400, 0, 400, 400, 256);
	addbox(m, SUPERCONTENTS_SOLID, -400, -400, 0, 400, -384, 256);
	addbox(m, SUPERCONTENTS_SOLID, -400, 384, 0, 400, 400, 256);
	addbox(m, rnd(2) ? SUPERCONTENTS_WATER : SUPERCONTENTS_SLIME, 100, 100, 0, 384, 384, range(20, 120));
	addbox(m, rnd(2) ? SUPERCONTENTS_LAVA : SUPERCONTENTS_WATER, -384, 200, 0, -200, 384, range(10, 60));
	for (i = 0;i < 5;i++)
		addbox(m, SUPERCONTENTS_SOLID, -300 + i * 20, -300, 0, 0, -150, 10 + i * (rnd(2) ? 12 : 18));
	for (i = 0;i < 4;i++)
	{
		float x = range(-350, 300), y = range(-350, 300), s = range(30, 150), h = range(20, 150);
		addbox(m, SUPERCONTENTS_SOLID, x, y, 0, x + s, y + s, h);
		cut(m, range(-1, 1), range(-1, 1), range(0.2, 1.5), x + s / 2, y + s / 2, h / 2);
	}
	for (i = 0;i < 5;i++)
	{
		float x = floor(range(-350, 300)), y = floor(range(-350, 300)), z = rnd(2) ? 0 : floor(range(0, 100));
		addbox(m, rnd(4) ? SUPERCONTENTS_SOLID : rnd(2) ? SUPERCONTENTS_PLAYERCLIP : SUPERCONTENTS_MONSTERCLIP, x, y, z, x + range(16, 100), y + range(16, 100), z + range(8, 100));
	}
	// bmodels, one without collisions, one player model
	for (n = 2;n < MODELS - 1;n++)
	{
		float r = 0;
		m = testmodels + n;
		m->m.type = n == MODELS - 2 ? mod_alias : mod_brushq3;
		m->m.numframes = rnd(3);
		addbox(m, n == 5 ? SUPERCONTENTS_WATER : SUPERCONTENTS_SOLID, -range(8, 64), -range(8, 64), -range(4, 32), range(8, 64), range(8, 64), range(4, 32));
		if (n & 1)
			addbox(m, SUPERCONTENTS_SOLID, -8, -8, 0, 8, 8, range(20, 60));
		else if (rnd(2))
			cut(m, range(-1, 1), range(-1, 1), 1, 0, 0, range(0, 8));
		for (i = 0;i < 3;i++)
		{
			int k;
			for (k = 0;k < m->numbrushes;k++)
			{
				m->m.normalmaxs[i] = max(m->m.normalmaxs[i], m->b[k].planes[i * 2][3]);
				m->m.normalmins[i] = min(m->m.normalmins[i], -m->b[k].planes[i * 2 + 1][3]);
			}
			r = max(r, max(m->m.normalmaxs[i], -m->m.normalmins[i]));
		}
		VectorSet(m->m.yawmins, -r * 1.42f, -r * 1.42f, m->m.normalmins[2]);
		VectorSet(m->m.yawmaxs, r * 1.42f, r * 1.42f, m->m.normalmaxs[2]);
		VectorSet(m->m.rotatedmins, -r * 1.8f, -r * 1.8f, -r * 1.8f);
		VectorSet(m->m.rotatedmaxs, r * 1.8f, r * 1.8f, r * 1.8f);
	}
	for (n = 1;n < MODELS - 1;n++)
	{
		m = testmodels + n;
		sv.models[n] = &m->m;
		if (n == 4)
			continue;
		m->m.TraceBox = Mod_CollisionBIH_TraceBox;
		if (n != 6)
			m->m.TraceBrush = test_tracebrush;
		m->m.TraceLine = test_traceline;
		m->m.TracePoint = test_tracepoint;
		m->m.PointSuperContents = test_pointcontents;
	}
	// a map with hulls
	if (rnd(4) == 0)
	{
		testmodels[1].m.TraceBox = test_tracebox;
		testmodels[1].m.brush.RoundUpToHullSize = test_roundup;
		if (rnd(2))
			testmodels[1].m.brushq1.numclipnodes = 1;
	}
	sv.worldmodel = sv.models[1];
	memcpy(testtexture.name, "texture", 8);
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
		World_UnlinkAll(&sv.world);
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
			prog->edicts[i].free = true, prog->edicts[i].freetime = -10;
	}
	for (i = 1;old && i < prog->num_edicts;i++)
		if (!prog->edicts[i].free)
			SV_LinkEdict(prog->edicts + i);
}

static int anyedict(prvm_prog_t *prog) { return rnd(prog->num_edicts); }

/// changes something of an entity
static void change(prvm_prog_t *prog, prvm_edict_t *e, int what)
{
	static const int movetypes[] = {MOVETYPE_NONE, MOVETYPE_WALK, MOVETYPE_STEP, MOVETYPE_STEP, MOVETYPE_FLY, MOVETYPE_TOSS, MOVETYPE_TOSS, MOVETYPE_PUSH, MOVETYPE_PUSH, MOVETYPE_NOCLIP,
		MOVETYPE_FLYMISSILE, MOVETYPE_BOUNCE, MOVETYPE_BOUNCE, MOVETYPE_BOUNCEMISSILE, MOVETYPE_FOLLOW, MOVETYPE_FAKEPUSH, MOVETYPE_PHYSICS, MOVETYPE_FLY_WORLDONLY, MOVETYPE_USER_FIRST, 77};
	static const float boxes[][6] = {{-16, -16, -24, 16, 16, 45}, {-16, -16, -24, 16, 16, 45}, {-16, -16, -24, 16, 16, 32}, {0, 0, 0, 0, 0, 0}, {-3, -3, -3, 3, 3, 3}, {0, 0, 0, 32, 32, 56}, {-32, -32, -24, 32, 32, 64}, {5, 5, 5, 5, 5, 5}};
	const float *box;
	switch (what)
	{
	case 0: numbers(PRVM_serveredictvector(e, velocity), -400, 400); if (rnd(4) == 0) PRVM_serveredictvector(e, velocity)[2] = 0; break;
	case 1: PRVM_serveredictfloat(e, movetype) = movetypes[rnd(sizeof(movetypes) / sizeof(movetypes[0]))]; break;
	case 2: PRVM_serveredictfloat(e, solid) = rnd(20) == 0 ? 6 : rnd(6); break;
	case 3:
		box = boxes[rnd(8)];
		VectorCopy(box, PRVM_serveredictvector(e, mins));
		VectorCopy(box + 3, PRVM_serveredictvector(e, maxs));
		if (rnd(10) == 0)
			PRVM_serveredictvector(e, maxs)[rnd(3)] = number(0, 50);
		break;
	case 4: PRVM_serveredictfloat(e, modelindex) = rnd(30) ? rnd(MODELS) : number(-3, 9000); break;
	case 5: numbers(PRVM_serveredictvector(e, avelocity), -100, 100); if (rnd(2)) VectorClear(PRVM_serveredictvector(e, avelocity)); else if (rnd(2)) PRVM_serveredictvector(e, avelocity)[0] = PRVM_serveredictvector(e, avelocity)[2] = 0; break;
	case 6: numbers(PRVM_serveredictvector(e, angles), -200, 200); if (rnd(2)) VectorClear(PRVM_serveredictvector(e, angles)); else if (rnd(2)) PRVM_serveredictvector(e, angles)[0] = PRVM_serveredictvector(e, angles)[2] = 0; break;
	case 7: PRVM_serveredictfloat(e, nextthink) = rnd(6) ? sv.time + number(-0.1, 0.4) : 0; break;
	case 8: PRVM_serveredictedict(e, owner) = rnd(2) ? 0 : anyedict(prog); break;
	case 9: PRVM_serveredictedict(e, enemy) = anyedict(prog); PRVM_serveredictedict(e, goalentity) = anyedict(prog); break;
	case 10: PRVM_serveredictedict(e, groundentity) = anyedict(prog); PRVM_serveredictfloat(e, flags) = (int)PRVM_serveredictfloat(e, flags) | FL_ONGROUND; break;
	case 11: PRVM_serveredictfloat(e, flags) = (int)PRVM_serveredictfloat(e, flags) ^ (1 << rnd(12)); break;
	case 12: PRVM_serveredictfloat(e, flags) = rnd(3) ? 0 : FL_ONGROUND; break;
	case 13: PRVM_serveredictfunction(e, touch) = rnd(FUNCS); break;
	case 14: PRVM_serveredictfunction(e, think) = 1 + rnd(FUNCS); break;
	case 15: PRVM_serveredictfunction(e, blocked) = rnd(FUNCS); break;
	case 16: PRVM_serveredictfloat(e, clipgroup) = rnd(3); break;
	case 17: PRVM_serveredictfloat(e, dphitcontentsmask) = rnd(3) ? 0 : 1 + rnd(1023); break;
	case 18: PRVM_serveredictfloat(e, gravity) = rnd(2) ? 0 : number(-1, 2); break;
	case 19: PRVM_serveredictfloat(e, bouncefactor) = rnd(2) ? 0 : number(0, 1.5); PRVM_serveredictfloat(e, bouncestop) = rnd(2) ? 0 : number(0, 1); break;
	case 20: numbers(PRVM_serveredictvector(e, v_angle), -180, 180); PRVM_serveredictfloat(e, fixangle) = rnd(2); break;
	case 21: numbers(PRVM_serveredictvector(e, view_ofs), -30, 30); numbers(PRVM_serveredictvector(e, punchangle), -90, 90); if (rnd(2)) VectorClear(PRVM_serveredictvector(e, punchangle)); break;
	case 22: PRVM_serveredictedict(e, aiment) = anyedict(prog); break;
	case 23: PRVM_serveredictfunction(e, contentstransition) = rnd(2) ? 0 : rnd(FUNCS); PRVM_serveredictfunction(e, movetypesteplandevent) = rnd(2) ? 0 : rnd(FUNCS); break;
	case 24: PRVM_serveredictfloat(e, watertype) = rnd(2) ? 0 : -1 - (int)rnd(6); PRVM_serveredictfloat(e, waterlevel) = rnd(4); break;
	case 25: PRVM_serveredictfloat(e, ideal_yaw) = rnd(2) ? 45 * rnd(8) : number(-400, 400); PRVM_serveredictfloat(e, yaw_speed) = rnd(3) ? 360 : range(0, 60); break;
	case 26: PRVM_serveredictfloat(e, frame) = number(-2, 5); PRVM_serveredictfloat(e, pflags) = rnd(256); PRVM_serveredictfloat(e, effects) = rnd(256); break;
	case 27: PRVM_serveredictfloat(e, ltime) = sv.time + number(-0.2, 0.2); break;
	case 28:
		VectorCopy(PRVM_serveredictvector(e, absmin), e->priv.server->cullmins);
		VectorCopy(PRVM_serveredictvector(e, absmax), e->priv.server->cullmaxs);
		break;
	case 29: // a strange entity number
		if (rnd(30) == 0)
			PRVM_serveredictedict(e, owner) = rnd(2) ? -5 : 100000;
		break;
	case 30: numbers(PRVM_serveredictvector(e, oldorigin), -300, 300); break;
	}
}
#define CHANGES 31

static void place(prvm_prog_t *prog, prvm_edict_t *e)
{
	float *o = PRVM_serveredictvector(e, origin);
	numbers(o, -390, 390);
	o[2] = rnd(3) ? number(0, 60) : number(-20, 260);
	if (rnd(3) == 0) // next to another one
	{
		prvm_edict_t *other = prog->edicts + anyedict(prog);
		int i;
		for (i = 0;i < 3;i++)
			o[i] = PRVM_serveredictvector(other, origin)[i] + number(-40, 40);
	}
}

/// an entity that makes sense, more or less
static void make(prvm_prog_t *prog, prvm_edict_t *e, qbool isclient)
{
	int i, movetype, solid;
	for (i = 0;i < CHANGES;i++)
		change(prog, e, i);
	PRVM_serveredictstring(e, classname) = 1000 + (e - prog->edicts);
	movetype = (int)PRVM_serveredictfloat(e, movetype);
	if (isclient && rnd(3))
		movetype = MOVETYPE_WALK;
	solid = (int)PRVM_serveredictfloat(e, solid);
	if (movetype == MOVETYPE_PUSH && rnd(8))
	{
		solid = SOLID_BSP;
		VectorClear(PRVM_serveredictvector(e, angles));
		PRVM_serveredictfloat(e, modelindex) = 2 + rnd(MODELS - 4);
		VectorScale(PRVM_serveredictvector(e, velocity), 0.3, PRVM_serveredictvector(e, velocity));
		PRVM_serveredictfloat(e, nextthink) = PRVM_serveredictfloat(e, ltime) + range(0, 1);
	}
	else if (movetype == MOVETYPE_WALK || movetype == MOVETYPE_STEP)
		solid = rnd(6) ? SOLID_SLIDEBOX : solid;
	if (movetype == MOVETYPE_STEP && rnd(2))
		PRVM_serveredictfloat(e, flags) = (int)PRVM_serveredictfloat(e, flags) | FL_MONSTER;
	PRVM_serveredictfloat(e, movetype) = movetype;
	PRVM_serveredictfloat(e, solid) = solid;
	place(prog, e);
}

static void spawn(prvm_prog_t *prog)
{
	int i;
	prvm_edict_t *e;
	for (i = CLIENTS + 1;i < prog->num_edicts && !(prog->edicts[i].free && rnd(2));i++);
	if (i >= LIMIT - 1)
		return;
	if (i == prog->num_edicts)
	{
		prog->num_edicts++;
		if (prog->num_edicts >= prog->max_edicts)
			resize(prog, min(prog->max_edicts + 32, LIMIT));
	}
	e = prog->edicts + i;
	memset(e->fields.fp, 0, prog->entityfields * sizeof(prvm_vec_t));
	e->free = false;
	e->priv.server->move = false;
	make(prog, e, false);
	if (rnd(8))
		SV_LinkEdict(e);
}

static void despawn(prvm_prog_t *prog, prvm_edict_t *e)
{
	if (e - prog->edicts <= CLIENTS)
		return;
	World_UnlinkEdict(e);
	PRVM_serveredictfloat(e, modelindex) = 0;
	PRVM_serveredictfloat(e, frame) = 0;
	VectorClear(PRVM_serveredictvector(e, origin));
	VectorClear(PRVM_serveredictvector(e, angles));
	PRVM_serveredictfloat(e, nextthink) = -1;
	PRVM_serveredictfloat(e, solid) = 0;
	e->free = true;
	e->freetime = sv.time;
}

/// setorigin()
static void setorigin(prvm_edict_t *e)
{
	if (e->priv.required->mark == PRVM_EDICT_MARK_WAIT_FOR_SETORIGIN)
		e->priv.required->mark = PRVM_EDICT_MARK_SETORIGIN_CAUGHT;
	SV_LinkEdict(e);
}

// ---------------------------------------------------------------- what is compared

static void puttrace(prvm_prog_t *prog, const trace_t *t)
{
	put(t->allsolid | t->startsolid << 1 | t->worldstartsolid << 2 | t->bmodelstartsolid << 3 | t->inopen << 4 | t->inwater << 5 | t->startfound << 6);
	putd(t->fraction); putd(t->endpos[0]); putd(t->endpos[1]); putd(t->endpos[2]);
	putv(t->plane.normal); putf(t->plane.dist);
	put(t->ent ? (prvm_edict_t *)t->ent - prog->edicts : -1);
	put(t->hitsupercontentsmask); put(t->skipsupercontentsmask); put(t->skipmaterialflagsmask); put(t->startsupercontents); put(t->hitsupercontents);
	put(t->hitq3surfaceflags); put(t->hittexture != NULL); putd(t->startdepth); putd(t->startdepthnormal[0]); putd(t->startdepthnormal[1]); putd(t->startdepthnormal[2]);
}

static int node(prvm_prog_t *prog, llist_t *l)
{
	edict_engineprivate_t *p = (edict_engineprivate_t *)prog->edictprivate;
	ptrdiff_t n = (unsigned char *)l - (unsigned char *)p;
	int e;
	if (!l)
		return -1;
	if (l == &sv.world.areagrid_outside.list)
		return -2;
	if ((void *)l >= (void *)sv.world.areagrid && (void *)l < (void *)(sv.world.areagrid + AREA_GRIDNODES))
		return (int)(((unsigned char *)l - (unsigned char *)sv.world.areagrid) / sizeof(sv.world.areagrid[0]));
	if (n < 0 || n >= (ptrdiff_t)(prog->max_edicts * sizeof(*p)))
		return -3;
	e = (int)(n / sizeof(*p));
	return AREA_GRIDNODES + e * ENTITYGRIDAREAS + (int)((link_t *)l - p[e].areagrid);
}

/// Everything that physics and QuakeC can see. `brief`: only a hash of it, to log it in the middle of a frame
static void dump(prvm_prog_t *prog, qbool brief)
{
	int i, j, start = numlogged;
	unsigned int hash = 0;
	for (i = 0;i < prog->numglobals;i++)
		put(nan1(prog->globals.ip[i]));
	put(prog->num_edicts); put(prog->max_edicts); put(prog->tempstringsbuf.cursize);
	putd(sv.time); put(randseed >> 20); put(host_client - svs.clients);
	for (i = 0;i < CLIENTS + SPARECLIENTS;i++)
	{
		client_t *c = svs.clients + i;
		unsigned char *cmd = (unsigned char *)&c->cmd;
		unsigned int h = 0;
		putf(c->clmovement_inputtimeout); put(c->fixangle_angles_set); putv(c->fixangle_angles); put(c->begun);
		for (j = 0;j < (int)sizeof(c->cmd);j++)
			h = h * 31 + cmd[j];
		put(h);
	}
	for (i = 0;i < prog->max_edicts;i++)
	{
		prvm_edict_t *e = prog->edicts + i;
		edict_engineprivate_t *p = e->priv.server;
		put(i << 1 | e->free);
		for (j = 0;j < prog->entityfields;j++)
			put(nan1(((unsigned int *)e->fields.fp)[j]));
		put(p->mark); put(p->move); put(p->suspendedinairflag); put(p->waterposition_forceupdate);
		putv(p->waterposition_origin); putv(p->moved_from); putv(p->moved_fromangles); putv(p->areamins); putv(p->areamaxs);
		put(p->framegroupblend[0].frame); put((int)p->framegroupblend[0].start);
		put(p->frameblend[0].subframe); putf(p->frameblend[0].lerp); put(p->frameblend[1].subframe); put(p->frameblend[2].subframe); put(p->frameblend[3].subframe);
		put(p->skeleton.model ? (testmodel_t *)p->skeleton.model - testmodels : -1);
		for (j = 0;j < ENTITYGRIDAREAS;j++)
		{
			put(node(prog, p->areagrid[j].list.prev));
			put(node(prog, p->areagrid[j].list.next));
		}
	}
	if (brief && !verbose)
	{
		for (i = start;i < numlogged;i++)
			hash = (hash ^ logged[i]) * 16777619;
		numlogged = start;
		put(hash);
	}
}

// ---------------------------------------------------------------- QuakeC

static void any_trace(prvm_prog_t *prog)
{
	vec3_t a, b, mins, maxs;
	prvm_edict_t *e = prog->edicts + anyedict(prog);
	int type = rnd(5), hit = rnd(3) ? SV_GenericHitSuperContentsMask(rnd(5) ? e : NULL) : rnd(1024), skip = rnd(5) ? 0 : rnd(1024);
	float extend = rnd(2) ? 0 : number(0, 20);
	trace_t t;
	numbers(a, -380, 380); a[2] = number(-10, 250);
	numbers(b, -380, 380); b[2] = number(-10, 250);
	if (rnd(3) == 0)
		VectorCopy(PRVM_serveredictvector(e, origin), a);
	if (rnd(3) == 0)
		VectorCopy(a, b);
	if (rnd(3) == 0)
		numbers(mins, -30, 0), numbers(maxs, 0, 40);
	else
		VectorCopy(PRVM_serveredictvector(e, mins), mins), VectorCopy(PRVM_serveredictvector(e, maxs), maxs);
	if (rnd(4) == 0)
		VectorCopy(mins, maxs);
	if (rnd(6) == 0)
		e = NULL;
	switch (rnd(4))
	{
	case 0: t = SV_TraceLine(a, b, type, e, hit, skip, 0, extend); break;
	case 1: t = SV_TracePoint(a, type, e, hit, skip, 0); break;
	default: t = SV_TraceBox(a, mins, maxs, b, type, e, hit, skip, 0, extend); break;
	}
	puttrace(prog, &t);
	put(SV_PointSuperContents(a));
}

static void any_cvar(void)
{
	cvar_t *list[] = {
#define X(name) &name,
		CVARS(X)
	};
	cvar_t *c = list[rnd(sizeof(list) / sizeof(list[0]))];
	if (c == &sv_areadebug && rnd(8))
		return;
	if (c == &sv_debugmove && rnd(4))
		return;
	c->integer = c == &sv_gameplayfix_delayprojectiles ? (int)rnd(3) - 1 : (int)rnd(2);
	c->value = c->integer;
}

static void setcvar(cvar_t *c, float value) { c->value = value; c->integer = (int)value; }

/// the cvars that aren't switches
static void any_number(void)
{
	switch (rnd(7))
	{
	case 0: setcvar(&sv_gravity, rnd(2) ? 800 : range(-100, 1000)); break;
	case 1: setcvar(&sv_maxvelocity, rnd(2) ? 2000 : range(100, 1000)); break;
	case 2: setcvar(&sv_stepheight, range(0, 40)); break;
	case 3: setcvar(&sv_gameplayfix_nudgeoutofsolid_separation, rnd(3) ? 0.03125 : range(-1, 1)); break;
	case 4: setcvar(&collision_extendmovelength, rnd(2) ? 16 : range(0, 20)); break;
	case 5: sv_sound_land.string = rnd(2) ? "land" : NULL; break;
	case 6: sv_sound_watersplash.string = rnd(2) ? "splash" : NULL; break;
	}
}

static void any_action(prvm_prog_t *prog, int self)
{
	int i, n = rnd(3) ? self : rnd(2) ? PRVM_serverglobaledict(other) : anyedict(prog);
	prvm_edict_t *e = prog->edicts + ((unsigned)n < (unsigned)prog->max_edicts ? n : 0);
	vec3_t move;
	if (e == prog->edicts || e->free)
		return;
	switch (rnd(24))
	{
	case 0: case 1: case 2: case 3: case 4: case 5: change(prog, e, rnd(CHANGES)); break;
	case 6: change(prog, e, rnd(CHANGES)); SV_LinkEdict(e); break;
	case 7: place(prog, e); setorigin(e); break;
	case 8: case 9: for (i = 0;i < 3;i++) PRVM_serveredictvector(e, origin)[i] += number(-4, 4); setorigin(e); break;
	case 10: case 11: spawn(prog); break;
	case 12: despawn(prog, e); break;
	case 13: any_trace(prog); break;
	case 14: SV_LinkEdict_TouchAreaGrid(e); break;
	case 15:
		numbers(move, -20, 20); move[2] = 0;
		put(SV_movestep(e, move, rnd(2), rnd(2), false));
		break;
	case 16: PRVM_serverglobalfloat(force_retouch) = rnd(3); break;
	case 17: PRVM_serverglobaledict(self) = anyedict(prog); PRVM_serverglobaledict(other) = anyedict(prog); break;
	case 18: PRVM_serverglobalfloat(time) = sv.time + number(-0.2, 0.2); break;
	case 19:
		if (rnd(5) == 0)
			any_cvar();
		else if (rnd(5) == 0)
			any_number();
		else if (rnd(20) == 0)
			e->priv.required->mark = rnd(5) - 2;
		break;
	case 20: // movetogoal()
	case 21:
		PRVM_serverglobaledict(self) = e - prog->edicts;
		PRVM_G_FLOAT(OFS_PARM0) = number(0, 24);
		if (rnd(2))
			PRVM_serveredictedict(e, goalentity) = PRVM_serveredictedict(e, enemy) = anyedict(prog);
		prog->argc = 1;
		VM_SV_MoveToGoal(prog);
		break;
	case 22: put(SV_CheckBottom(e)); break;
	case 23:
		if (rnd(20) == 0)
			host_client = svs.clients + rnd(CLIENTS);
		else if (rnd(20) == 0 && prog->max_edicts < LIMIT)
			resize(prog, prog->max_edicts + 1);
		break;
	}
}

static void any_function(prvm_prog_t *prog, int self, int count)
{
	if (budget <= 0 || depth >= 4)
		return;
	budget--;
	depth++;
	while (count-- > 0)
		any_action(prog, self);
	depth--;
}

static void test_execute(prvm_prog_t *prog, func_t func, const char *missing)
{
	int self = PRVM_serverglobaledict(self);
	if (quiet)
	{
		// thinks again
		if (func == PRVM_serveredictfunction(prog->edicts + self, think))
			PRVM_serveredictfloat(prog->edicts + self, nextthink) = sv.time + 0.1;
		return;
	}
	put(0xF0000000 + func);
	puts1(missing);
	// a hash of everything is slow
	if (verbose || (numcalls++ & 3) == 0)
		dump(prog, true);
	if (depth >= 0)
		any_function(prog, self, rnd(3) ? 0 : 1 + rnd(3));
	// most keep going
	if (rnd(3) && (unsigned)self < (unsigned)prog->max_edicts && self > 0 && !prog->edicts[self].free && PRVM_serveredictfloat(prog->edicts + self, nextthink) == 0)
		PRVM_serveredictfloat(prog->edicts + self, nextthink) = sv.time + range(0, 0.3);
}
static void test_error(const char *format, ...) { abort(); }

// ---------------------------------------------------------------- called by the test

/// A map with entities. odd: one number in this many is a strange one (0: none), cvars: how many switches to change
void T(new)(unsigned long long s, int odd, int cvars, int entities, int calm)
{
	static int perm[1024];
	prvm_prog_t *prog = SVVM_prog;
	client_t *clients = svs.clients;
	vec3_t worldmins = {-400, -400, -64}, worldmaxs = {400, 400, 300};
	int i, j, k;

	seed = s * 0x9E3779B97F4A7C15ULL + 1;
	randseed = s;
	oddness = odd;
	numlogged = 0;
	numcalls = 0;
	quiet = false;
	depth = 0;
	budget = 0;
	(free)(prog->edicts);
	(free)(prog->edictprivate);
	(free)(prog->edictsfields.fp);
	(free)(prog->globals.fp);
	memset(prvm_prog_list, 0, sizeof(prvm_prog_list));
	memset(&sv.world, 0, sizeof(sv.world));
	if (!clients)
		clients = (client_t *)(calloc)(CLIENTS + SPARECLIENTS, sizeof(client_t));
	memset(clients, 0, (CLIENTS + SPARECLIENTS) * sizeof(client_t));
	svs.clients = clients;
	svs.maxclients = CLIENTS;
	host_client = clients;
	gamemode = rnd(8) ? GAME_XONOTIC : GAME_TENEBRAE;
	sv.time = 1 + rnd(100);
	sv.frametime = 0.05;
	make_models();

	// switches as in Xonotic
#define X(name) setcvar(&name, 1);
	CVARS(X)
#undef X
	setcvar(&sv_areadebug, 0);
	setcvar(&sv_debugmove, 0);
	setcvar(&sv_freezenonclients, 0);
	setcvar(&sv_nostep, 0);
	setcvar(&sv_gameplayfix_consistentplayerprethink, 0);
	setcvar(&sv_gameplayfix_stepmultipletimes, 0);
	setcvar(&sv_gravity, rnd(4) ? 800 : range(-100, 1000));
	setcvar(&sv_maxvelocity, rnd(4) ? 2000 : range(100, 1000));
	setcvar(&sv_stepheight, rnd(2) ? 18 : 31);
	setcvar(&sv_gameplayfix_nudgeoutofsolid_separation, rnd(4) ? 0.03125 : -1);
	setcvar(&collision_impactnudge, 0.03125);
	setcvar(&collision_extendmovelength, rnd(4) ? 16 : 0);
	setcvar(&collision_debug_tracelineasbox, rnd(8) == 0);
	setcvar(&sv_areagrid_mingridsize, 128);
	sv_sound_land.string = rnd(4) ? "land" : NULL;
	sv_sound_watersplash.string = rnd(4) ? "splash" : NULL;
	for (i = 0;i < cvars;i++)
		any_cvar();

	// every field and global has 3 numbers, in random order
	for (k = 0;k < 2;k++)
	{
		int n = k ? NUMGLOBALS : NUMFIELDS, *offsets = k ? (int *)&prog->globaloffsets : (int *)&prog->fieldoffsets;
		for (i = 0;i < n;i++)
			perm[i] = i;
		for (i = n - 1;i > 0;i--)
		{
			int t = perm[j = rnd(i + 1)];
			perm[j] = perm[i];
			perm[i] = t;
		}
		for (i = 0;i < n;i++)
			offsets[i] = perm[i] * 3 + (k ? GLOBALS_AT : 0);
	}
	prog->entityfields = NUMFIELDS * 3;
	prog->numglobals = GLOBALS_AT + NUMGLOBALS * 3;
	prog->globals.fp = (prvm_vec_t *)(calloc)(prog->numglobals, sizeof(prvm_vec_t));
	prog->funcoffsets.StartFrame = 201;
	prog->funcoffsets.EndFrame = rnd(3) ? 202 : 0;
	prog->funcoffsets.PlayerPreThink = 203;
	prog->funcoffsets.PlayerPostThink = 204;
	prog->ExecuteProgram = test_execute;
	prog->error_cmd = test_error;
	prog->limit_edicts = LIMIT;
	prog->edicts = (prvm_edict_t *)(calloc)(LIMIT, sizeof(prvm_edict_t));
	World_SetSize(&sv.world, "test", worldmins, worldmaxs, prog);
	resize(prog, max(entities + 4, 8));
	prog->num_edicts = entities;
	prog->edicts[0].free = false;
	PRVM_serveredictfloat(prog->edicts, solid) = SOLID_BSP;
	PRVM_serveredictfloat(prog->edicts, movetype) = MOVETYPE_PUSH;
	PRVM_serveredictfloat(prog->edicts, modelindex) = 1;
	if (setjmp(errorjump))
		return;
	for (i = 0;i < CLIENTS + SPARECLIENTS;i++)
	{
		client_t *c = clients + i;
		c->edict = prog->edicts + 1 + i % CLIENTS;
		c->begun = rnd(5) != 0;
		c->clmovement_inputtimeout = rnd(2) ? 0 : range(0, 0.5);
		memset(&c->cmd, rnd(256), sizeof(c->cmd));
	}
	for (i = 1;i < entities;i++)
	{
		prvm_edict_t *e = prog->edicts + i;
		if (i > CLIENTS && rnd(20) == 0)
			continue;
		e->free = false;
		make(prog, e, i <= CLIENTS);
		if (calm)
		{
			// for the benchmark: like in a match, most things lie around
			static const int kinds[] = {MOVETYPE_TOSS, MOVETYPE_TOSS, MOVETYPE_NONE, MOVETYPE_BOUNCE, MOVETYPE_FLYMISSILE, MOVETYPE_STEP};
			PRVM_serveredictfloat(e, movetype) = i <= CLIENTS ? MOVETYPE_WALK : kinds[rnd(6)];
			PRVM_serveredictfloat(e, solid) = i <= CLIENTS ? SOLID_SLIDEBOX : SOLID_TRIGGER + rnd(2);
			PRVM_serveredictedict(e, owner) = 0;
			clients[i % CLIENTS].begun = true;
			clients[i % CLIENTS].clmovement_inputtimeout = 0;
		}
		SV_LinkEdict(e);
	}
}

/// A frame of the server, or a client's move, or direct calls. What happened is in the log.
void T(frame)(int kind)
{
	prvm_prog_t *prog = SVVM_prog;
	int i;
	static const double frametimes[] = {0.05, 1.0 / 72.0, 0.1, 0.0138889, 0.015625, 0, 0.2};
	budget = 400;
	depth = 0;
	numlogged = 0;
	if (setjmp(errorjump))
	{
		// Host_Error would end the server; here it goes on, without the entity numbers that caused it
		for (i = 0;i < prog->max_edicts;i++)
			if ((unsigned)PRVM_serveredictedict(prog->edicts + i, owner) >= (unsigned)prog->max_edicts)
				PRVM_serveredictedict(prog->edicts + i, owner) = 0;
		dump(prog, false);
		return;
	}
	sv.frametime = frametimes[rnd(3) ? 0 : rnd(7)];
	if (kind == 0)
		SV_Physics();
	else if (kind == 1)
	{
		host_client = svs.clients + rnd(CLIENTS);
		SV_Physics_ClientMove();
	}
	else
		for (i = 0;i < 20;i++)
		{
			if (rnd(3) == 0)
				any_trace(prog);
			else
				any_action(prog, 1 + rnd(prog->num_edicts - 1));
			if (rnd(4) == 0)
			{
				vec3_t mins, maxs;
				static prvm_edict_t *list[MAX_EDICTS];
				int j, m, n;
				numbers(mins, -400, 300);
				for (j = 0;j < 3;j++)
					maxs[j] = mins[j] + number(0, 200);
				m = rnd(4) ? MAX_EDICTS : 5;
				n = SV_EntitiesInBox(mins, maxs, m, list);
				put(n);
				// it counts more than fit
				for (j = 0;j < min(n, m);j++)
					put(list[j] - prog->edicts);
			}
		}
	// what other parts of the server do
	for (i = 1;i < prog->num_edicts;i++)
		if (!prog->edicts[i].free && rnd(2))
			change(prog, prog->edicts + i, 28);
	// don't run out of things that move
	while (prog->num_edicts < 30 && rnd(8))
		spawn(prog);
	dump(prog, false);
}

void T(verbose)(int on) { verbose = on; }

/// what number `n` of a dump is
const char *T(name)(int n)
{
	static char s[100];
	prvm_prog_t *prog = SVVM_prog;
	const int stride = prog->entityfields + 1 + 4 + 15 + 8 + 2 * ENTITYGRIDAREAS;
	const int head = prog->numglobals + 7 + (CLIENTS + SPARECLIENTS) * 7;
	int i, k = n - head;
	if (n < prog->numglobals)
	{
		for (i = 0;i < NUMGLOBALS && (n < ((int *)&prog->globaloffsets)[i] || n > ((int *)&prog->globaloffsets)[i] + 2);i++);
		__builtin_snprintf(s, sizeof(s), "global %i, declaration %i", n, i);
	}
	else if (k < 0)
		__builtin_snprintf(s, sizeof(s), "number %i behind the globals", n - prog->numglobals);
	else
	{
		int o = k % stride - 1;
		for (i = 0;i < NUMFIELDS && (o < ((int *)&prog->fieldoffsets)[i] || o > ((int *)&prog->fieldoffsets)[i] + 2);i++);
		if (o >= 0 && o < prog->entityfields)
			__builtin_snprintf(s, sizeof(s), "entity %i, field declaration %i + %i", k / stride, i, o - ((int *)&prog->fieldoffsets)[i]);
		else
			__builtin_snprintf(s, sizeof(s), "entity %i, private number %i", k / stride, o - prog->entityfields);
	}
	return s;
}

const unsigned int *T(log)(int *n) { *n = numlogged; return logged; }

void T(benchframes)(int n)
{
	quiet = true;
	sv.frametime = 1.0 / 72.0;
	if (setjmp(errorjump))
		return;
	while (n-- > 0)
		SV_Physics();
	quiet = false;
}

/// kind 0: boxes, 1: lines, 2: points, 3: contents, 4: links
double T(benchcalls)(int kind, int n, const float *points)
{
	prvm_prog_t *prog = SVVM_prog;
	double sum = 0;
	int i;
	vec3_t mins = {-16, -16, -24}, maxs = {16, 16, 45};
	quiet = true;
	if (setjmp(errorjump))
		return 0;
	for (i = 0;i < n;i++)
	{
		const float *p = points + (i & 1023) * 6;
		prvm_edict_t *e = prog->edicts + 1 + i % (prog->num_edicts - 1);
		switch (kind)
		{
		case 0: sum += SV_TraceBox(p, mins, maxs, p + 3, MOVE_NORMAL, e, SUPERCONTENTS_SOLID | SUPERCONTENTS_BODY, 0, 0, 16).fraction; break;
		case 1: sum += SV_TraceLine(p, p + 3, MOVE_NORMAL, e, SUPERCONTENTS_SOLID | SUPERCONTENTS_BODY, 0, 0, 16).fraction; break;
		case 2: sum += SV_TracePoint(p, MOVE_NORMAL, e, SUPERCONTENTS_SOLID | SUPERCONTENTS_BODY, 0, 0).fraction; break;
		case 3: sum += SV_PointSuperContents(p); break;
		default: if (!e->free) SV_LinkEdict(e); break;
		}
	}
	quiet = false;
	return sum;
}
