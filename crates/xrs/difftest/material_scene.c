// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// The engine around the slices of gl_rmain.c that difftest/material.rs cuts out: it makes a random scene from a seed,
// draws it, and records what happens. It is compiled into the original C and into the port, which run one after the
// other in the same memory (the arena), so their pointers can be compared.

typedef struct test_result_s
{
	size_t words; // of the log
	size_t used; // bytes of the arena
	uint64_t uniformcalls, bindcalls, draws, batches;
}
test_result_t;

static unsigned char *arena;
static size_t arena_used, arena_max;
static size_t frame_begin, frame_used, frame_mark;
static uint64_t *test_log;
static size_t log_used, log_max;
static qbool fast; // for benchmarks: no log
static test_result_t counts;

// random numbers
static uint64_t rng;
static uint32_t rnd(uint32_t n)
{
	rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17;
	return (uint32_t)((rng * 0x2545F4914F6CDD1Dull) >> 32) % n;
}
#define CHANCE(percent) (rnd(100) < (percent))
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
static uint64_t mix(uint64_t h, uint64_t v) { h = (h ^ v) * 0x9E3779B97F4A7C15ull; return h ^ (h >> 29); }

#undef strcpy

// memory
static void *test_alloc(size_t size)
{
	void *p;
	size = (size + 15) & ~(size_t)15;
	if (arena_used + size > arena_max) abort();
	p = arena + arena_used;
	arena_used += size;
	memset(p, 0, size);
	return p;
}
#undef Mem_Alloc
#define Mem_Alloc(pool, size) test_alloc(size)
#undef Mem_Free
#define Mem_Free(p) ((void)(p))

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
	return ~0ull; // the recoloured entity and other things that each side has its own of
}
static uint32_t fbits(float f) { uint32_t u; memcpy(&u, &f, 4); return u; }
static uint64_t dbits(double f) { uint64_t u; memcpy(&u, &f, 8); return u; }
static void putf(const char *tag, const float *v, int n) { int i; for (i = 0;i < n;i++) put(TAG(tag, i), fbits(v[i])); }

// variables of the engine
rsurfacestate_t rsurface;
r_refdef_t r_refdef;
r_framebufferstate_t r_fb;
static r_glsl_permutation_t *r_glsl_permutation;
int r_textureframe;
client_state_t cl;
client_static_t cls;
viddef_t vid;
entity_t cl_meshentities[NUM_MESHENTITIES];
qbool r_gpuskeletal;
r_shadow_bouncegrid_state_t r_shadow_bouncegrid_state;
int skyrenderlater;
vec3_t vec3_origin = {0, 0, 0};
gamemode_t gamemode;
mempool_t *r_main_mempool;
static rtexturepool_t *r_main_texturepool;
qbool vid_gammatables_trivial;
unsigned int vid_gammatables_serial;
static unsigned int r_texture_gammaramps_serial;
qbool r_shadow_usingshadowmap2d, r_shadow_usingshadowmaportho, r_shadow_shadowmapvsdct, r_shadow_usingdeferredprepass;
matrix4x4_t r_shadow_shadowmapmatrix;
float r_shadow_modelshadowmap_texturescale[4], r_shadow_modelshadowmap_parameters[4], r_shadow_lightshadowmap_texturescale[4], r_shadow_lightshadowmap_parameters[4];
qbool gl_modelmatrixchanged;
matrix4x4_t gl_modelmatrix, gl_viewmatrix, gl_projectionmatrix, gl_modelviewmatrix, gl_modelviewprojectionmatrix;
float gl_modelview16f[16], gl_modelviewprojection16f[16];
#undef CHECKGLERROR
#define CHECKGLERROR
// not reached
void AnglesFromVectors(vec3_t angles, const vec3_t forward, const vec3_t up, qbool flippitch) { abort(); }
void AngleVectorsDuke3DFLU(const vec3_t angles, vec3_t forward, vec3_t left, vec3_t up, double maxShearAngle) { abort(); }
float VectorNormalizeLength(vec3_t v) { abort(); }
void Con_DPrintf(const char *fmt, ...) { }
void xrs_noise4f_tables(float *a, int *b) { }
static uint64_t scene_seed;

// OpenGL: what is set, and the uniforms of each program
#define PROGRAMS 1024
static struct { int blend[2], a2c, depthmask, depthtest, cull; float range[2], offset[2]; rtexture_t *textures[32]; int program, ubo[4]; } gls;
static r_glsl_permutation_t programs[PROGRAMS];
static float uniforms[PROGRAMS][64][16];
static int numprograms, relinks;
static int sizes[PROGRAMS][64];
static void uniform(int location, int n, const float *v)
{
	counts.uniformcalls++;
	put(0, 0); // not compared: the test drops it, it's there to find the place of a difference
	if (location == -1) return; // OpenGL ignores it (LightGridNormalMatrix is set without a check)
	if (location < 0 || location >= 64) abort();
	if (!gls.program) return; // an error in OpenGL
	memcpy(uniforms[gls.program - 1][location], v, n * sizeof(float));
	sizes[gls.program - 1][location] = n;
}
static void GLAPIENTRY gl1f(GLint l, GLfloat a) { uniform(l, 1, &a); }
static void GLAPIENTRY gl2f(GLint l, GLfloat a, GLfloat b) { float v[2] = {a, b}; uniform(l, 2, v); }
static void GLAPIENTRY gl3f(GLint l, GLfloat a, GLfloat b, GLfloat c) { float v[3] = {a, b, c}; uniform(l, 3, v); }
static void GLAPIENTRY gl4f(GLint l, GLfloat a, GLfloat b, GLfloat c, GLfloat d) { float v[4] = {a, b, c, d}; uniform(l, 4, v); }
static void GLAPIENTRY glm3(GLint l, GLsizei n, GLboolean t, const GLfloat *v) { if (n != 1 || t) abort(); uniform(l, 9, v); }
static void GLAPIENTRY glm4(GLint l, GLsizei n, GLboolean t, const GLfloat *v) { if (n != 1 || t) abort(); uniform(l, 16, v); }
static void (GLAPIENTRY *qglUniform1f)(GLint, GLfloat) = gl1f;
static void (GLAPIENTRY *qglUniform2f)(GLint, GLfloat, GLfloat) = gl2f;
static void (GLAPIENTRY *qglUniform3f)(GLint, GLfloat, GLfloat, GLfloat) = gl3f;
static void (GLAPIENTRY *qglUniform4f)(GLint, GLfloat, GLfloat, GLfloat, GLfloat) = gl4f;
static void (GLAPIENTRY *qglUniformMatrix3fv)(GLint, GLsizei, GLboolean, const GLfloat *) = glm3;
static void (GLAPIENTRY *qglUniformMatrix4fv)(GLint, GLsizei, GLboolean, const GLfloat *) = glm4;
static void qglUseProgram(GLuint p) { gls.program = p; }
static void qglBindBufferRange(GLenum target, GLuint index, GLuint buffer, GLintptr offset, GLsizeiptr size)
{
	gls.ubo[0] = index; gls.ubo[1] = buffer; gls.ubo[2] = offset; gls.ubo[3] = size;
}

