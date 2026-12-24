// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// The engine around the slices of gl_rmain.c and gl_backend.c that difftest/rmain.rs cuts out. A scene is a random
// series of calls, made from a seed; everything the slices call and change goes to a log. It is compiled into the
// original C and into the port, which run one after the other in the same memory (the arena), so that their
// pointers can be compared.

typedef struct test_result_s
{
	size_t words; // of the log
	size_t used; // bytes of the arena
	uint64_t counts[16]; // how often interesting things happened
}
test_result_t;

static unsigned char *arena;
static size_t arena_used, arena_max;
static uint64_t *test_log;
static size_t log_used, log_max;
static qbool fast; // for benchmarks: no log
static uint64_t counts[16];
enum { N_GROW, N_STREAM, N_RECYCLED, N_NOSTREAM, N_WAIT, N_NULLFENCE, N_ATTRIB, N_DRAW, N_UNIFORM, N_FOUND, N_MADE, N_DECALS, N_SKY, N_WARN, N_DISABLE, N_PURGED };

// random numbers, one series for the scene and one for what the engine's functions answer
static uint64_t rng, rng2;
static uint32_t rnd(uint32_t n)
{
	rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17;
	return (uint32_t)((rng * 0x2545F4914F6CDD1Dull) >> 32) % n;
}
static uint32_t rnd2(uint32_t n)
{
	rng2 ^= rng2 << 13; rng2 ^= rng2 >> 7; rng2 ^= rng2 << 17;
	return (uint32_t)((rng2 * 0x2545F4914F6CDD1Dull) >> 32) % n;
}
#define CHANCE(percent) (rnd(100) < (percent))
#define COUNT(a) ((int)(sizeof(a) / sizeof((a)[0])))
static float rndf(void)
{
	switch (rnd(12))
	{
	case 0: return 0;
	case 1: return 1;
	case 2: return -0.0f;
	case 3: return -1;
	case 4: return 0.5f;
	case 5: return (int)rnd(8193) - 4096;
	default: return ((int)rnd(2000001) - 1000000) * (1.0f / 250000.0f);
	}
}
static void rndv(float *v, int n) { while (n--) *v++ = rndf(); }

// the log: pairs of what and value
static void put(uint64_t what, uint64_t value)
{
	if (fast) return;
	if (log_used + 2 > log_max) abort();
	test_log[log_used++] = what;
	test_log[log_used++] = value;
}
#define TAG(a, b) ((uint64_t)(a)[0] | (uint64_t)(a)[1] << 8 | (uint64_t)(a)[2] << 16 | (uint64_t)(a)[3] << 24 | (uint64_t)(b) << 32)
static uint64_t ptr(const void *p)
{
	const unsigned char *b = (const unsigned char *)p;
	if (!p) return 0;
	if (b >= arena && b < arena + arena_max) return (1ull << 40) + (b - arena);
	return (uint64_t)(size_t)p; // offsets and handles
}
static uint32_t fbits(float f) { uint32_t u; memcpy(&u, &f, 4); return f != f ? 0x7fc00000 : u; }
static void putf(const char *tag, const float *v, int n) { int i; for (i = 0;i < n;i++) put(TAG(tag, i), fbits(v[i])); }
static void puts4(const char *tag, uint64_t a, uint64_t b, uint64_t c, uint64_t d) { put(TAG(tag, 0), a); put(TAG(tag, 1), b); put(TAG(tag, 2), c); put(TAG(tag, 3), d); }
static uint64_t hash(const void *data, size_t size)
{
	const unsigned char *b = (const unsigned char *)data;
	uint64_t h = size;
	while (size--) h = (h ^ *b++) * 0x100000001B3ull;
	return h;
}

// memory, never used twice in a scene
static void *test_alloc(size_t size)
{
	void *p;
	size = (size + 63) & ~(size_t)63;
	if (arena_used + size > arena_max) abort();
	p = arena + arena_used;
	arena_used += size;
	return p; // the test clears it
}
static void *test_mem_alloc(size_t size)
{
	void *p = fast ? calloc(1, size) : test_alloc(size);
	puts4("allo", size, ptr(p), 0, 0);
	return p;
}
static void test_mem_free(void *p) { put(TAG("free", 0), ptr(p)); if (fast) free(p); }
#undef Mem_Alloc
#define Mem_Alloc(pool, size) test_mem_alloc(size)
#undef Mem_Free
#define Mem_Free(p) test_mem_free(p)
void *Mem_ExpandableArray_AllocRecord(memexpandablearray_t *l) { void *p = fast ? malloc(l->recordsize) : test_alloc(l->recordsize); memset(p, 0xAA, l->recordsize); put(TAG("reco", 0), ptr(p)); counts[N_MADE]++; return p; }