static r_glsl_permutation_t *R_GLSL_FindPermutation(unsigned int mode, uint64_t permutation)
{
	static r_glsl_permutation_t *last;
	int i;
	if (last && last < programs + numprograms && last->mode == mode && last->permutation == permutation)
		return last;
	for (i = 0;i < numprograms;i++)
		if (programs[i].mode == mode && programs[i].permutation == permutation)
			return last = &programs[i];
	if (numprograms == PROGRAMS) abort();
	last = &programs[numprograms++];
	memset(last, 0, sizeof(*last));
	last->mode = mode;
	last->permutation = permutation;
	return last;
}
/// which uniforms and samplers a shader has follows from its mode and permutation
static void R_GLSL_CompilePermutation(r_glsl_permutation_t *p, unsigned int mode, uint64_t permutation)
{
	int i, location = 0, sampler = 0;
	uint64_t h = mix(mix(scene_seed + relinks, mode), permutation);
	int percent = (h & 7) == 0 ? 100 : (h & 7) == 1 ? 20 : 60;
	int *units = &p->tex_Texture_First, *locations = &p->loc_Texture_First;
	if (p->compiled) return;
	p->compiled = true;
	p->program = 0;
	if (!fast && h % 23 == 0) return; // failed
	p->program = (int)(p - programs) + 1;
	memset(uniforms[p->program - 1], 0, sizeof(uniforms[0]));
	memset(sizes[p->program - 1], 0, sizeof(sizes[0]));
	for (i = 0;i < 91;i++)
	{
		qbool has;
		h = mix(h, i);
		has = (h >> 20) % 100 < percent;
		if (i < 30)
		{
			has = has && sampler < 32;
			units[i] = has ? sampler++ : -1;
			locations[i] = has ? 1000 + i : -1;
		}
		else
			locations[i] = has && location < 64 ? location++ : -1;
	}
	p->ubiloc_Skeletal_Transform12_UniformBlock = h & 1024 ? 0 : -1;
	p->ubibind_Skeletal_Transform12_UniformBlock = h & 1024 ? 0 : -1;
#ifdef XRS_RUST
	xrs_material_program(p);
#endif
}

/// everything that decides what a draw call does
static void snapshot(void)
{
	int i, n;
	rsurfacestate_t rs;
	uint64_t *words = (uint64_t *)&rs;
	counts.draws++;
	if (fast) return;
	put(TAG("draw", 0), counts.draws);
	for (i = 0;i < 2;i++) put(TAG("blnd", i), gls.blend[i]);
	put(TAG("a2c ", 0), gls.a2c); put(TAG("mask", 0), gls.depthmask); put(TAG("test", 0), gls.depthtest); put(TAG("cull", 0), gls.cull);
	putf("rang", gls.range, 2); putf("poly", gls.offset, 2);
	for (i = 0;i < 32;i++) put(TAG("tex ", i), ptr(gls.textures[i]));
	for (i = 0;i < 4;i++) put(TAG("ubo ", i), gls.ubo[i]);
	put(TAG("prog", 0), gls.program);
	if (r_glsl_permutation) { put(TAG("perm", 0), r_glsl_permutation->permutation); put(TAG("mode", 0), r_glsl_permutation->mode); }
	if (gls.program)
		for (i = 0;i < 64;i++)
			if ((n = sizes[gls.program - 1][i]))
			{
				int slot, j;
				for (slot = 30;slot < 91 && (&r_glsl_permutation->loc_Texture_First)[slot] != i;slot++);
				for (j = 0;j < n;j++) put(TAG("unif", slot * 16 + j), fbits(uniforms[gls.program - 1][i][j]));
			}
	// rsurface without its padding
	memset(&rs, 0, sizeof(rs));
	memcpy(&rs, &rsurface, sizeof(rs));
	memset((char *)&rs + 2, 0, 2); memset((char *)&rs + 322, 0, 2); memset((char *)&rs + 892, 0, 4); memset((char *)&rs + 921, 0, 3); memset((char *)&rs + 956, 0, 4); memset((char *)&rs + 1188, 0, 4);
	for (i = 0;i < 11;i++) { memset((char *)&rs + 32 + i * 24 + 20, 0, 4); if (i < 10) memset((char *)&rs + 352 + i * 24 + 20, 0, 4); }
	if (ptr(rs.entity) == ~0ull) rs.entity = NULL;
	if (ptr(rs.texture) == ~0ull) rs.texture = NULL; // of R_DrawCustomSurface
	for (i = 0;i < (int)(sizeof(rs) / 8);i++) put(TAG("rsur", i * 8), words[i]);
}
static void putlist(const char *tag, int n, const msurface_t **list) { int i; put(TAG(tag, 0), n); if (!fast) for (i = 0;i < n;i++) put(TAG(tag, i + 1), ptr(list[i])); }

void GL_BlendFunc(int a, int b) { gls.blend[0] = a; gls.blend[1] = b; }
void GL_AlphaToCoverage(qbool a) { gls.a2c = a; }
void GL_DepthMask(int a) { gls.depthmask = a; }
void GL_DepthTest(int a) { gls.depthtest = a; }
void GL_DepthRange(float a, float b) { gls.range[0] = a; gls.range[1] = b; }
void GL_PolygonOffset(float a, float b) { gls.offset[0] = a; gls.offset[1] = b; }
void GL_CullFace(int a) { gls.cull = a; }
void GL_ColorMask(int r, int g, int b, int a) { put(TAG("cmsk", 0), r | g << 1 | b << 2 | a << 3); }
void GL_Color(float r, float g, float b, float a) { }
void R_Mesh_TexBind(unsigned int unit, rtexture_t *tex) { counts.bindcalls++; if (unit >= 32) abort(); gls.textures[unit] = tex; }
int R_TextureFlags(rtexture_t *t) { return t->texnum % 3 == 0 ? TEXF_ALPHA : 0; }

void R_FrameData_SetMark(void) { frame_mark = frame_used; put(TAG("fmrk", 0), frame_used); }
void R_FrameData_ReturnToMark(void) { put(TAG("fret", 0), frame_used); frame_used = frame_mark; }
void *R_FrameData_Alloc(size_t size)
{
	void *p = arena + frame_begin + frame_used;
	size = (size + 15) & ~(size_t)15;
	frame_used += size;
	if (frame_begin + frame_used > arena_max) abort();
	if (!fast) memset(p, 0xAA, size);
	put(TAG("fram", 0), size);
	return p;
}
r_meshbuffer_t *R_BufferData_Store(size_t size, const void *data, r_bufferdata_type_t type, int *offset)
{
	static r_meshbuffer_t *buffer;
	put(TAG("buff", type), size);
	put(TAG("bufd", type), ptr(data));
	if (size % 5 == 1) { *offset = 0; return NULL; }
	*offset = size * 16;
	buffer = (r_meshbuffer_t *)R_FrameData_Alloc(sizeof(r_meshbuffer_t));
	memset(buffer, 0, sizeof(*buffer));
	buffer->bufferobject = 1 + size;
	return buffer;
}
static void fill(const char *tag, float *out, int n, uint64_t h)
{
	int i;
	put(TAG(tag, 0), ptr(out));
	if (out) for (i = 0;i < n;i++) { h = mix(h, i); out[i] = (int)(h >> 50) * (1.0f / 128.0f) - 64; }
}
void Mod_Skeletal_BuildTransforms(const model_t *model, const frameblend_t *frameblend, const skeleton_t *skeleton, float *bonepose, float *boneposerelative)
{
	put(TAG("bone", 0), ptr(model)); put(TAG("bone", 1), ptr(frameblend)); put(TAG("bone", 2), ptr(skeleton)); put(TAG("bone", 3), ptr(bonepose));
	fill("bone", boneposerelative, model->num_bones * 12, 5);
}
static void test_animate(const model_t *model, const frameblend_t *frameblend, const skeleton_t *skeleton, float *vertex3f, float *normal3f, float *svector3f, float *tvector3f)
{
	int n = model->surfmesh.num_vertices * 3;
	putf("anim", &frameblend->lerp, 1); put(TAG("anim", 1), ptr(model)); put(TAG("anim", 2), ptr(skeleton));
	fill("anmv", vertex3f, n, 1); fill("anmn", normal3f, n, 2); fill("anms", svector3f, n, 3); fill("anmt", tvector3f, n, 4);
}
static void test_draw(entity_render_t *ent) { }
void Mod_BuildNormals(int first, int numvertices, int numtriangles, const float *vertex3f, const int *elements, float *normal3f, qbool areaweighting)
{
	put(TAG("nrml", 0), first); put(TAG("nrml", 1), numtriangles); put(TAG("nrml", 2), ptr(vertex3f)); put(TAG("nrml", 3), ptr(elements)); put(TAG("nrml", 4), areaweighting);
	fill("nrml", normal3f, numvertices * 3, 6);
}
void Mod_BuildTextureVectorsFromNormals(int first, int numvertices, int numtriangles, const float *vertex3f, const float *texcoord2f, const float *normal3f, const int *elements, float *svector3f, float *tvector3f, qbool areaweighting)
{
	put(TAG("vect", 0), first); put(TAG("vect", 1), numtriangles); put(TAG("vect", 2), ptr(vertex3f)); put(TAG("vect", 3), ptr(elements)); put(TAG("vect", 4), areaweighting); put(TAG("vect", 5), ptr(texcoord2f)); put(TAG("vect", 6), ptr(normal3f));
	fill("vecs", svector3f, numvertices * 3, 7); fill("vect", tvector3f, numvertices * 3, 8);
}