// variables of the engine
rsurfacestate_t rsurface;
r_refdef_t r_refdef;
r_glsl_permutation_t *r_glsl_permutation;
viddef_t vid;
mempool_t *r_main_mempool;
int r_uniformbufferalignment;
int r_decalsystem_numqueued;
int skyrenderlater, skyrendermasked, skyscissor[4];
qbool gl_modelmatrixchanged;
matrix4x4_t gl_modelmatrix, gl_viewmatrix, gl_projectionmatrix, gl_modelviewmatrix, gl_modelviewprojectionmatrix;
float gl_modelview16f[16], gl_modelviewprojection16f[16];
cvar_t r_framedatasize, r_buffermegs[R_BUFFERDATA_COUNT], r_bufferdata_persistent, gl_paranoid, r_showsurfaces, r_drawdecals, r_sky_scissor, r_q3bsp_renderskydepth, r_q1bsp_skymasking, r_trippy;
static void set(cvar_t *c, float value) { c->value = value; c->integer = (int)value; }
void Cvar_SetValueQuick(cvar_t *c, float value) { set(c, value); puts4("cvar", c == &r_framedatasize ? 100 : c - r_buffermegs, fbits(value), 0, 0); counts[N_GROW]++; }
void Sys_Error(const char *error, ...) { puts(error); abort(); }
#undef vsnprintf
void Con_DPrintf(const char *fmt, ...)
{
	char s[1024];
	va_list args;
	va_start(args, fmt); vsnprintf(s, sizeof(s), fmt, args); va_end(args);
	put(TAG("warn", 0), hash(s, strlen(s))); counts[N_WARN]++;
}
/// only called by dp__strlcpy; the function and line are different in the two sides
void Con_Printf(const char *fmt, ...)
{
	const char *s;
	unsigned long size;
	va_list args;
	va_start(args, fmt); va_arg(args, const char *); va_arg(args, unsigned); size = va_arg(args, unsigned long); s = va_arg(args, const char *); va_end(args);
	put(TAG("cutn", size), hash(s, strlen(s))); counts[N_WARN]++;
}

// OpenGL
#undef CHECKGLERROR
#define CHECKGLERROR
#define GLFUNC(type, name, params) static type GLAPIENTRY gl_##name params; type (GLAPIENTRY *qgl##name) params = gl_##name; static type GLAPIENTRY gl_##name params
GLFUNC(void, BindBuffer, (GLenum target, GLuint buffer)) { puts4("bind", target, buffer, 0, 0); }
GLFUNC(void, VertexAttribPointer, (GLuint index, GLint size, GLenum type, GLboolean normalized, GLsizei stride, const GLvoid *pointer)) { puts4("attr", index, (uint64_t)size << 32 | type, (uint64_t)normalized << 32 | stride, ptr(pointer)); counts[N_ATTRIB]++; }
GLFUNC(void, EnableVertexAttribArray, (GLuint index)) { put(TAG("enab", 0), index); }
GLFUNC(void, DisableVertexAttribArray, (GLuint index)) { put(TAG("disa", 0), index); counts[N_DISABLE]++; }
GLFUNC(void, VertexAttrib4f, (GLuint index, GLfloat x, GLfloat y, GLfloat z, GLfloat w)) { puts4("colr", fbits(x), fbits(y), fbits(z), fbits(w)); }
GLFUNC(void, ActiveTexture, (GLenum texture)) { abort(); }
GLFUNC(void, BindTexture, (GLenum target, GLuint texture)) { abort(); }
#ifndef GL_TIMEOUT_EXPIRED
#define GL_TIMEOUT_EXPIRED 0x911B
#define GL_WAIT_FAILED 0x911D
#endif
static size_t fences;
static qbool gpubehind; // no fence is signalled until it is waited for
GLFUNC(GLsync, FenceSync, (GLenum condition, GLbitfield flags))
{
	size_t f = rnd2(10) ? ++fences : 0;
	puts4("fenc", condition, flags, f, 0);
	if (!f) counts[N_NULLFENCE]++;
	return (GLsync)f;
}
GLFUNC(GLenum, ClientWaitSync, (GLsync sync, GLbitfield flags, GLuint64 timeout))
{
	GLenum r = timeout || (!gpubehind && rnd2(3) == 0) ? (rnd2(5) ? GL_CONDITION_SATISFIED : rnd2(2) ? GL_ALREADY_SIGNALED : GL_WAIT_FAILED) : GL_TIMEOUT_EXPIRED;
	puts4("wait", (size_t)sync, flags, timeout, r);
	if (timeout) counts[N_WAIT]++;
	return r;
}
GLFUNC(void, DeleteSync, (GLsync sync)) { put(TAG("dels", 0), (size_t)sync); }

// the uniforms: the port leaves out calls that change nothing, so what they are set to is compared
static r_glsl_permutation_t programs[4];
static float uniforms[4][2][16];
GLFUNC(void, UniformMatrix4fv, (GLint location, GLsizei n, GLboolean transpose, const GLfloat *v))
{
	if (n != 1 || transpose || (location & 31) >= 2 || location >> 5 != r_glsl_permutation - programs) abort();
	memcpy(uniforms[location >> 5][location & 31], v, sizeof(float[16]));
	counts[N_UNIFORM]++;
}
#ifdef XRS_RUST
const xrs_material_env_t xrs_material_env = { .permutation = &r_glsl_permutation, .uniformMatrix4fv = &qglUniformMatrix4fv };
#endif

// THE STATE
// buffers
static int numbuffers;
static r_meshbuffer_t *test_buffer(size_t size, const char *name, qbool isindexbuffer, qbool isuniformbuffer, qbool isdynamic, qbool isindex16)
{
	r_meshbuffer_t *b = fast ? (r_meshbuffer_t *)calloc(1, sizeof(*b)) : (r_meshbuffer_t *)test_alloc(sizeof(*b));
	b->bufferobject = ++numbuffers; b->size = size; b->isindexbuffer = isindexbuffer; b->isuniformbuffer = isuniformbuffer; b->isdynamic = isdynamic; b->isindex16 = isindex16;
	puts4("bufn", hash(name, strlen(name)), size, isindexbuffer | isuniformbuffer << 1 | isdynamic << 2 | isindex16 << 3, ptr(b));
	return b;
}
r_meshbuffer_t *R_Mesh_CreateMeshBuffer(const void *data, size_t size, const char *name, qbool isindexbuffer, qbool isuniformbuffer, qbool isdynamic, qbool isindex16)
{
	put(TAG("bufc", 0), ptr(data)); counts[N_RECYCLED]++;
	return test_buffer(size, name, isindexbuffer, isuniformbuffer, isdynamic, isindex16);
}
r_meshbuffer_t *R_Mesh_CreateStreamBuffer(size_t size, const char *name, qbool isindexbuffer, qbool isuniformbuffer, qbool isindex16)
{
	r_meshbuffer_t *b;
	put(TAG("bufs", 0), size);
	if (!fast && rnd2(20) == 0) { counts[N_NOSTREAM]++; return NULL; }
	b = test_buffer(size, name, isindexbuffer, isuniformbuffer, true, isindex16);
	b->mapped = fast ? calloc(1, size) : test_alloc(size); counts[N_STREAM]++;
	return b;
}
void R_Mesh_UpdateMeshBuffer(r_meshbuffer_t *buffer, const void *data, size_t size, qbool subdata, size_t offset)
{
	puts4("bufu", ptr(buffer), size, subdata, offset); put(TAG("bufd", 0), data && !fast ? hash(data, size) : 0);
	// as the engine: this binds it
	if (gl_state.vertexbufferobject != buffer->bufferobject) { gl_state.vertexbufferobject = buffer->bufferobject; qglBindBuffer(GL_ARRAY_BUFFER, buffer->bufferobject); }
}
void R_Mesh_DestroyMeshBuffer(r_meshbuffer_t *buffer) { put(TAG("bufx", 0), ptr(buffer)); xrs_gl_forgetbuffer(&gl_state, buffer->bufferobject); if (fast) { free(buffer->mapped); free(buffer); } }

void R_Mesh_Draw(int firstvertex, int numvertices, int firsttriangle, int numtriangles, const int *element3i, const r_meshbuffer_t *b3i, int o3i, const unsigned short *element3s, const r_meshbuffer_t *b3s, int o3s)
{
	puts4("draw", firstvertex, numvertices, firsttriangle, numtriangles); puts4("dr3i", ptr(element3i), ptr(b3i), o3i, 0); puts4("dr3s", ptr(element3s), ptr(b3s), o3s, 0); counts[N_DRAW]++;
}

// what the sky calls
void R_SetupShader_Generic_NoTexture(qbool gamma, qbool notrippy) { puts4("gene", gamma, notrippy, 0, 0); }
void R_SetupShader_DepthOrShadow(qbool a, qbool b, qbool c) { puts4("dept", a, b, c, 0); }
void RSurf_SetupDepthAndCulling(bool ui) { put(TAG("cull", 0), ui); }
void GL_DepthMask(int a) { put(TAG("dmsk", 0), a); }
void GL_ColorMask(int r, int g, int b, int a) { puts4("cmsk", r, g, b, a); }
void GL_BlendFunc(int a, int b) { puts4("blnd", a, b, 0, 0); }
void GL_Color(float r, float g, float b, float a) { puts4("colo", fbits(r), fbits(g), fbits(b), fbits(a)); }
void R_Mesh_ResetTextureState(void) { put(TAG("rtex", 0), 0); }
void R_Mesh_PrepareVertices_Vertex3f(int n, const float *v, const r_meshbuffer_t *b, int o) { puts4("pv3f", n, ptr(v), ptr(b), o); }
void R_Mesh_PrepareVertices_Generic_Arrays(int n, const float *v, const float *c, const float *t) { puts4("pgen", n, ptr(v), ptr(c), ptr(t)); }
#define SKYVERTICES 256
static float (*skyvertices)[3];
static int skyfirst, skycount;
void RSurf_PrepareVerticesForBatch(int batchneed, int n, const msurface_t **list)
{
	puts4("prep", batchneed, n, ptr(list), 0);
	rsurface.batchvertex3f = skyvertices[0]; rsurface.batchfirstvertex = skyfirst; rsurface.batchnumvertices = skycount;
}
qbool R_ScissorForBBox(const float *mins, const float *maxs, int *scissor)
{
	int i;
	putf("mins", mins, 3); putf("maxs", maxs, 3); counts[N_SKY]++;
	for (i = 0;i < 4;i++) scissor[i] = rnd2(500);
	return rnd2(5) == 0;
}

// what entities call
static entity_render_t *entities[600];
static unsigned char visible[600];
static void R_DrawModelDecals_FadeEntity(entity_render_t *ent)
{
	put(TAG("fade", 0), ptr(ent));
	if (ent->decalsystem.numdecals && rnd2(3) == 0) ent->decalsystem.numdecals = rnd2(ent->decalsystem.numdecals + 1);
}
static void R_DecalSystem_ApplySplatEntitiesQueue(void)
{
	int i;
	if (!r_decalsystem_numqueued) return; // the real one does nothing then
	put(TAG("splt", 0), r_decalsystem_numqueued);
	for (i = 0;i < r_refdef.scene.numentities;i++)
		if (rnd2(4) == 0) entities[i]->decalsystem.numdecals += rnd2(5);
	r_refdef.scene.worldentity->decalsystem.numdecals += rnd2(5);
	r_decalsystem_numqueued = 0;
}
static void R_DrawModelDecals_Entity(entity_render_t *ent) { puts4("decl", ptr(ent), ent->decalsystem.numdecals, 0, 0); counts[N_DECALS]++; }
void R_PurgeTexture(rtexture_t *t) { if (t) { put(TAG("purg", 0), (size_t)t); counts[N_PURGED]++; } }
#undef strcpy
#undef strcat
#undef sprintf