/// stands in for RSurf_PrepareVerticesForBatch, which has its own test: the batch is the model's arrays, or with
/// BATCHNEED_NOGAPS their part from the first vertex on
static void test_prepare(rsurfacestate_t *rs, int need, int n, const msurface_t **list)
{
	int first = list[0]->num_firstvertex, i;
	counts.batches++;
	put(TAG("prep", 0), need);
	putlist("prpl", n, list);
	memcpy(&rs->batchvertex3f, &rs->modelvertex3f, 260);
	rs->batchfirstvertex = first;
	rs->batchnumvertices = list[0]->num_vertices;
	rs->batchfirsttriangle = list[0]->num_firsttriangle;
	rs->batchnumtriangles = 0;
	for (i = 0;i < n;i++) rs->batchnumtriangles += list[i]->num_triangles;
	rs->batchgeneratedvertex = false;
	rs->batchmultidraw = n > 1 && (need & BATCHNEED_ALLOWMULTIDRAW);
	rs->batchmultidrawnumsurfaces = n;
	rs->batchmultidrawsurfacelist = NULL;
	if (need & BATCHNEED_NOGAPS)
	{
		rs->batchfirstvertex = 0;
		if (rs->batchvertex3f) rs->batchvertex3f += 3 * first;
		if (rs->batchnormal3f) rs->batchnormal3f += 3 * first;
	}
	rs->batchskeletalnumtransforms = rs->entityskeletalnumtransforms;
	rs->batchskeletaltransform3x4 = rs->entityskeletaltransform3x4;
	rs->batchskeletaltransform3x4buffer = rs->entityskeletaltransform3x4buffer;
	rs->batchskeletaltransform3x4offset = rs->entityskeletaltransform3x4offset;
	rs->batchskeletaltransform3x4size = rs->entityskeletaltransform3x4size;
}
void RSurf_PrepareVerticesForBatch(int need, int n, const msurface_t **list) { test_prepare(&rsurface, need, n, list); }
struct xrs_rsurf_env_s;
void xrs_rsurf_prepare(rsurfacestate_t *rs, const struct xrs_rsurf_env_s *env, int need, int n, const msurface_t **list) { if (rs != &rsurface) abort(); test_prepare(rs, need, n, list); }
void RSurf_UploadBuffersForBatch(void) { put(TAG("upld", 0), 0); }
void R_Mesh_PrepareVertices_Vertex3f(int n, const float *v, const r_meshbuffer_t *b, int o) { put(TAG("pv3f", 0), n); put(TAG("pv3f", 1), ptr(v)); put(TAG("pv3f", 2), ptr(b)); put(TAG("pv3f", 3), o); }
void RSurf_DrawBatch(void) { snapshot(); }
static void test_sky(int n, const msurface_t **list) { putlist("sky ", n, list); RSurf_SetupDepthAndCulling(false); snapshot(); }
static void test_showsurfaces(int n, const msurface_t **list, qbool writedepth) { putlist("show", n, list); put(TAG("show", 0), writedepth); snapshot(); }

// the transparent queue
static struct { const entity_render_t *ent; const rtlight_t *rtlight; int surface; void (*callback)(const entity_render_t *, const rtlight_t *, int, int *); } queue[4096];
static int queued;
void R_MeshQueue_AddTransparent(dptransparentsortcategory_t category, const vec3_t center, void (*callback)(const entity_render_t *ent, const rtlight_t *rtlight, int numsurfaces, int *surfacelist), const entity_render_t *ent, int surfacenumber, const rtlight_t *rtlight)
{
	put(TAG("trns", 0), category); putf("trnc", center, 3); put(TAG("trns", 1), ptr(ent)); put(TAG("trns", 2), surfacenumber); put(TAG("trns", 3), ptr(rtlight));
	if (queued == 4096) return;
	queue[queued].ent = ent; queue[queued].rtlight = rtlight; queue[queued].surface = surfacenumber; queue[queued++].callback = callback;
}
void R_SkinFrame_GenerateTexturesFromQPixels(skinframe_t *skinframe, qbool colormapped)
{
	put(TAG("qpix", colormapped), ptr(skinframe));
	// as the engine: the first use makes the textures
	if (colormapped) { if (!skinframe->base) skinframe->base = (rtexture_t *)skinframe->qpixels; }
	else if (!skinframe->merged) skinframe->merged = (rtexture_t *)skinframe->qpixels;
}
void R_BuildLightMap(const entity_render_t *ent, msurface_t *surface, int combine)
{
	put(TAG("lmap", combine), ptr(surface));
	ent->model->brushq1.lightmapupdateflags[surface - ent->model->data_surfaces] = false;
}
static void R_DrawDebugModel(void) { put(TAG("dbug", 0), 0); }
static void R_BuildFogTexture(void)
{
	put(TAG("fogt", 0), 0);
	r_refdef.fogmasktable_start = r_refdef.fog_start; r_refdef.fogmasktable_alpha = r_refdef.fog_alpha;
	r_refdef.fogmasktable_range = r_refdef.fogrange; r_refdef.fogmasktable_density = r_refdef.fog_density;
}
static void R_BuildFogHeightTexture(void) { put(TAG("fogh", 0), 0); strcpy(r_refdef.fogheighttexturename, r_refdef.fog_height_texturename); r_refdef.fog_height_tablesize = r_refdef.fogheighttexturename[0] ? 64 : 0; }
void R_Textures_Frame(void) { }
void VID_BuildGammaTables(unsigned short *ramp, int n) { int i; for (i = 0;i < 3 * n;i++) ramp[i] = i % 7 == 0 ? 65535 : (uint32_t)i * 2654435761u >> 16; }
static void putpixels(const unsigned char *p) { int i; for (i = 0;i < 1024;i++) put(TAG("gamm", i), p[i]); }
void R_UpdateTexture(rtexture_t *rt, const unsigned char *data, int x, int y, int z, int w, int h, int d, int combine) { putpixels(data); }
rtexture_t *R_LoadTexture2D(rtexturepool_t *pool, const char *identifier, int w, int h, const unsigned char *data, textype_t type, int flags, int miplevel, const unsigned int *palette) { putpixels(data); return (rtexture_t *)test_alloc(sizeof(rtexture_t)); }
void Cvar_SetValueQuick(cvar_t *var, float value) { var->value = value; var->integer = (int)value; }

// QuakeWorld skins are loaded by name
typedef struct r_qwskincache_s { char name[MAX_QPATH]; skinframe_t *skinframe; } r_qwskincache_t;
static r_qwskincache_t *r_qwskincache;
static int r_qwskincache_size;
static skinframe_t *qwskins[3];
static void R_LoadQWSkin(r_qwskincache_t *cache, const char *skinname) { put(TAG("qwsk", 0), skinname[0]); strcpy(cache->name, skinname); cache->skinframe = qwskins[skinname[0] % 3]; }

// THE SLICES

#define COUNT(a) (int)(sizeof(a) / sizeof((a)[0]))
#define PICK(...) ((const int[]){__VA_ARGS__})[rnd(COUNT(((const int[]){__VA_ARGS__})))]

static rtexture_t *textures[24];
static skinframe_t *skinframes[24];
static r_meshbuffer_t *buffers[8];
static rtexture_t *anytexture(int nullpercent) { return CHANCE(nullpercent) ? NULL : textures[rnd(COUNT(textures))]; }
static r_meshbuffer_t *anybuffer(void) { return buffers[rnd(COUNT(buffers))]; }