// THE SLICES
#define RANDOM_SIZE 1048576
static unsigned char *data; // random bytes in the arena
static r_meshbuffer_t *modelbuffers[4]; // of models
static msurface_t *surfaces;
#define SURFACELIST 1024
static const msurface_t **surfacelist;

static size_t test_size(void) { return rnd(3) ? rnd(3000) : CHANCE(90) ? rnd(100000) : rnd(700000); }

static void anymatrix(matrix4x4_t *m)
{
	if (CHANCE(20)) *m = identitymatrix;
	else rndv(&m->m[0][0], 16);
}

static void framedata(void)
{
	int i, n = 1 + rnd(8);
	for (i = 0;i < n;i++)
		switch (rnd(8))
		{
		default: { size_t size = test_size(); unsigned char *p = (unsigned char *)R_FrameData_Alloc(size); put(TAG("fall", 0), ptr(p)); memset(p, i, size); break; }
		case 0: { size_t size = rnd(5000); put(TAG("fsto", 0), ptr(R_FrameData_Store(size, data + rnd(1000)))); break; }
		case 1: R_FrameData_SetMark(); break;
		case 2: R_FrameData_ReturnToMark(); break;
		}
}

/// enough of one kind to have all its buffers in flight
static void flood(void)
{
	int n, offset;
	for (n = rnd(10);n > 0;n--)
	{
		r_meshbuffer_t *b = R_BufferData_Store(150000 + rnd(100000), data + rnd(1000), R_BUFFERDATA_VERTEX, &offset);
		puts4("flod", ptr(b), offset, 0, 0);
	}
}

static void bufferdata(void)
{
	int i, n = 1 + rnd(6), offset;
	for (i = 0;i < n;i++)
	{
		r_meshbuffer_t *b;
		size_t size = test_size();
		int type = rnd(R_BUFFERDATA_COUNT);
		b = R_BufferData_Store(size, r_bufferdata_persistent.integer && CHANCE(5) ? NULL : data + rnd(1000), (r_bufferdata_type_t)type, &offset);
		puts4("stor", ptr(b), offset, type, 0);
	}
}

#define ARRAY(field, chance) \
	rsurface.batch##field = CHANCE(chance) ? (void *)(data + 16 * rnd(1000)) : NULL; \
	rsurface.batch##field##_vertexbuffer = CHANCE(50) ? modelbuffers[rnd(4)] : NULL; \
	rsurface.batch##field##_bufferoffset = rnd(100) * 4;
static void batch(void)
{
	int i;
	rsurface.batchnumvertices = CHANCE(5) ? 0 : 1 + rnd(CHANCE(80) ? 300 : 5000);
	rsurface.batchnumtriangles = CHANCE(5) ? 0 : 1 + rnd(CHANCE(80) ? 300 : 5000);
	rsurface.batchfirstvertex = rnd(100);
	rsurface.batchfirsttriangle = rnd(100);
	if (CHANCE(80)) // else as last time, so that nothing has to be set again
	{
		ARRAY(vertex3f, 100) ARRAY(svector3f, 50) ARRAY(tvector3f, 50) ARRAY(normal3f, 50) ARRAY(lightmapcolor4f, 40) ARRAY(texcoordtexture2f, 80) ARRAY(texcoordlightmap2f, 50)
		ARRAY(skeletalindex4ub, 30) ARRAY(skeletalweight4ub, 30)
	}
	rsurface.batchelement3i = (int *)(CHANCE(80) ? data + 16 * rnd(1000) : NULL);
	rsurface.batchelement3i_indexbuffer = CHANCE(50) ? modelbuffers[rnd(4)] : NULL;
	rsurface.batchelement3i_bufferoffset = rnd(100) * 4;
	rsurface.batchelement3s = (unsigned short *)(CHANCE(50) ? data + 16 * rnd(1000) : NULL);
	rsurface.batchelement3s_indexbuffer = CHANCE(50) ? modelbuffers[rnd(4)] : NULL;
	rsurface.batchelement3s_bufferoffset = rnd(100) * 4;
	rsurface.batchmultidraw = CHANCE(50);
	rsurface.batchmultidrawnumsurfaces = CHANCE(5) ? 0 : 1 + rnd(60);
	rsurface.batchmultidrawsurfacelist = surfacelist;
	for (i = 0;i < rsurface.batchmultidrawnumsurfaces;i++)
		surfacelist[i] = i && CHANCE(70) && surfacelist[i - 1] < surfaces + 199 ? surfacelist[i - 1] + 1 : surfaces + rnd(200);
	rndv(gl_state.color4f, 4);
	RSurf_UploadBuffersForBatch();
#define PUT(field) puts4("bat1", ptr(rsurface.batch##field), ptr(rsurface.batch##field##_vertexbuffer), rsurface.batch##field##_bufferoffset, 0);
	PUT(vertex3f) PUT(svector3f) PUT(tvector3f) PUT(normal3f) PUT(lightmapcolor4f) PUT(texcoordtexture2f) PUT(texcoordlightmap2f) PUT(skeletalindex4ub) PUT(skeletalweight4ub)
	puts4("bat2", ptr(rsurface.batchelement3i), ptr(rsurface.batchelement3i_indexbuffer), rsurface.batchelement3i_bufferoffset, 0);
	puts4("bat3", ptr(rsurface.batchelement3s), ptr(rsurface.batchelement3s_indexbuffer), rsurface.batchelement3s_bufferoffset, 0);
	puts4("glst", gl_state.arraysenabled, gl_state.vertexbufferobject, hash(gl_state.arrays, sizeof(gl_state.arrays)), 0);
	RSurf_DrawBatch();
}

static void matrices(void)
{
	static matrix4x4_t m;
	int i;
	if (CHANCE(30)) { anymatrix(&gl_viewmatrix); anymatrix(&gl_projectionmatrix); gl_modelmatrixchanged = CHANCE(80); }
	r_glsl_permutation = CHANCE(10) ? NULL : programs + rnd(COUNT(programs));
	if (CHANCE(70)) anymatrix(&m);
	R_EntityMatrix(CHANCE(20) ? &gl_modelmatrix : &m);
	put(TAG("mchg", 0), gl_modelmatrixchanged);
	putf("mode", &gl_modelmatrix.m[0][0], 16); putf("modv", &gl_modelviewmatrix.m[0][0], 16); putf("mvpm", &gl_modelviewprojectionmatrix.m[0][0], 16);
	putf("mv16", gl_modelview16f, 16); putf("mp16", gl_modelviewprojection16f, 16);
	for (i = 0;i < COUNT(programs);i++) { putf("unif", uniforms[i][0], 16); putf("unig", uniforms[i][1], 16); }
}

static void random_entities(void)
{
	int i, j, percent = rnd(3) * 20;
	r_refdef.scene.numentities = CHANCE(5) ? 0 : rnd(60);
	r_refdef.scene.entities = entities; r_refdef.viewcache.entityvisible = visible;
	r_decalsystem_numqueued = CHANCE(50) ? 0 : rnd(20);
	r_refdef.scene.worldentity->decalsystem.numdecals = CHANCE(50) ? rnd(20) : 0;
	set(&r_showsurfaces, CHANCE(10)); set(&r_drawdecals, !CHANCE(10));
	for (i = 0;i < r_refdef.scene.numentities;i++)
	{
		entity_render_t *e = entities[i];
		visible[i] = CHANCE(60) ? 1 + rnd(255) : 0;
		e->model = CHANCE(80) ? (model_t *)data : NULL;
		e->decalsystem.numdecals = CHANCE(percent) ? rnd(10) : 0;
		// one field at a time shows whether all of them count
		if (CHANCE(50))
			for (j = CHANCE(50) ? 1 : 20;j > 0;j--)
			{
				unsigned char *p = (unsigned char *)&e->animcache_vertex3f;
				int at = rnd((unsigned char *)(&e->animcache_skeletaltransform3x4size + 1) - p);
				// not the padding behind the offsets of the four arrays, which has no meaning
				if (at >= 96 || at % 24 < 20) p[at] = 1 + rnd(255);
			}
	}
}
static void put_entities(void) { int i; for (i = 0;i < COUNT(entities) && i < 70;i++) put(TAG("enti", i), hash(entities[i], sizeof(entity_render_t))); }

static void loops(void)
{
	random_entities();
	if (CHANCE(70)) { R_AnimCache_ClearCache(); put_entities(); }
	if (CHANCE(70)) { R_DrawModelDecals(); put_entities(); }
}

static void sky(void)
{
	static texture_t texture;
	int i;
	float scale = CHANCE(90) ? 1 : 1e38f;
	skyfirst = rnd(20); skycount = 1 + rnd(CHANCE(50) ? 6 : 200);
	for (i = 0;i < SKYVERTICES;i++) { rndv(skyvertices[i], 3); if (scale != 1) VectorScale(skyvertices[i], scale, skyvertices[i]); }
	rsurface.texture = &texture;
	texture.currentmaterialflags = CHANCE(5) ? MATERIALFLAG_BLENDED : MATERIALFLAG_SKY;
	anymatrix(&rsurface.matrix);
	set(&r_sky_scissor, !CHANCE(10)); set(&r_q3bsp_renderskydepth, rnd(2)); set(&r_q1bsp_skymasking, rnd(2));
	skyrendermasked = rnd(2);
	if (CHANCE(50)) skyscissor[2] = 0;
	r_refdef.scene.worldmodel->brush.skymasking = rnd(2); r_refdef.scene.worldmodel->brush.isq3bsp = rnd(2);
	R_DrawTextureSurfaceList_Sky(1 + rnd(5), surfacelist);
	puts4("skys", skyscissor[0], skyscissor[1], skyscissor[2], skyscissor[3]);
}