static void anymatrix(matrix4x4_t *m)
{
	if (CHANCE(20)) *m = identitymatrix;
	else if (CHANCE(80)) Matrix4x4_CreateFromQuakeEntity(m, rnd(4000) - 2000.0f, rnd(4000) - 2000.0f, rnd(1000) * 0.37f, rnd(360), rnd(360), rnd(360), CHANCE(60) ? 1 : 0.1f + rnd(100) * 0.05f);
	else { rndv(&m->m[0][0], 16); m->m[0][0] += 0.01f; }
}
static void make_skinframe(skinframe_t *s)
{
	s->merged = anytexture(30); s->base = anytexture(10); s->pants = anytexture(50); s->shirt = anytexture(50); s->nmap = anytexture(30);
	s->gloss = anytexture(50); s->glow = anytexture(50); s->fog = anytexture(50); s->reflect = anytexture(80);
	if (CHANCE(5)) s->qpixels = (unsigned char *)textures[rnd(COUNT(textures))];
}
static texture_shaderpass_t *make_pass(void)
{
	texture_shaderpass_t *p = (texture_shaderpass_t *)test_alloc(sizeof(*p));
	int i, n;
	p->framerate = CHANCE(20) ? 0 : rnd(100) * 0.13f;
	p->numframes = CHANCE(60) ? 1 : 1 + rnd(TEXTURE_MAXFRAMES);
	for (i = 0;i < TEXTURE_MAXFRAMES;i++) p->skinframes[i] = skinframes[rnd(COUNT(skinframes))];
	for (i = 0, n = CHANCE(60) ? 0 : 1 + rnd(3);i < n;i++)
	{
		p->tcmods[i].tcmod = (q3tcmod_t)(1 + rnd(Q3TCMOD_COUNT - 1));
		rndv(p->tcmods[i].parms, Q3TCMOD_MAXPARMS);
		if (p->tcmods[i].tcmod == Q3TCMOD_PAGE) { p->tcmods[i].parms[0] = 1 + rnd(3); p->tcmods[i].parms[1] = 1 + rnd(3); p->tcmods[i].parms[2] = 0.5f; }
		p->tcmods[i].wavefunc = (q3wavefunc_t)(rnd(Q3WAVEFUNC_COUNT) | (CHANCE(20) ? (1 + rnd(4)) << Q3WAVEFUNC_USER_SHIFT : 0));
		rndv(p->tcmods[i].waveparms, Q3WAVEPARMS);
	}
	return p;
}
static void make_texture(texture_t *t)
{
	static const int blend[] = {GL_ZERO, GL_ONE, GL_SRC_COLOR, GL_ONE_MINUS_SRC_COLOR, GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA, GL_DST_ALPHA, GL_ONE_MINUS_DST_ALPHA, GL_DST_COLOR, GL_ONE_MINUS_DST_COLOR};
	int f = CHANCE(85) ? MATERIALFLAG_WALL : CHANCE(70) ? MATERIALFLAG_SKY : 0;
#define SOMETIMES(percent, flags) if (CHANCE(percent)) f |= (flags)
	SOMETIMES(6, MATERIALFLAG_NODRAW); SOMETIMES(6, MATERIALFLAG_ALPHA | MATERIALFLAG_BLENDED); SOMETIMES(6, MATERIALFLAG_ADD | MATERIALFLAG_BLENDED); SOMETIMES(8, MATERIALFLAG_CUSTOMBLEND | MATERIALFLAG_BLENDED);
	SOMETIMES(4, MATERIALFLAG_NODEPTHTEST); SOMETIMES(10, MATERIALFLAG_WATERALPHA); SOMETIMES(10, MATERIALFLAG_FULLBRIGHT); SOMETIMES(5, MATERIALFLAG_WATERSCROLL); SOMETIMES(12, MATERIALFLAG_ALPHATEST);
	SOMETIMES(5, MATERIALFLAG_NOSHADOW); SOMETIMES(10, MATERIALFLAG_NOCULLFACE); SOMETIMES(5, MATERIALFLAG_SHORTDEPTHRANGE); SOMETIMES(10, MATERIALFLAG_WATERSHADER); SOMETIMES(10, MATERIALFLAG_REFRACTION);
	SOMETIMES(10, MATERIALFLAG_REFLECTION); SOMETIMES(10, MATERIALFLAG_MODELLIGHT); SOMETIMES(5, MATERIALFLAG_CUSTOMSURFACE); SOMETIMES(5, MATERIALFLAG_CAMERA); SOMETIMES(5, MATERIALFLAG_NORTLIGHT);
	SOMETIMES(8, MATERIALFLAG_ALPHAGEN_VERTEX); SOMETIMES(5, MATERIALFLAG_OCCLUDE); SOMETIMES(8, MATERIALFLAG_VERTEXCOLOR); SOMETIMES(8, MATERIALFLAG_LIGHTGRID); SOMETIMES(3, MATERIALFLAG_TRANSDEPTH);
	t->basematerialflags = f;
	t->basealpha = CHANCE(80) ? 1 : rndf();
	t->biaspolygonfactor = rndf(); t->biaspolygonoffset = rndf();
	// (a missing QuakeWorld skin falls back to it)
	if (!CHANCE(10) || !qwskins[0] || !qwskins[1] || !qwskins[2]) t->materialshaderpass = make_pass();
	if (CHANCE(20)) t->backgroundshaderpass = make_pass();
	t->currentskinframe = t->materialshaderpass ? t->materialshaderpass->skinframes[0] : skinframes[0];
	t->backgroundcurrentskinframe = t->backgroundshaderpass ? t->backgroundshaderpass->skinframes[0] : CHANCE(5) ? skinframes[1] : NULL;
	t->reflectcubetexture = anytexture(70);
	t->customblendfunc[0] = blend[rnd(COUNT(blend))]; t->customblendfunc[1] = blend[rnd(COUNT(blend))];
	if (CHANCE(20)) { t->customblendfunc[0] = GL_ONE; t->customblendfunc[1] = GL_ONE_MINUS_SRC_ALPHA; }
	t->reflectmin = rndf(); t->reflectmax = rndf(); t->refractfactor = rndf(); t->reflectfactor = rndf(); rndv(t->refractcolor4f, 4); rndv(t->reflectcolor4f, 4);
	t->r_water_wateralpha = rndf(); rndv(t->r_water_waterscroll, 2);
	t->offsetmapping = (dpoffsetmapping_technique_t)rnd(4); t->offsetscale = rndf(); t->offsetbias = CHANCE(50) ? 0 : rndf();
	t->transparentsort = (dptransparentsortcategory_t)rnd(3);
	t->specularscalemod = CHANCE(60) ? 1 : rndf(); t->specularpowermod = CHANCE(60) ? 1 : rndf();
	t->update_lastrenderframe = -1;
}
static struct { model_t *model; int textures; } made[8];
static int nummade;
static model_t *make_model(qbool world, int numsurfaces, int numtextures)
{
	model_t *m = (model_t *)test_alloc(sizeof(*m));
	surfmesh_t *mesh = &m->surfmesh;
	int skins = world || CHANCE(50) ? 1 : 1 + rnd(3), groups = 1, i, j, numvertices = 0, numtriangles = 0;
	strcpy(m->name, CHANCE(50) ? "progs/player.mdl" : "models/other.md3");
	m->numskins = skins;
	// (the world has none: R_DrawCustomSurface has only one texture)
	if (!world && CHANCE(30))
	{
		m->skinscenes = (animscene_t *)test_alloc(skins * sizeof(animscene_t));
		for (i = 0, groups = 0;i < skins;i++)
		{
			m->skinscenes[i].firstframe = groups; m->skinscenes[i].framecount = 1 + rnd(3); m->skinscenes[i].framerate = rnd(50) * 0.3f;
			groups += m->skinscenes[i].framecount;
		}
	}
	else
		groups = skins;
	m->num_surfaces = numsurfaces;
	// a surface's texture is followed by those of the other skins, num_surfaces apart
	m->data_textures = (texture_t *)test_alloc(groups * numsurfaces * sizeof(texture_t));
	m->data_surfaces = (msurface_t *)test_alloc(numsurfaces * sizeof(msurface_t));
	made[nummade].model = m; made[nummade++].textures = groups * numsurfaces;
	for (i = 0;i < groups * numsurfaces;i++)
		if (i % numsurfaces < numtextures) make_texture(m->data_textures + i);
	for (i = 0;i < groups * numsurfaces;i++)
		if (i % numsurfaces < numtextures && CHANCE(12))
		{
			texture_t *t = m->data_textures + i;
			t->animated = 1 + rnd(2);
			t->anim_total[0] = 1 + rnd(10); t->anim_total[1] = CHANCE(50) ? 0 : 1 + rnd(10);
			for (j = 0;j < 20;j++) t->anim_frames[j / 10][j % 10] = m->data_textures + rnd(groups) * numsurfaces + rnd(numtextures);
		}
	for (i = 0;i < numsurfaces;i++)
	{
		msurface_t *s = m->data_surfaces + i;
		s->texture = m->data_textures + rnd(numtextures);
		s->num_firstvertex = numvertices; s->num_vertices = CHANCE(5) ? 0 : 1 + rnd(12); numvertices += s->num_vertices;
		s->num_firsttriangle = numtriangles; s->num_triangles = rnd(10); numtriangles += s->num_triangles;
		s->lightmaptexture = CHANCE(30) ? NULL : textures[rnd(3)];
		s->deluxemaptexture = CHANCE(30) ? NULL : textures[3 + rnd(3)];
		rndv(s->mins, 3); rndv(s->maxs, 3);
	}
	// sorted by texture and lightmap, more or less
	m->modelsurfaces_sorted = (int *)test_alloc(numsurfaces * sizeof(int));
	for (i = 0;i < numsurfaces;i++) m->modelsurfaces_sorted[i] = i;
	for (i = 1;i < numsurfaces;i++)
	{
		int k = m->modelsurfaces_sorted[i];
#define KEY(k) ((size_t)m->data_surfaces[k].texture * 256 + (size_t)m->data_surfaces[k].lightmaptexture % 251)
		for (j = i;j > 0 && KEY(m->modelsurfaces_sorted[j - 1]) > KEY(k);j--) m->modelsurfaces_sorted[j] = m->modelsurfaces_sorted[j - 1];
		m->modelsurfaces_sorted[j] = k;
	}
	if (!fast && CHANCE(5)) m->modelsurfaces_sorted[0] = m->modelsurfaces_sorted[numsurfaces - 1]; // not a permutation
	m->submodelsurfaces_start = fast || CHANCE(60) ? 0 : rnd(numsurfaces); m->submodelsurfaces_end = numsurfaces;
	mesh->num_vertices = numvertices; mesh->num_triangles = numtriangles;
#define ARRAY(field, size) { mesh->data_##field = (void *)test_alloc((size) + 16); mesh->data_##field##_vertexbuffer = anybuffer(); mesh->data_##field##_bufferoffset = rnd(1000) * 16; }
	ARRAY(vertex3f, numvertices * 12) ARRAY(svector3f, numvertices * 12) ARRAY(tvector3f, numvertices * 12) ARRAY(normal3f, numvertices * 12) ARRAY(texcoordtexture2f, numvertices * 8)
	if (CHANCE(70)) ARRAY(texcoordlightmap2f, numvertices * 8)
	if (CHANCE(50)) ARRAY(lightmapcolor4f, numvertices * 16)
	if (CHANCE(50)) { ARRAY(skeletalindex4ub, numvertices * 4) ARRAY(skeletalweight4ub, numvertices * 4) }
	rndv(mesh->data_vertex3f, numvertices * 3); rndv(mesh->data_normal3f, numvertices * 3);
	mesh->data_element3i = (int *)test_alloc(numtriangles * 12); mesh->data_element3i_indexbuffer = anybuffer(); mesh->data_element3i_bufferoffset = rnd(99);
	mesh->data_element3s = (unsigned short *)test_alloc(numtriangles * 6); mesh->data_element3s_indexbuffer = anybuffer(); mesh->data_element3s_bufferoffset = rnd(99);
	if (CHANCE(30)) mesh->data_lightmapoffsets = (int *)test_alloc(numvertices * 4);
	mesh->isanimated = !world && CHANCE(50);
	m->num_bones = CHANCE(50) ? 1 + rnd(8) : 0;
	if (mesh->isanimated || CHANCE(30)) m->AnimateVertices = test_animate;
	if (CHANCE(90)) m->Draw = test_draw;
	m->wantnormals = CHANCE(50); m->wanttangents = CHANCE(50); m->lit = CHANCE(50); m->radius = rnd(9999); m->lightmapscale = CHANCE(50) ? 1 : rndf();
	m->type = CHANCE(50) ? mod_brushq3 : mod_brushq1;
	m->brush.submodel = CHANCE(30); m->brush.supportwateralpha = CHANCE(50);
	m->brushq3.deluxemapping = CHANCE(50); m->brushq3.deluxemapping_modelspace = CHANCE(50); m->brushq3.lightgridtexture = anytexture(50); anymatrix(&m->brushq3.lightgridworldtotexturematrix);
	if (CHANCE(50))
	{
		m->brushq1.lightmapupdateflags = (unsigned char *)test_alloc(numsurfaces);
		for (i = 0;i < numsurfaces;i++) m->brushq1.lightmapupdateflags[i] = CHANCE(10);
		m->brushq1.num_lightstyles = rnd(5);
		m->brushq1.data_lightstyleinfo = (model_brush_lightstyleinfo_t *)test_alloc(5 * sizeof(model_brush_lightstyleinfo_t));
		for (i = 0;i < m->brushq1.num_lightstyles;i++)
		{
			model_brush_lightstyleinfo_t *s = m->brushq1.data_lightstyleinfo + i;
			s->style = rnd(256); s->value = CHANCE(50) ? 256 : rnd(512); s->numsurfaces = rnd(numsurfaces + 1);
			s->surfacelist = (int *)test_alloc(numsurfaces * 4 + 4);
			for (j = 0;j < s->numsurfaces;j++) s->surfacelist[j] = rnd(numsurfaces);
		}
	}
	return m;
}
static void make_entity(entity_render_t *e, model_t *m, int number)
{
	int i;
	e->model = m;
	anymatrix(&e->matrix); Matrix4x4_Invert_Full(&e->inversematrix, &e->matrix);
	e->alpha = CHANCE(80) ? 1 : rndf(); e->transparent_offset = CHANCE(70) ? 0 : rndf();
	e->entitynumber = CHANCE(20) ? MAX_EDICTS + rnd(3) : number;
	if (CHANCE(50)) { rndv(e->colormap_pantscolor, 3); rndv(e->colormap_shirtcolor, 3); }
	e->skinnum = (int)rnd(6) - 1;
	e->flags = 0;
	if (CHANCE(80)) e->flags |= RENDER_LIGHT; if (CHANCE(20)) e->flags |= RENDER_DYNAMICMODELLIGHT; if (CHANCE(10)) e->flags |= RENDER_CUSTOMIZEDMODELLIGHT; if (CHANCE(10)) e->flags |= RENDER_ADDITIVE;
	if (CHANCE(10)) e->flags |= RENDER_NODEPTHTEST; if (CHANCE(10)) e->flags |= RENDER_VIEWMODEL; if (CHANCE(10)) e->flags |= RENDER_DOUBLESIDED; if (CHANCE(10)) e->flags |= RENDER_NOSELFSHADOW; if (CHANCE(20)) e->flags |= RENDER_WORLDOBJECT;
	rndv(e->glowmod, 3);
	for (i = 0;i < 4;i++) e->framegroupblend[i].frame = CHANCE(50) ? 0 : rnd(30);
	e->shadertime = CHANCE(70) ? 0 : rnd(3000) * 0.01;
	for (i = 0;i < MAX_FRAMEBLENDS;i++) { e->frameblend[i].subframe = rnd(9); e->frameblend[i].lerp = rndf(); }
	if (CHANCE(40)) { e->skeleton = (skeleton_t *)test_alloc(sizeof(skeleton_t)); if (CHANCE(70)) e->skeleton->relativetransforms = (matrix4x4_t *)test_alloc(8 * sizeof(matrix4x4_t)); }
	rndv(e->render_fullbright, 12 * 3);
	if (CHANCE(30)) memset(e->render_modellight_diffuse, 0, 12);
	if (CHANCE(30)) { memset(e->render_modellight_specular, 0, 12); memset(e->render_lightmap_specular, 0, 12); }
	e->render_modellight_forced = CHANCE(10); e->render_rtlight_disabled = CHANCE(20); e->render_lightgrid = CHANCE(20);
	rndv(e->userwavefunc_param, 4);
}
/// The programs are linked again when they are next used, with other uniforms, and what the records say is out of date.
/// (r_glsl_restart also clears the records.)
static void relink_programs(void)
{
	int i;
	for (i = 0;i < numprograms;i++) { programs[i].compiled = false; programs[i].program = 0; }
	relinks++;
	r_glsl_permutation = NULL;
	gls.program = 0;
}
static void forget_programs(void)
{
	relinks = 0;
	memset(programs, 0, sizeof(programs));
	numprograms = 0;
	r_glsl_permutation = NULL;
	gls.program = 0;
}
static void random_cvars(int percent)
{
	int i;
	for (i = 0;i < COUNT(test_cvars);i++)
		if (CHANCE(percent))
		{
			float v = test_cvars[i].values[rnd(test_cvars[i].count)];
			test_cvars[i].cvar->value = v; test_cvars[i].cvar->integer = (int)v;
		}
}
static void random_view(void)
{
	int i;
	r_refdef_view_t *view = &r_refdef.view;
	view->colorscale = CHANCE(50) ? 1 : rnd(20) * 0.1f; view->isoverlay = CHANCE(10); view->showdebug = CHANCE(70); view->cullface_back = CHANCE(50) ? GL_FRONT : GL_BACK; view->quality = CHANCE(70) ? 1 : 0.4f;
	rndv(view->origin, 3); rndv(view->forward, 3); rndv(view->viewport.screentodepth, 2); anymatrix(&view->viewport.viewmatrix);
	view->colormask[0] = view->colormask[1] = view->colormask[2] = 1;
	r_refdef.scene.time = CHANCE(80) ? 31 + rnd(100000) * 0.013 : 1e6 + rnd(1000) * 0.5;
	r_refdef.polygonfactor = rndf(); r_refdef.polygonoffset = rndf();
	r_refdef.fog_density = CHANCE(30) ? 0 : rnd(100) * 0.013f; r_refdef.fog_red = rndf(); r_refdef.fog_green = rndf(); r_refdef.fog_blue = rndf(); r_refdef.fog_alpha = rndf();
	r_refdef.fog_start = rndf(); r_refdef.fog_end = CHANCE(80) ? 16384 : rndf(); r_refdef.fog_height = CHANCE(50) ? 1 << 30 : rndf(); r_refdef.fog_fadedepth = CHANCE(50) ? 128 : rndf();
	strcpy(r_refdef.fog_height_texturename, CHANCE(70) ? "" : "fog/height");
	r_refdef.scene.rtlightstylevalue[0] = rndf(); r_refdef.scene.lightmapintensity = 1;
	for (i = 0;i < 256;i++) r_refdef.scene.lightstylevalue[i] = CHANCE(70) ? 256 : rnd(512);
	cl.csqc_vidvars.drawworld = CHANCE(80); cls.protocol = CHANCE(50) ? PROTOCOL_QUAKEWORLD : PROTOCOL_DARKPLACES7;
	cl.time = rnd(100000) * 0.013;
	vid.allowalphatocoverage = CHANCE(50); vid.stencil = CHANCE(50); vid.renderpath = CHANCE(85) ? RENDERPATH_GL32 : RENDERPATH_GLES2;
	anymatrix(&r_waterscrollmatrix);
	r_shadow_usingshadowmap2d = CHANCE(50); r_shadow_usingshadowmaportho = CHANCE(30); r_shadow_shadowmapvsdct = CHANCE(50); r_shadow_usingdeferredprepass = CHANCE(25);
	anymatrix(&r_shadow_shadowmapmatrix);
	rndv(r_shadow_modelshadowmap_texturescale, 4); rndv(r_shadow_modelshadowmap_parameters, 4); rndv(r_shadow_lightshadowmap_texturescale, 4); rndv(r_shadow_lightshadowmap_parameters, 4);
	r_shadow_bouncegrid_state.texture = anytexture(60); r_shadow_bouncegrid_state.directional = CHANCE(50); r_shadow_bouncegrid_state.intensity = rndf(); anymatrix(&r_shadow_bouncegrid_state.matrix);
	r_fb.screentexturewidth = 1 + rnd(2000); r_fb.screentextureheight = 1 + rnd(1200);
	r_fb.water.enabled = CHANCE(70); r_fb.water.renderingscene = CHANCE(15); rndv(r_fb.water.screenscale, 2); rndv(r_fb.water.screencenter, 2);
	vid_gammatables_trivial = !CHANCE(5); vid_gammatables_serial = rnd(3);
	for (i = 0;i < COUNT(test_textures);i++)
		if (CHANCE(20)) *test_textures[i] = textures[rnd(COUNT(textures))];
	if (CHANCE(30)) { r_texture_fogheighttexture = anytexture(70); r_shadow_shadowmap2ddepthbuffer = anytexture(50); }
	anymatrix(&gl_viewmatrix); anymatrix(&gl_projectionmatrix); gl_modelmatrixchanged = true;
}