static skinframe_t *test_skinframe(const char *name, int flags, int w, int h, int crc, qbool add)
{
	skinframe_t *s = R_SkinFrame_Find(name, flags, w, h, crc, add);
	put(TAG("skin", 0), ptr(s));
	if (s)
	{
		rtexture_t **t[] = {&s->stain, &s->merged, &s->base, &s->pants, &s->shirt, &s->nmap, &s->gloss, &s->glow, &s->fog, &s->reflect};
		int i;
		put(TAG("skin", 1), hash(s, sizeof(*s)));
		counts[N_FOUND]++;
		for (i = 0;i < COUNT(t);i++) if (CHANCE(20)) *t[i] = (rtexture_t *)(size_t)(1 + rnd(5));
	}
	return s;
}
static void anyname(char *name)
{
	static const char *extensions[] = {"", "", "", ".tga", ".pcx", ".lmp", ".png", ".jpg", ".wal", ".TGA", ".dds", ".tga.tga", ".", ".tgax", ".tga/", "\\x.tga", ":a", ".x/y", "/.jpg"};
	int i, n = CHANCE(5) ? 110 + rnd(40) : rnd(2);
	strcpy(name, CHANCE(50) ? "textures/" : CHANCE(20) ? "models/a.b/" : "");
	for (i = 0;i < n;i++) strcat(name, CHANCE(3) ? "." : "n");
	n = strlen(name);
	if (!CHANCE(5)) name[n++] = 'a' + rnd(10); // else it may be empty
	name[n] = 0;
	strcat(name, extensions[rnd(COUNT(extensions))]);
}
static void textures(void)
{
	static const int flags[] = {0, TEXF_MIPMAP, TEXF_ALPHA | TEXF_MIPMAP, TEXF_PERSISTENT, TEXF_ALPHA | TEXF_COMPRESS, TEXF_FORCE_RELOAD, TEXF_CLAMP, TEXF_PICMIP | TEXF_ISWORLD, TEXF_RENDERTARGET, TEXF_ISSPRITE, TEXF_ALLOWUPDATES};
	int i, n = 1 + rnd(20);
	char name[256];
	for (i = 0;i < n;i++)
	{
		anyname(name);
		switch (rnd(12))
		{
		default: test_skinframe(name, flags[rnd(COUNT(flags))] | (CHANCE(10) ? TEXF_FORCE_RELOAD : 0) | (CHANCE(5) ? (int)(rnd(65536) << 16 | rnd(65536)) : 0), CHANCE(80) ? 0 : 64, CHANCE(80) ? 0 : 64, CHANCE(80) ? 0 : 7, CHANCE(80)); break;
		case 0: { skinframe_t *s = NULL; while ((s = R_SkinFrame_FindNextByName(s, name))) { put(TAG("next", 0), ptr(s)); if (CHANCE(50)) R_SkinFrame_MarkUsed(s); } break; }
		case 1: R_SkinFrame_PrepareForPurge(); break;
		case 2: if (CHANCE(30)) R_SkinFrame_Purge(); break;
		}
	}
}

static void average(skinframe_t *skinframe, const unsigned char *skindata, int cnt, const unsigned int *palette)
{
#ifdef XRS_RUST
	xrs_rmain_averagecolor(skindata, cnt, palette, skinframe->avgcolor);
#else
	if (palette) { R_SKINFRAME_LOAD_AVERAGE_COLORS(cnt, ((unsigned char *)palette)[skindata[pix]*4 + comp]); }
	else { R_SKINFRAME_LOAD_AVERAGE_COLORS(cnt, skindata[4 * pix + comp]); }
#endif
}
static void fogmask(const unsigned char *basepixels, unsigned char *pixels, int cnt)
{
#ifdef XRS_RUST
	xrs_rmain_fogmask(basepixels, pixels, cnt);
#else
	int j;
	for (j = 0;j < cnt * 4;j += 4)
	{
		pixels[j+0] = 255;
		pixels[j+1] = 255;
		pixels[j+2] = 255;
		pixels[j+3] = basepixels[j+3];
	}
#endif
}
static void colors(void)
{
	static skinframe_t s;
	static unsigned int pixels[262144], out[262144], palette[256];
	int i, cnt = CHANCE(3) ? 262144 : CHANCE(10) ? 30000 + rnd(80000) : rnd(2000), black = rnd(3) * 45;
	for (i = 0;i < 256;i++) palette[i] = CHANCE(black) ? rnd(256) << 24 : rnd(65536) << 16 | rnd(65536);
	if (CHANCE(10)) memset(palette, 255, sizeof(palette));
	for (i = 0;i < cnt;i++) pixels[i] = palette[rnd(256)];
	average(&s, (unsigned char *)pixels, cnt, NULL); putf("avgc", s.avgcolor, 4);
	average(&s, data, cnt, palette); putf("avgp", s.avgcolor, 4);
	fogmask((unsigned char *)pixels, (unsigned char *)out, cnt); put(TAG("fogm", 0), hash(out, cnt * 4));
}

static void any_buffer_cvars(void)
{
	static const float megs[] = {0, 0.25, 0.25, 0.3, 0.5, 1, -1};
	int i;
	for (i = 0;i < R_BUFFERDATA_COUNT;i++) if (CHANCE(50)) set(&r_buffermegs[i], megs[rnd(COUNT(megs))]);
	if (CHANCE(50)) set(&r_framedatasize, rnd(8) * 0.07f);
	set(&r_bufferdata_persistent, !CHANCE(20)); vid.support.arb_buffer_storage = !CHANCE(20);
	r_uniformbufferalignment = 16 << rnd(5);
	set(&gl_paranoid, CHANCE(10));
}