static mleaf_t test_leaf;
static mleaf_t *test_pointinleaf(model_t *m, const vec3_t p) { putf("leaf", p, 3); test_leaf.clusterindex = fbits(p[0]) & 1 ? 0 : -1; return &test_leaf; }
static size_t test_fatpvs(model_t *m, const vec3_t p, vec_t radius, unsigned char **pvs, mempool_t *pool, qbool merge) { putf("fpvs", p, 3); put(TAG("fpvs", 9), merge); return 0; }

static model_t *scene_models[4];
static entity_render_t *scene_entities[6];
static entity_render_t *scene_world;
static rtlight_t *scene_light;
static unsigned char *scene_visible;

static void reset(uint64_t seed, unsigned char *memory, size_t size)
{
	int i;
	scene_seed = seed; rng = seed * 0x9E3779B97F4A7C15ull | 1;
	arena = memory; arena_max = size; arena_used = 64; frame_begin = size / 2; frame_used = 0; frame_mark = 0;
	log_used = 0; queued = 0; nummade = 0;
	memset(&counts, 0, sizeof(counts));
	memset(&rsurface, 0, sizeof(rsurface)); memset(&r_fb, 0, sizeof(r_fb)); memset(&gls, 0, sizeof(gls));
	memset(r_refdef.stats, 0, sizeof(r_refdef.stats)); memset(r_refdef.fogheighttexturename, 0, sizeof(r_refdef.fogheighttexturename));
	r_refdef.fogenabled = false; r_refdef.fog_height_tablesize = 0;
	memset(r_refdef.fogplane, 0, (char *)&r_refdef.fog_fadedepth + 4 - (char *)r_refdef.fogplane);
	r_textureframe = 0; r_maxsurfacelist = 0; r_surfacelist = NULL; r_qwskincache = NULL; r_qwskincache_size = 0; r_texture_gammaramps_serial = 0;
	forget_programs();
	gl_modelmatrixchanged = true;
	for (i = 0;i < COUNT(textures);i++) { textures[i] = (rtexture_t *)test_alloc(sizeof(rtexture_t)); textures[i]->texnum = i; }
	for (i = 0;i < COUNT(buffers);i++) { buffers[i] = (r_meshbuffer_t *)test_alloc(sizeof(r_meshbuffer_t)); buffers[i]->bufferobject = i + 1; }
	for (i = 0;i < COUNT(skinframes);i++) { skinframes[i] = (skinframe_t *)test_alloc(sizeof(skinframe_t)); make_skinframe(skinframes[i]); }
	for (i = 0;i < 3;i++) qwskins[i] = CHANCE(30) ? NULL : skinframes[rnd(COUNT(skinframes))];
	for (i = 0;i < COUNT(test_textures);i++) *test_textures[i] = textures[i % COUNT(textures)];
	r_texture_gammaramps = NULL;
	r_fb.water.maxwaterplanes = CHANCE(80) ? MAX_WATERPLANES : 1;
	for (i = 0;i < MAX_WATERPLANES;i++)
	{
		r_rendertarget_t *rt = (r_rendertarget_t *)test_alloc(sizeof(r_rendertarget_t));
		rt->colortexture[0] = textures[rnd(COUNT(textures))];
		if (CHANCE(70)) r_fb.water.waterplanes[i].rt_refraction = rt; if (CHANCE(70)) r_fb.water.waterplanes[i].rt_reflection = rt; if (CHANCE(70)) r_fb.water.waterplanes[i].rt_camera = rt;
	}
	cl.maxclients = 4;
	cl.scores = (scoreboard_t *)test_alloc(4 * sizeof(scoreboard_t));
	for (i = 0;i < 4;i++) cl.scores[i].qw_skin[0] = CHANCE(30) ? 0 : 'a' + rnd(5);
	scene_light = (rtlight_t *)test_alloc(sizeof(rtlight_t));
	rndv(scene_light->currentcolor, 3); rndv(scene_light->shadoworigin, 3); scene_light->ambientscale = rndf(); scene_light->diffusescale = rndf(); scene_light->specularscale = rndf();
	anymatrix(&scene_light->matrix_lighttoworld);
	scene_light->currentcubemap = CHANCE(50) ? r_texture_whitecube : textures[rnd(COUNT(textures))];
}
static void make_scene(int worldsurfaces, int worldtextures)
{
	int i;
	scene_models[0] = make_model(true, worldsurfaces, worldtextures);
	if (CHANCE(80)) { scene_models[0]->brush.PointInLeaf = test_pointinleaf; scene_models[0]->brush.FatPVS = test_fatpvs; }
	for (i = 1;i < 4;i++) scene_models[i] = make_model(false, 1 + rnd(12), 1);
	for (i = 1;i < 4;i++) { int n = scene_models[i]->num_surfaces; if (n > 3) scene_models[i] = make_model(false, n, 3); }
	scene_world = (entity_render_t *)test_alloc(sizeof(entity_render_t));
	make_entity(scene_world, scene_models[0], 0);
	for (i = 0;i < COUNT(scene_entities);i++)
	{
		scene_entities[i] = (entity_render_t *)test_alloc(sizeof(entity_render_t));
		make_entity(scene_entities[i], scene_models[1 + rnd(3)], i);
	}
	r_refdef.scene.worldentity = scene_world;
	r_refdef.scene.worldmodel = cl.worldmodel = scene_models[0];
	scene_visible = (unsigned char *)test_alloc(worldsurfaces);
	r_refdef.viewcache.world_surfacevisible = scene_visible;
}
static void draw_transparent(void)
{
	int i, j, list[MESHQUEUE_TRANSPARENT_BATCHSIZE];
	for (i = 0;i < queued;i = j)
	{
		for (j = i;j < queued && j - i < MESHQUEUE_TRANSPARENT_BATCHSIZE && queue[j].ent == queue[i].ent;j++) list[j - i] = queue[j].surface;
		if (ptr(queue[i].ent) != ~0ull) queue[i].callback(queue[i].ent, queue[i].rtlight, j - i, list);
	}
	queued = 0;
}
static void anything(void)
{
	entity_render_t *ent = CHANCE(40) ? scene_world : scene_entities[rnd(COUNT(scene_entities))];
	model_t *m = ent->model;
	msurface_t *surface = m->data_surfaces + rnd(m->num_surfaces);
	const msurface_t *list = surface;
	int i;
	if (CHANCE(5)) relink_programs();
	switch (rnd(12))
	{
	default:
		put(TAG("DRAW", 0), ptr(ent));
		{
			qbool sky = CHANCE(20), depthonly = CHANCE(20), prepass = !depthonly && CHANCE(15), ui = CHANCE(15), writedepth = CHANCE(50), debug = CHANCE(3);
			for (i = 0;i < scene_models[0]->num_surfaces;i++) scene_visible[i] = CHANCE(30) ? 0 : CHANCE(40) ? rnd(256) : 0;
			R_DrawModelSurfaces(ent, sky, writedepth, depthonly, debug, prepass, ui);
		}
		break;
	case 0: put(TAG("CACH", 0), R_AnimCache_GetEntity(ent, CHANCE(50), CHANCE(50))); break;
	case 1: put(TAG("CACH", 0), R_AnimCache_GetEntity(ent, true, true)); break;
	case 2: case 3:
		put(TAG("WATR", 0), ptr(surface));
		RSurf_ActiveModelEntity(ent, CHANCE(80), false, false);
		R_Water_AddWaterPlane(surface, 0);
		break;
	case 4:
		put(TAG("LIGH", 0), ptr(surface));
		RSurf_ActiveModelEntity(ent, CHANCE(80), CHANCE(80), CHANCE(20));
		{
			float colors[9];
			rndv(colors, 9);
			rsurface.rtlight = scene_light;
			anymatrix(&rsurface.entitytolight); rndv(rsurface.entitylightorigin, 3);
			rsurface.texture = R_GetCurrentTexture(surface->texture);
			rsurface.uselightmaptexture = CHANCE(50);
			R_SetupShader_Surface(colors, colors + 3, colors + 6, RSURFPASS_RTLIGHT, 1, &list, NULL, CHANCE(20), false);
			RSurf_DrawBatch();
			rsurface.rtlight = NULL;
		}
		break;
	case 5: put(TAG("DEFR", 0), 0); rsurface.rtlight = scene_light; R_SetupShader_DeferredLight(scene_light); snapshot(); rsurface.rtlight = NULL; break;
	case 6:
		put(TAG("CUST", 0), 0);
		{
			matrix4x4_t a, b;
			const surfmesh_t *mesh = &m->surfmesh;
			qbool white = CHANCE(40), wantnormals = CHANCE(60), wanttangents = CHANCE(60), vectors = CHANCE(50);
			anymatrix(&a); Matrix4x4_Invert_Full(&b, &a);
			RSurf_ActiveCustomEntity(&a, &b, scene_entities[0]->flags, rnd(100) * 0.1, white ? 1 : rndf(), white ? 1 : rndf(), white ? 1 : rndf(), white ? 1 : rndf(), mesh->num_vertices, mesh->data_vertex3f, mesh->data_texcoordtexture2f,
				CHANCE(50) ? mesh->data_normal3f : NULL, vectors ? mesh->data_svector3f : NULL, vectors ? mesh->data_tvector3f : NULL, CHANCE(50) ? mesh->data_lightmapcolor4f : NULL, mesh->num_triangles, CHANCE(80) ? mesh->data_element3i : NULL, mesh->data_element3s, wantnormals, wanttangents);
			R_DrawCustomSurface(skinframes[rnd(COUNT(skinframes))], &a, PICK(0, MATERIALFLAG_FULLBRIGHT, MATERIALFLAG_ALPHA | MATERIALFLAG_BLENDED | MATERIALFLAG_VERTEXCOLOR), surface->num_firstvertex, surface->num_vertices, surface->num_firsttriangle, surface->num_triangles, CHANCE(50), false, CHANCE(20));
			// so that an entity of the scene is active again
			RSurf_ActiveModelEntity(ent, false, false, false);
		}
		break;
	case 7: put(TAG("MATR", 0), 0); { matrix4x4_t a; anymatrix(&a); R_EntityMatrix(&a); } break;
	case 8: put(TAG("TRNS", 0), queued); draw_transparent(); break;
	}
	snapshot();
}