static void reset(uint64_t seed, unsigned char *memory, size_t size)
{
	int i;
	rng = seed * 0x9E3779B97F4A7C15ull | 1; rng2 = seed * 0xD6E8FEB86659FD93ull | 1;
	arena = memory; arena_max = size; arena_used = 64; log_used = 0; numbuffers = 0; fences = 0;
	memset(counts, 0, sizeof(counts)); memset(&rsurface, 0, sizeof(rsurface)); memset(&r_refdef, 0, sizeof(r_refdef)); memset(&gl_state, 0, sizeof(gl_state)); memset(&r_skinframe, 0, sizeof(r_skinframe)); memset(&vid, 0, sizeof(vid));
	memset(programs, 0, sizeof(programs)); memset(uniforms, 0, sizeof(uniforms)); memset(skyscissor, 0, sizeof(skyscissor));
	memset(&gl_modelmatrix, 0, sizeof(gl_modelmatrix)); memset(&gl_viewmatrix, 0, sizeof(gl_viewmatrix)); memset(&gl_projectionmatrix, 0, sizeof(gl_projectionmatrix));
	memset(&gl_modelviewmatrix, 0, sizeof(gl_modelviewmatrix)); memset(&gl_modelviewprojectionmatrix, 0, sizeof(gl_modelviewprojectionmatrix)); memset(gl_modelview16f, 0, sizeof(gl_modelview16f)); memset(gl_modelviewprojection16f, 0, sizeof(gl_modelviewprojection16f));
	gl_modelmatrixchanged = true;
	GL_Backend_SetFunctions();
	r_skinframe.loadsequence = 1; r_skinframe.array.recordsize = sizeof(skinframe_t);
	data = (unsigned char *)test_alloc(RANDOM_SIZE);
	for (i = 0;i < RANDOM_SIZE;i += 4) { uint32_t v = (uint32_t)i * 2654435761u; memcpy(data + i, &v, 4); }
	for (i = 0;i < 4;i++) { modelbuffers[i] = (r_meshbuffer_t *)test_alloc(sizeof(r_meshbuffer_t)); modelbuffers[i]->bufferobject = i < 3 ? 1000 + i : 0; }
	surfaces = (msurface_t *)test_alloc(200 * sizeof(msurface_t));
	for (i = 0;i < 200;i++) { surfaces[i].num_firstvertex = rnd(10000); surfaces[i].num_vertices = rnd(100); surfaces[i].num_firsttriangle = rnd(10000); surfaces[i].num_triangles = rnd(100); }
	surfacelist = (const msurface_t **)test_alloc(SURFACELIST * sizeof(*surfacelist)); skyvertices = (float (*)[3])test_alloc(SKYVERTICES * sizeof(*skyvertices));
	for (i = 0;i < SURFACELIST;i++) surfacelist[i] = surfaces;
	for (i = 0;i < COUNT(entities);i++) entities[i] = (entity_render_t *)test_alloc(sizeof(entity_render_t));
	r_refdef.scene.worldentity = (entity_render_t *)test_alloc(sizeof(entity_render_t));
	r_refdef.scene.worldmodel = (model_t *)test_alloc(sizeof(model_t));
	r_refdef.view.colormask[0] = r_refdef.view.colormask[1] = 1;
	rndv(r_refdef.fogcolor, 3);
	for (i = 0;i < COUNT(programs);i++)
	{
		// one that failed to compile, and uniforms the program doesn't have
		programs[i].program = i;
		programs[i].loc_ModelViewProjectionMatrix = CHANCE(80) ? i << 5 : -1; programs[i].loc_ModelViewMatrix = CHANCE(80) ? i << 5 | 1 : -1;
#ifdef XRS_RUST
		if (i) xrs_material_program(programs + i);
#endif
	}
	r_glsl_permutation = NULL;
}

/// one random scene; the log and the arena are what can be compared
void TEST_NAME(run)(uint64_t seed, unsigned char *memory, size_t size, uint64_t *log, size_t logsize, test_result_t *result)
{
	int frame, frames, i, n;
	fast = false;
	test_log = log; log_max = logsize;
	reset(seed, memory, size);
	any_buffer_cvars();
	gpubehind = CHANCE(10);
	for (frame = 0, frames = 1 + rnd(CHANCE(90) ? 8 : 30);frame < frames;frame++)
	{
		put(TAG("FRAM", 0), frame);
		if (CHANCE(20)) any_buffer_cvars();
		if (CHANCE(3)) { R_FrameData_Reset(); R_BufferData_Reset(); }
		if (!frame || CHANCE(95)) R_FrameData_NewFrame();
		R_BufferData_NewFrame();
		if (gpubehind) { set(&r_bufferdata_persistent, 1); vid.support.arb_buffer_storage = true; flood(); }
		for (i = 0, n = rnd(12);i < n;i++)
			switch (rnd(12))
			{
			case 0: put(TAG("FRDA", 0), 0); framedata(); break;
			case 1: case 2: put(TAG("BUFF", 0), 0); bufferdata(); break;
			default: put(TAG("BATC", 0), 0); batch(); break;
			case 6: case 7: put(TAG("MATR", 0), 0); matrices(); break;
			case 8: put(TAG("ENTI", 0), 0); loops(); break;
			case 9: put(TAG("SKYS", 0), 0); sky(); break;
			case 10: put(TAG("SKIN", 0), 0); textures(); break;
			case 11: if (CHANCE(20)) { put(TAG("COLR", 0), 0); colors(); } break;
			}
		for (i = 0;i < r_stat_count;i++) put(TAG("stat", i), r_refdef.stats[i]);
	}
	put(TAG("RESE", 0), 0);
	R_FrameData_Reset(); R_BufferData_Reset();
	put(TAG("hash", 0), hash(r_skinframe.hash, sizeof(r_skinframe.hash))); put(TAG("hash", 1), r_skinframe.loadsequence);
	result->words = log_used; result->used = arena_used; memcpy(result->counts, counts, sizeof(counts));
}