/// one random scene; the log and the arena are what can be compared
void TEST_NAME(run)(uint64_t seed, unsigned char *memory, size_t size, uint64_t *log, size_t logsize, test_result_t *result)
{
	int frame, frames, i, n;
	fast = false;
	test_log = log; log_max = logsize;
	reset(seed, memory, size);
	random_cvars(100);
	n = PICK(1, 5, 40, 70, 200);
	make_scene(n, 1 + rnd(min(n, 20)));
	for (frame = 0, frames = 1 + rnd(4);frame < frames;frame++)
	{
		r_textureframe++; frame_used = 0; rsurface.entity = NULL;
		if (frame && CHANCE(60)) random_cvars(10);
		if (!frame || CHANCE(60)) random_view();
		if (CHANCE(10)) forget_programs();
		for (i = 0;i < COUNT(scene_entities);i++)
		{
			entity_render_t *e = scene_entities[i];
			e->animcache_vertex3f = e->animcache_normal3f = e->animcache_svector3f = e->animcache_tvector3f = e->animcache_skeletaltransform3x4 = NULL; e->animcache_skeletaltransform3x4buffer = NULL;
			e->animcache_vertex3f_vertexbuffer = CHANCE(50) ? buffers[1] : NULL; e->animcache_normal3f_bufferoffset = rnd(8); e->animcache_svector3f_vertexbuffer = buffers[2];
		}
		scene_world->animcache_vertex3f = scene_world->animcache_normal3f = scene_world->animcache_svector3f = scene_world->animcache_tvector3f = scene_world->animcache_skeletaltransform3x4 = NULL;
		scene_world->animcache_skeletaltransform3x4buffer = NULL;
		r_fb.water.numwaterplanes = 0;
		R_UpdateVariables();
		R_UpdateFog();
		put(TAG("VARS", 0), r_refdef.scene.rtworld | r_refdef.scene.rtworldshadows << 1 | r_refdef.scene.rtdlight << 2 | r_refdef.scene.rtdlightshadows << 3 | r_gpuskeletal << 4 | r_refdef.fogenabled << 5 | r_refdef.fogplaneviewabove << 6);
		put(TAG("VARS", 1), dbits(r_refdef.farclip)); put(TAG("VARS", 2), dbits(r_refdef.nearclip)); putf("VARa", &r_refdef.scene.ambientintensity, 1); putf("VARl", &r_refdef.scene.lightmapintensity, 1);
		put(TAG("VARS", 3), r_shadow_frontsidecasting.integer);
		for (i = 0;i < 1050;i++) if (i != 5) put(TAG("FOG ", i), fbits(r_refdef.fogplane[i])); // 5 is fogplaneviewabove
		putf("FOGH", &r_refdef.fog_height_tablescale, 2);
		for (i = 0, n = 2 + rnd(12);i < n;i++) anything();
		draw_transparent();
		for (i = 0;i < r_fb.water.numwaterplanes;i++)
		{
			const r_waterstate_waterplane_t *p = &r_fb.water.waterplanes[i];
			putf("wpln", p->plane.normal, 4); put(TAG("wplt", 0), p->plane.type); put(TAG("wplt", 1), p->plane.signbits); put(TAG("wplt", 2), p->materialflags); put(TAG("wplt", 3), p->pvsvalid); put(TAG("wplt", 4), p->camera_entity); putf("wplm", p->mins, 6);
		}
	}
	for (i = 0;i < r_stat_count;i++) put(TAG("stat", i), r_refdef.stats[i]);
	// what differs between the two sides without meaning anything
	for (i = 0;i < nummade;i++)
	{
		model_t *m = made[i].model;
		m->AnimateVertices = NULL; m->Draw = NULL; m->brush.PointInLeaf = NULL; m->brush.FatPVS = NULL;
		for (n = 0;n < made[i].textures;n++)
			if (ptr(m->data_textures[n].update_lastrenderentity) == ~0ull) m->data_textures[n].update_lastrenderentity = NULL;
	}
	counts.words = log_used; counts.used = arena_used;
	*result = counts;
}