/// the C's conversion of a float to a size
size_t TEST_NAME(size)(float f) { return (size_t)f; }

/// `what`: see tests/rmain_diff.rs
void TEST_NAME(bench)(int what, int loops, unsigned char *memory, size_t size)
{
	static int prepared = -1;
	static skinframe_t s;
	static unsigned int palette[256];
	static char names[256][64];
	// called as from other files of the engine, not inlined
	void *(*volatile alloc)(size_t) = R_FrameData_Alloc;
	r_meshbuffer_t *(*volatile store)(size_t, const void *, r_bufferdata_type_t, int *) = R_BufferData_Store;
	void (*volatile upload)(void) = RSurf_UploadBuffersForBatch;
	void (*volatile entitymatrix)(const matrix4x4_t *) = R_EntityMatrix;
	int i, j, offset;
	fast = true;
	if (prepared != what)
	{
		if (prepared >= 0) { R_FrameData_Reset(); R_BufferData_Reset(); }
		prepared = what;
		reset(12345, memory, size);
		set(&r_framedatasize, 4); for (i = 0;i < R_BUFFERDATA_COUNT;i++) set(&r_buffermegs[i], 4);
		set(&r_bufferdata_persistent, 1); vid.support.arb_buffer_storage = true; r_uniformbufferalignment = 64; set(&gl_paranoid, 0);
		set(&r_drawdecals, 1); set(&r_showsurfaces, 0); set(&r_sky_scissor, 1);
		r_refdef.scene.entities = entities; r_refdef.scene.numentities = 500; r_refdef.viewcache.entityvisible = visible;
		for (i = 0;i < 500;i++) { visible[i] = i % 3 == 0; entities[i]->model = i % 4 ? (model_t *)data : NULL; }
		for (i = 0;i < 256;i++) { sprintf(names[i], "textures/exomorphx/base_wall%i_long_name.tga", i); palette[i] = i * 0x01234567u; R_SkinFrame_Find(names[i], TEXF_MIPMAP, 0, 0, 0, true); }
		for (i = 0;i < SURFACELIST;i++) surfacelist[i] = surfaces + (i % 200) - (i % 5 == 0);
		surfacelist[0] = surfaces;
		rndv(&gl_viewmatrix.m[0][0], 16); rndv(&gl_projectionmatrix.m[0][0], 16); r_glsl_permutation = programs + 1;
		for (i = 0;i < SKYVERTICES;i++) rndv(skyvertices[i], 3);
		skyfirst = 0; skycount = 256; rndv(&rsurface.matrix.m[0][0], 16);
	}
	switch (what)
	{
	case 0: // memory
		for (i = 0;i < loops;i++) { R_FrameData_NewFrame(); for (j = 0;j < 100;j++) alloc(1000); }
		break;
	case 1: // small stores
		for (i = 0;i < loops;i++) { if (i % 16 == 0) R_BufferData_NewFrame(); for (j = 0;j < 100;j++) store(48, data, R_BUFFERDATA_UNIFORM, &offset); }
		break;
	case 2: // batches of a map: all in the buffers of the model, the same as before
	case 3: // two models in turn
	case 4: // generated vertices
		for (i = 0;i < loops;i++)
		{
			if (i % 16 == 0) R_BufferData_NewFrame();
			for (j = 0;j < 100;j++)
			{
				r_meshbuffer_t *b = what == 4 ? NULL : modelbuffers[what == 3 ? j & 1 : 0];
#define SET(field) rsurface.batch##field = (void *)data; rsurface.batch##field##_vertexbuffer = b; rsurface.batch##field##_bufferoffset = 64;
				SET(vertex3f) SET(svector3f) SET(tvector3f) SET(normal3f) SET(texcoordtexture2f) SET(texcoordlightmap2f)
				rsurface.batchelement3s = (unsigned short *)data; rsurface.batchelement3s_indexbuffer = b;
				rsurface.batchnumvertices = 24; rsurface.batchnumtriangles = 12;
				upload();
			}
		}
		break;
	case 5:
		for (i = 0;i < loops * 100;i++) { matrix4x4_t m = identitymatrix; m.m[0][3] = i; entitymatrix(&m); }
		break;
	case 6: for (i = 0;i < loops;i++) R_AnimCache_ClearCache(); break;
	case 7: for (i = 0;i < loops;i++) R_DrawModelDecals(); break;
	case 8: { static texture_t t; rsurface.texture = &t; for (i = 0;i < loops * 10;i++) R_DrawTextureSurfaceList_Sky(1, surfacelist); break; }
	case 9: for (i = 0;i < loops;i++) for (j = 0;j < 256;j++) R_SkinFrame_Find(names[j], TEXF_MIPMAP, 0, 0, 0, false); break;
	case 10: for (i = 0;i < loops;i++) average(&s, data, 262144, NULL); break;
	case 11: for (i = 0;i < loops;i++) average(&s, data, 262144, palette); break;
	}
}