/// Frames of a scene like a map of Xonotic: a world of `surfaces` surfaces with `materials` materials, a quarter of it
/// visible, and some players. With `entities` it is only the state per entity.
void TEST_NAME(bench)(int frames, int surfaces, int materials, int what, unsigned char *memory, size_t size, test_result_t *result)
{
	static int prepared;
	int i, j;
	fast = true;
	if (prepared != surfaces * 4 + what)
	{
		prepared = surfaces * 4 + what;
		reset(12345, memory, size);
		for (i = 0;i < COUNT(test_cvars);i++) { test_cvars[i].cvar->value = test_cvars[i].values[0]; test_cvars[i].cvar->integer = (int)test_cvars[i].values[0]; }
		r_glsl_deluxemapping.integer = 1; r_shadow_gloss.integer = 1; r_shadow_glossintensity.value = 1; r_hdr_glowintensity.value = 1; r_wateralpha.value = 1; r_glsl_offsetmapping_steps.integer = 2;
		random_view();
		cls.protocol = PROTOCOL_DARKPLACES7;
		r_fb.water.renderingscene = false; r_fb.water.enabled = false; r_refdef.view.isoverlay = false; r_shadow_usingdeferredprepass = false; r_shadow_usingshadowmaportho = false; vid.allowalphatocoverage = false;
		make_scene(surfaces, materials);
		scene_models[0]->brushq1.lightmapupdateflags = NULL;
		for (i = 0;i < 4;i++)
			for (j = 0;j < scene_models[i]->num_surfaces;j++)
			{
				texture_t *t = scene_models[i]->data_textures + j;
				t->animated = 0;
				t->basematerialflags = (t->basematerialflags & MATERIALFLAG_ALPHATEST) | MATERIALFLAG_WALL;
				t->basealpha = 1;
				t->r_water_waterscroll[0] = 0;
				if (j % 4) t->backgroundshaderpass = NULL;
			}
		for (i = 0;i < 4;i++) { scene_models[i]->submodelsurfaces_start = 0; scene_models[i]->skinscenes = NULL; scene_models[i]->numskins = 1; scene_models[i]->surfmesh.isanimated = false; }
		scene_world->flags = RENDER_LIGHT; scene_world->alpha = 1; scene_world->render_lightgrid = scene_world->render_modellight_forced = false;
		for (i = 0;i < COUNT(scene_entities);i++) { scene_entities[i]->flags = RENDER_LIGHT; scene_entities[i]->alpha = 1; }
		for (i = 0;i < surfaces;i++) scene_visible[i] = (i / 16) % 4 == 0;
	}
	memset(&counts, 0, sizeof(counts));
	for (i = 0;i < frames;i++)
	{
		r_textureframe++; frame_used = 0; queued = 0;
		r_refdef.scene.time += 0.016; cl.time += 0.016;
		r_refdef.view.origin[0] += 0.5f;
		if (what == 0)
		{
			R_DrawModelSurfaces(scene_world, false, false, true, false, false, false);
			R_DrawModelSurfaces(scene_world, false, true, false, false, false, false);
			for (j = 0;j < COUNT(scene_entities);j++) R_DrawModelSurfaces(scene_entities[j], false, true, false, false, false, false);
		}
		else if (what == 1)
			for (j = 0;j < COUNT(scene_entities);j++) RSurf_ActiveModelEntity(scene_entities[j], true, true, false);
		else if (what == 3) // without new matrices
			for (j = 0;j < COUNT(scene_entities);j++) RSurf_ActiveModelEntity(scene_entities[0], true, true, false);
		else
			for (j = 0;j < materials;j++) { rsurface.entity = scene_world; R_GetCurrentTexture(scene_models[0]->data_textures + j); }
	}
	*result = counts;
}
