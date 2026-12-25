// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see mod.rs)

// The harness of tests/shadow_diff.rs, built by shadow.rs: the part before "tests" stands in for the rest of the
// engine, then come the engine's own functions (C_shadow_* original, R_shadow_* calling Rust), then the tests.
// Every test makes a random state, runs both on it and compares all memory they may write and all calls they made.

#include <stdio.h>
#include <stdlib.h>
#include <time.h>

// engine names: r_refdef vid host cl r_fb rsurface r_main_mempool r_texture_whitecube
// engine names: r_cullentities_trace r_cullentities_trace_entityocclusion r_cullentities_trace_samples r_cullentities_trace_tempentitysamples r_cullentities_trace_enlarge r_cullentities_trace_expand r_cullentities_trace_pad r_cullentities_trace_delay r_cullentities_trace_eyejitter
// engine names: r_drawviewmodel r_drawexteriormodel r_novis r_trippy chase_active r_lockvisibility v_flipped collision_extendmovelength developer
// engine names: r_shadows r_shadows_darken r_shadows_throwdistance r_shadows_throwdirection r_shadows_focus r_shadows_shadowmapscale r_shadows_shadowmapbias r_shadows_castfrombmodels
// engine names: CL_TraceLine CL_TracePoint CL_Cache_TraceLineSurfaces R_FreeTexture R_UpdateTexture R_LoadTexture3D R_TimeReport R_FrameData_Store R_AnimCache_GetEntity R_GetCubemap R_SetViewport GL_Scissor
// engine names: RSurf_ActiveModelEntity R_Shadow_RenderMode_ActiveLight R_Shadow_RenderMode_ShadowMap R_Shadow_DrawWorldShadow_ShadowMap R_Shadow_DrawEntityShadow Mod_ShadowMesh_AddMesh Mod_ShadowMesh_Free R_FrameData_SetMark R_FrameData_ReturnToMark FS_LoadFile FS_WriteFile va developer_extra com_token com_token_len Con_Print Con_DPrintf Mem_ExpandableArray_AllocRecord tempmempool
// engine names: R_Shadow_RenderMode_Lighting R_Shadow_RenderMode_VisibleLighting R_Shadow_RenderMode_DrawDeferredLight R_EntityMatrix GL_ColorMask GL_BlendFunc GL_CullFace GL_DepthMask GL_DepthRange GL_PolygonOffset GL_DepthTest GL_DepthFunc GL_BlendEquationSubtract
// engine names: R_Mesh_ResetTextureState R_SetupShader_Generic R_SetupShader_Generic_NoTexture R_CalcSprite_Vertex3f R_Mesh_PrepareVertices_Vertex3f R_Mesh_Draw RSurf_ActiveCustomEntity R_DrawCustomSurface
// engine names: r_queries r_numqueries r_maxqueries polygonelement3i polygonelement3s r_showlighting qglBeginQuery qglEndQuery qglGenQueries qglGenBuffers qglBindBuffer qglBufferData qglGetQueryObjectiv qglBindBufferBase qglGetError GL_PrintError gl_paranoid
// engine names: TaskQueue_Enqueue TaskQueue_Yield TaskQueue_WaitForTaskDone TaskQueue_Setup TaskQueue_Task_CheckTasksDone Con_Printf

// used before they are defined
void Matrix4x4_Scale(matrix4x4_t *out, double rotatescale, double originscale);
float VectorNormalizeLength(vec3_t v);
void AnglesFromVectors(vec3_t angles, const vec3_t forward, const vec3_t up, qbool flippitch);
void AngleVectorsDuke3DFLU(const vec3_t angles, vec3_t forward, vec3_t left, vec3_t up, double maxShearAngle);

r_refdef_t r_refdef;
viddef_t vid;
host_static_t host;
client_state_t cl;
r_framebufferstate_t r_fb;
rsurfacestate_t rsurface;
mempool_t *r_main_mempool;
rtexture_t *r_texture_whitecube;
static memexpandablearray_t r_shadow_worldlightsarray;
cvar_t r_cullentities_trace, r_cullentities_trace_entityocclusion, r_cullentities_trace_samples, r_cullentities_trace_tempentitysamples, r_cullentities_trace_enlarge, r_cullentities_trace_expand, r_cullentities_trace_pad, r_cullentities_trace_delay, r_cullentities_trace_eyejitter;
cvar_t r_drawviewmodel, r_drawexteriormodel, r_novis, r_trippy, chase_active, r_lockvisibility, v_flipped, collision_extendmovelength, developer;
cvar_t r_shadows, r_shadows_darken, r_shadows_throwdistance, r_shadows_throwdirection, r_shadows_focus, r_shadows_shadowmapscale, r_shadows_shadowmapbias, r_shadows_castfrombmodels;

#undef snprintf
#undef vsnprintf
#define dpsnprintf snprintf
#define fatal(...) do { printf(__VA_ARGS__); printf(" (shadow.c:%d)\n", __LINE__); fflush(stdout); abort(); } while (0)

// random numbers of the harness (rand() is the code's own)
static unsigned long long rng;
static unsigned int rnd32(void) { rng = rng * 6364136223846793005ull + 1442695040888963407ull; return (unsigned int)(rng >> 32); }
static int rndi(int n) { return (int)(rnd32() % (unsigned int)n); } // 0..n-1
static double rnd01(void) { return rnd32() / 4294967296.0; }
static float rndf(double a, double b) { return (float)(a + rnd01() * (b - a)); }
static int wild; // use special values
static float special(void)
{
	static const float s[] = {0.0f, -0.0f, 1.0f, -1.0f, INFINITY, -INFINITY, NAN, 1e-40f, -1e-40f, 1e30f, -1e30f, 3e38f, 2147483648.0f, -2147483648.0f, 2147483520.0f, 4294967296.0f, 0.5f, 1e-20f};
	return s[rndi(sizeof(s) / sizeof(s[0]))];
}
static float val(double a, double b) { return wild && rndi(12) == 0 ? special() : rndi(20) == 0 ? (float)(int)(a + rnd01() * (b - a)) : rndf(a, b); }

// what the code under test calls is logged, with all arguments
static unsigned char *logbuf;
static size_t loglen, logcap;
static int quiet; // benchmarks
static void lograw(const void *p, size_t n)
{
	if (quiet) return;
	if (loglen + n + 4 > logcap) { logcap = (loglen + n) * 2 + 65536; logbuf = realloc(logbuf, logcap); }
	memcpy(logbuf + loglen, p, n);
	loglen += n;
	while (loglen & 3) logbuf[loglen++] = 0;
}
static void logi(int i) { lograw(&i, 4); }
static void logv(const float *v) { lograw(v, 12); }

// memory: a bump allocator that starts over for each run, so both sides get the same pointers
#define ARENA (192 << 20)
static unsigned char *arena;
static size_t arenaused;
static void *shadow_alloc(size_t n)
{
	unsigned char *p;
	n = (n + 16 + 63) & ~(size_t)63;
	if (arenaused + n > ARENA) fatal("out of memory");
	p = arena + arenaused;
	memset(p, 0, n);
	*(size_t *)p = n;
	arenaused += n;
	return p + 16;
}
static void shadow_free(void *p) { size_t *h = (size_t *)((unsigned char *)p - 16); memset(p, 0, *h - 16); }
#undef Mem_Alloc
#undef Mem_Free
#define Mem_Alloc(pool, size) shadow_alloc(size)
#define Mem_Free(p) shadow_free(p)
void *R_FrameData_Store(size_t size, void *data) { void *p; if (!size) return NULL; p = shadow_alloc(size); memcpy(p, data, size); return p; }

// traces: the result is a function of the bits of start and end
static texture_t textures[8];
static skinframe_t skinframes[4];
static unsigned int hash(const float *v, unsigned int h) { int i; unsigned int u; for (i = 0;i < 3;i++) { memcpy(&u, v + i, 4); h = (h ^ u) * 16777619u; h ^= h >> 15; } return h; }
static trace_t shadow_trace(const float *start, const float *end)
{
	trace_t t;
	unsigned int h = hash(end, hash(start, 2166136261u));
	int i;
	memset(&t, 0, sizeof(t));
	t.fraction = (h & 3) ? ((h >> 2) & 1023) / 1024.0 : 1.0;
	for (i = 0;i < 3;i++)
		t.endpos[i] = start[i] + t.fraction * ((double)end[i] - start[i]);
	h *= 2654435761u;
	if (h & 0x80000)
		t.plane.normal[(h >> 20) % 3] = (h & 0x800000) ? -1.0f : 1.0f;
	else
	{
		t.plane.normal[0] = 0.36f;
		t.plane.normal[1] = (h & 0x1000000) ? 0.48f : -0.48f;
		t.plane.normal[2] = (h & 0x2000000) ? 0.8f : -0.8f;
	}
	if ((h >> 26) & 7)
		t.hittexture = textures + ((h >> 26) & 7);
	return t;
}
trace_t CL_TraceLine(const vec3_t start, const vec3_t end, int type, prvm_edict_t *passedict, int a, int b, int c, float extend, qbool d, qbool e, int *f, qbool g, qbool h)
{
	logi(1); logv(start); logv(end); logi(type); logi(a); logi(b); logi(c); lograw(&extend, 4); logi(d | e << 1 | (f != NULL) << 2 | g << 3 | h << 4 | (passedict != NULL) << 5);
	return shadow_trace(start, end);
}
trace_t CL_Cache_TraceLineSurfaces(const vec3_t start, const vec3_t end, int type, int a, int b, int c)
{
	logi(2); logv(start); logv(end); logi(type); logi(a); logi(b); logi(c);
	return shadow_trace(start, end);
}
trace_t CL_TracePoint(const vec3_t start, int type, prvm_edict_t *passedict, int a, int b, int c, qbool d, qbool e, int *f, qbool g)
{
	trace_t t;
	unsigned int h = hash(start, 99);
	logi(3); logv(start); logi(type); logi(a); logi(b); logi(c);
	memset(&t, 0, sizeof(t));
	if (h & 1) t.starttexture = textures + ((h >> 1) & 7);
	if (h & 0x100) t.startsupercontents = SUPERCONTENTS_WATER;
	return t;
}
static qbool shadow_lineofsight(model_t *model, const vec3_t start, const vec3_t end, const vec3_t mins, const vec3_t maxs)
{
	logi(4); logv(start); logv(end); logv(mins); logv(maxs);
	return hash(end, hash(start, 5)) % 12 == 0;
}
static int shadow_visibleleafs(model_t *model, const unsigned char *vis, const vec3_t mins, const vec3_t maxs)
{
	logi(5); logv(mins); logv(maxs); logi(vis[0]);
	return hash(maxs, hash(mins, 6)) % 5 ? 2 : 0;
}
static int shadow_leafpvs(model_t *model, const unsigned char *pvs, const vec3_t mins, const vec3_t maxs)
{
	logi(6); logv(mins); logv(maxs); logi(pvs != NULL);
	return hash(maxs, hash(mins, 7)) % 5 ? 4 : 0;
}

// the renderer
static size_t shadow_texelsize(textype_t t) { return t == TEXTYPE_COLORBUFFER32F ? 16 : t == TEXTYPE_COLORBUFFER16F ? 8 : 4; }
static int texturetype;
rtexture_t *R_LoadTexture3D(rtexturepool_t *pool, const char *identifier, int width, int height, int depth, const unsigned char *data, textype_t textype, int flags, int miplevel, const unsigned int *palette)
{
	logi(7); logi(width); logi(height); logi(depth); logi(textype); logi(flags); logi(miplevel);
	lograw(data, width * height * depth * shadow_texelsize(textype));
	texturetype = textype;
	return (rtexture_t *)&texturetype;
}
void R_UpdateTexture(rtexture_t *rt, const unsigned char *data, int x, int y, int z, int width, int height, int depth, int combine)
{
	logi(8); logi(x); logi(y); logi(z); logi(width); logi(height); logi(depth); logi(combine);
	lograw(data, width * height * depth * shadow_texelsize(texturetype));
}
void R_FreeTexture(rtexture_t *rt) { logi(9); }
void R_TimeReport(const char *name) { logi(name[11]); }
qbool R_AnimCache_GetEntity(entity_render_t *ent, qbool n, qbool t) { logi(10); lograw(&ent, 8); return false; }
rtexture_t *R_GetCubemap(const char *name) { logi(11); return NULL; }
void R_SetViewport(const r_viewport_t *v) { logi(12); lograw(v, sizeof(*v)); r_refdef.view.viewport = *v; }
void GL_Scissor(int x, int y, int w, int h) { logi(13); logi(x); logi(y); logi(w); logi(h); }
void RSurf_ActiveModelEntity(const entity_render_t *ent, qbool a, qbool b, qbool c) { logi(14); lograw(&ent, 8); }
void R_Shadow_RenderMode_ActiveLight(const rtlight_t *rtlight) { logi(15); rsurface.rtlight = rtlight; }
int r_shadow_shadowmapside;
static void R_Shadow_RenderMode_ShadowMap(int side, int size, int x, int y) { r_shadow_shadowmapside = side; logi(16); logi(side); logi(size); logi(x); logi(y); }
static void R_Shadow_DrawWorldShadow_ShadowMap(int num, int *list, const unsigned char *trispvs, const unsigned char *sides) { logi(17); if (sides) lograw(sides, num); }
void R_Shadow_RenderMode_Lighting(qbool a, qbool b, qbool c) { logi(23); logi(a | b << 1 | c << 2); }
void R_Shadow_RenderMode_VisibleLighting(qbool a) { logi(24); logi(a); }
void R_Shadow_RenderMode_DrawDeferredLight(qbool a) { logi(25); logi(a); }
// what the lit entity's shader would get
static void logmatrices(void) { lograw(&rsurface.entitytolight, sizeof(matrix4x4_t)); lograw(&rsurface.entitytoattenuationxyz, sizeof(matrix4x4_t)); lograw(&rsurface.entitytoattenuationz, sizeof(matrix4x4_t)); logv(rsurface.entitylightorigin); }

// GL: every call is logged
unsigned int r_queries[MAX_OCCLUSION_QUERIES], r_numqueries, r_maxqueries;
int polygonelement3i[(POLYGONELEMENTS_MAXPOINTS-2)*3];
unsigned short polygonelement3s[(POLYGONELEMENTS_MAXPOINTS-2)*3];
cvar_t r_showlighting, gl_paranoid;
static void logargs(int n, int a, int b, int c, int d) { logi(n); logi(a); logi(b); logi(c); logi(d); }
void R_EntityMatrix(const matrix4x4_t *m) { logi(30); lograw(m, sizeof(*m)); }
void GL_ColorMask(int r, int g, int b, int a) { logargs(31, r, g, b, a); }
void GL_BlendFunc(int a, int b) { logargs(32, a, b, 0, 0); }
void GL_CullFace(int a) { logargs(33, a, 0, 0, 0); }
void GL_DepthMask(int a) { logargs(34, a, 0, 0, 0); }
void GL_DepthRange(float a, float b) { logargs(35, (int)a, (int)b, 0, 0); }
void GL_PolygonOffset(float a, float b) { logargs(36, (int)a, (int)b, 0, 0); }
void GL_DepthTest(int a) { logargs(37, a, 0, 0, 0); }
void GL_DepthFunc(int a) { logargs(38, a, 0, 0, 0); }
void GL_BlendEquationSubtract(qbool a) { logargs(39, a, 0, 0, 0); }
void R_Mesh_ResetTextureState(void) { logi(40); }
void R_SetupShader_Generic(rtexture_t *t, qbool a, qbool b, qbool c) { logargs(41, t != NULL, a, b, c); }
void R_SetupShader_Generic_NoTexture(qbool a, qbool b) { logargs(41, 0, a, b, 0); }
void R_CalcSprite_Vertex3f(float *v, const vec3_t o, const vec3_t l, const vec3_t u, float a, float b, float c, float d) { float s[4] = {a, b, c, d}; logi(42); logv(o); logv(l); logv(u); lograw(s, 16); memset(v, 0, sizeof(float[12])); }
void R_Mesh_PrepareVertices_Vertex3f(int n, const float *v, const r_meshbuffer_t *b, int o) { logi(43); logi(n); logi(o); lograw(v, n * 12); }
void R_Mesh_Draw(int fv, int nv, int ft, int nt, const int *e, const r_meshbuffer_t *eb, int eo, const unsigned short *es, const r_meshbuffer_t *esb, int eso) { logi(44); logargs(fv, nv, ft, nt, 0); }
void RSurf_ActiveCustomEntity(const matrix4x4_t *m, const matrix4x4_t *im, int flags, double t, float r, float g, float b, float a, int nv, const float *v, const float *tc, const float *n, const float *sv, const float *tv, const float *c, int nt, const int *e, const unsigned short *es, qbool x, qbool y)
{
	float color[4] = {r, g, b, a};
	logi(45); logi(flags); lograw(color, 16); logi(nv); lograw(v, nv * 12); lograw(tc, nv * 8); logi(nt); logi(x | y << 1);
}
void R_DrawCustomSurface(skinframe_t *s, const matrix4x4_t *m, int flags, int fv, int nv, int ft, int nt, qbool a, qbool b, qbool c) { logi(46); logargs(flags, fv, nv, ft, nt); logi(a | b << 1 | c << 2); }
static void GLAPIENTRY q_begin(GLenum t, GLuint q) { logargs(47, t, q, 0, 0); }
static void GLAPIENTRY q_end(GLenum t) { logargs(48, t, 0, 0, 0); }
static void GLAPIENTRY q_gen(GLsizei n, GLuint *ids) { int i; logargs(49, n, 0, 0, 0); for (i = 0;i < n;i++) ids[i] = (ids - r_queries) + i + 100; }
static void GLAPIENTRY q_genbuffers(GLsizei n, GLuint *ids) { logargs(50, n, 0, 0, 0); *ids = 77; }
static void GLAPIENTRY q_bind(GLenum t, GLuint b) { logargs(51, t, b, 0, 0); }
static void GLAPIENTRY q_data(GLenum t, GLsizeiptr n, const GLvoid *d, GLenum u) { logargs(52, t, (int)n, d != NULL, u); }
static void GLAPIENTRY q_result(GLuint q, GLenum p, GLint *to) { logargs(53, q, p, (int)(size_t)to, 0); }
static void GLAPIENTRY q_base(GLenum t, GLuint i, GLuint b) { logargs(54, t, i, b, 0); }
void (GLAPIENTRY *qglBeginQuery)(GLenum, GLuint) = q_begin;
void (GLAPIENTRY *qglEndQuery)(GLenum) = q_end;
void (GLAPIENTRY *qglGenQueries)(GLsizei, GLuint *) = q_gen;
void (GLAPIENTRY *qglGenBuffers)(GLsizei, GLuint *) = q_genbuffers;
void (GLAPIENTRY *qglBindBuffer)(GLenum, GLuint) = q_bind;
void (GLAPIENTRY *qglBufferData)(GLenum, GLsizeiptr, const GLvoid *, GLenum) = q_data;
void (GLAPIENTRY *qglGetQueryObjectiv)(GLuint, GLenum, GLint *) = q_result;
void (GLAPIENTRY *qglBindBufferBase)(GLenum, GLuint, GLuint) = q_base;
#undef Mem_Realloc
#define Mem_Realloc(pool, p, size) shadow_realloc(p, size)
static void *shadow_realloc(void *p, size_t n) { void *q = shadow_alloc(n); if (p) { size_t o = *(size_t *)((unsigned char *)p - 16) - 16; memcpy(q, p, o < n ? o : n); shadow_free(p); } return q; }

void Mod_ShadowMesh_AddMesh(shadowmesh_t *mesh, const float *vertex3f, int numtris, const int *element3i) { logi(20); logi(numtris); lograw(element3i, numtris * 12); }
static void shadow_drawshadowmap(int side, entity_render_t *ent, const vec3_t o, const vec3_t d, float r, int n, const int *list, const unsigned char *sides, const vec3_t mins, const vec3_t maxs)
{
	logi(21); logi(side); lograw(&ent, 8); lograw(&list, 8); logi(n); logv(o); if (d) logv(d); logi(sides != NULL); lograw(&r, 4); logv(mins); logv(maxs);
}
static int lightinfo_leafs[8], lightinfo_numleafs, lightinfo_surfaces[256], lightinfo_numsurfaces;
static void shadow_getlightinfo(entity_render_t *ent, vec3_t o, float r, vec3_t mins, vec3_t maxs, int *leaflist, unsigned char *leafpvs, int *numleafs, int *surfacelist, unsigned char *surfacepvs, int *numsurfaces, unsigned char *shadowtris, unsigned char *lighttris, unsigned char *visiting, int numplanes, const mplane_t *planes, qbool noocclusion)
{
	logi(22); logv(o); logv(mins); logv(maxs); logi(numplanes); logi(noocclusion);
	mins[0] += 8; maxs[1] -= 8;
	leafpvs[0] = lightinfo_leafs[0]; memcpy(shadowtris, lightinfo_leafs, 13); memcpy(lighttris, lightinfo_leafs + 4, 13);
	*numleafs = lightinfo_numleafs;
	memcpy(leaflist, lightinfo_leafs, sizeof(lightinfo_leafs));
	*numsurfaces = lightinfo_numsurfaces;
	memcpy(surfacelist, lightinfo_surfaces, sizeof(lightinfo_surfaces));
}
static int logtext(const char *f, va_list ap) { char b[2048]; vsnprintf(b, sizeof(b), f, ap); logi(60); lograw(b, strlen(b) + 1); return 0; }
int Con_Printf(const char *f, ...) { va_list ap; va_start(ap, f); logtext(f, ap); va_end(ap); return 0; }
void Con_DPrintf(const char *f, ...) { va_list ap; va_start(ap, f); logtext(f, ap); va_end(ap); }
void Con_Print(const char *s) { Con_Printf("%s", s); }

char *va(char *buf, size_t size, const char *f, ...) { va_list ap; va_start(ap, f); vsnprintf(buf, size, f, ap); va_end(ap); return buf; }

// files, world lights
mempool_t *tempmempool;
cvar_t developer_extra;
char com_token[MAX_INPUTLINE];
unsigned com_token_len;
void R_FrameData_SetMark(void) { logi(61); }
void R_FrameData_ReturnToMark(void) { logi(62); }
void Mod_ShadowMesh_Free(shadowmesh_t *mesh) { logi(63); lograw(&mesh, 8); }
static void shadow_compileshadowmap(entity_render_t *ent, vec3_t o, vec3_t d, float r, int n, const int *list);
static const char *filetext; // of the one file there is
unsigned char *FS_LoadFile(const char *path, mempool_t *pool, qbool quiet_, fs_offset_t *size)
{
	size_t n;
	unsigned char *p;
	logi(64); lograw(path, strlen(path) + 1);
	if (!filetext) return NULL;
	n = strlen(filetext) + 1;
	p = shadow_alloc(n);
	memcpy(p, filetext, n);
	return p;
}
qbool FS_WriteFile(const char *name, const void *data, fs_offset_t n) { logi(65); lograw(name, strlen(name) + 1); logi((int)n); lograw(data, n); return true; }
void *Mem_ExpandableArray_AllocRecord(memexpandablearray_t *l) { logi(66); return shadow_alloc(l->recordsize); }
#undef dp_strlcpy
#define dp_strlcpy(dst, src, size) shadow_strlcpy(dst, src, size)
static size_t shadow_strlcpy(char *d, const char *s, size_t size) { size_t n = strlen(s), c = n < size ? n : size - 1; memcpy(d, s, c); d[c] = 0; if (n >= size) { logi(67); lograw(d, c); } return c; }

// the task queue: one thread, that takes the tasks in random order
static taskqueue_task_t *queue[65536];
static int queued, shuffle;
static unsigned int queuerng;
void TaskQueue_Enqueue(int n, taskqueue_task_t *t) { int i; if (queued + n > 65536) fatal("queue"); for (i = 0;i < n;i++) queue[queued++] = t + i; }
void TaskQueue_Yield(taskqueue_task_t *t) { TaskQueue_Enqueue(1, t); }
void TaskQueue_Setup(taskqueue_task_t *t, taskqueue_task_t *preceding, void (*func)(taskqueue_task_t *), size_t i0, size_t i1, void *p0, void *p1)
{
	memset(t, 0, sizeof(*t));
	t->preceding = preceding; t->func = func; t->i[0] = i0; t->i[1] = i1; t->p[0] = p0; t->p[1] = p1;
}
void TaskQueue_Task_CheckTasksDone(taskqueue_task_t *t)
{
	size_t i;
	taskqueue_task_t *tasks = t->p[0];
	for (i = 0;i < t->i[0];i++)
		if (!tasks[i].done) { TaskQueue_Yield(t); return; }
	t->done = 1;
}
void TaskQueue_WaitForTaskDone(taskqueue_task_t *t)
{
	while (!t->done)
	{
		int i = 0;
		taskqueue_task_t *q;
		if (!queued) fatal("queue is empty");
		if (shuffle) { queuerng = queuerng * 1664525u + 1013904223u; i = (queuerng >> 8) % queued; }
		q = queue[i];
		if (shuffle) queue[i] = queue[--queued]; else { memmove(queue, queue + 1, --queued * sizeof(*queue)); }
		if (q->preceding && !q->preceding->done) queue[queued++] = q; else q->func(q);
	}
}
static void initarena(void) { if (!arena) arena = malloc(ARENA); }

// ---- tests ----

#define cvarset(c, v) ((c).value = (float)(v), (c).integer = (int)(c).value)

// memory both sides may write: compared, and put back in between
typedef struct region_s { const char *name; void *p; size_t n; unsigned char *before, *after; size_t cap; } region_t;
static region_t regions[64];
static int numregions;
static void region(const char *name, void *p, size_t n)
{
	region_t *r = regions + numregions++;
	r->name = name; r->p = p; r->n = n;
	if (r->cap < n) { r->cap = n; r->before = realloc(r->before, n); r->after = realloc(r->after, n); }
}
#define REGION(x) region(#x, &(x), sizeof(x))

static long long covered[96]; // how often the interesting cases came up, see shadow_covered
long long C_shadow_covered(int i) { return covered[i]; }

/// equal, or both NaN when seen as floats
static size_t differs(const void *a, const void *b, size_t n)
{
	size_t i;
	const unsigned char *x = a, *y = b;
	if (!memcmp(a, b, n)) return 0;
	for (i = 0;i < n;i += 4)
	{
		unsigned int u = 0, v = 0;
		size_t m = n - i < 4 ? n - i : 4;
		memcpy(&u, x + i, m); memcpy(&v, y + i, m);
		if (u != v && !((u & 0x7fffffff) > 0x7f800000 && (v & 0x7fffffff) > 0x7f800000)) return i + 1;
	}
	return 0;
}

static unsigned char *log1, *arena1;
static size_t loglen1, logcap1, arenaused1, arenacap1;
static void compare_run(const char *what, unsigned long long seed, void (*c)(void), void (*r)(void), void (*after)(void))
{
	int i, side, rand1 = 0;
	size_t d, arenastart = arenaused;
	unsigned int q = queuerng;
	if (arenacap1 < arenastart) { arenacap1 = arenastart * 2; arena1 = realloc(arena1, arenacap1); }
	{
		static unsigned char *keep; static size_t keepcap;
		if (keepcap < arenastart) { keepcap = arenastart * 2; keep = realloc(keep, keepcap); }
		memcpy(keep, arena, arenastart);
		for (i = 0;i < numregions;i++) memcpy(regions[i].before, regions[i].p, regions[i].n);
		for (side = 0;side < 2;side++)
		{
			if (side)
			{
				for (i = 0;i < numregions;i++) memcpy(regions[i].p, regions[i].before, regions[i].n);
				memcpy(arena, keep, arenastart);
				arenaused = arenastart;
				queuerng = q;
			}
			loglen = 0;
			queued = 0;
			srand((unsigned int)seed);
			(side ? r : c)();
			if (after) after();
			if (!side)
			{
				rand1 = rand();
				for (i = 0;i < numregions;i++) memcpy(regions[i].after, regions[i].p, regions[i].n);
				if (logcap1 < loglen) { logcap1 = logcap; log1 = realloc(log1, logcap1); }
				memcpy(log1, logbuf, loglen);
				loglen1 = loglen;
				arenaused1 = arenaused;
				if (arenacap1 < arenaused) { arenacap1 = arenaused * 2; arena1 = realloc(arena1, arenacap1); }
				memcpy(arena1, arena, arenaused);
			}
		}
	}
	d = differs(log1, logbuf, loglen1 < loglen ? loglen1 : loglen);
	if (d) fatal("%s seed %llu: the calls differ from byte %zu of %zu", what, seed, d - 1, loglen1);
	if (loglen1 != loglen) fatal("%s seed %llu: %zu and %zu bytes of calls", what, seed, loglen1, loglen);
	if (rand1 != rand()) fatal("%s seed %llu: rand() was not called equally often", what, seed);
	for (i = 0;i < numregions;i++)
		if ((d = differs(regions[i].after, regions[i].p, regions[i].n)))
			fatal("%s seed %llu: %s differs at %zu: %08x %08x", what, seed, regions[i].name, d - 1, *(int *)(regions[i].after + ((d - 1) & ~3)), *(int *)((unsigned char *)regions[i].p + ((d - 1) & ~3)));
	if (arenaused1 != arenaused) fatal("%s seed %llu: allocations differ", what, seed);
	if ((d = differs(arena1, arena, arenaused))) fatal("%s seed %llu: allocated memory differs at %zu", what, seed, d - 1);
}

// ---- random scenes ----

#define NUMENTS 200
#define NUMLIGHTS 24
#define NUMDLIGHTS 8
static entity_render_t ents[NUMENTS], *entlist[NUMENTS];
static model_t models[8], world;
static unsigned char entvisible[NUMENTS], worldleafs[256], pvs[64];
static msurface_t surfaces[256];
static dlight_t lights[NUMLIGHTS];
static unsigned char lightflags[NUMLIGHTS];
static memexpandablearray_array_t lightarray;
static rtlight_t dlights[NUMDLIGHTS];
static rtlight_t *scenelights[NUMLIGHTS + NUMDLIGHTS];
static mod_alloclightmap_row_t rows[8192 + 1];
static int shadowelementsbuf[65536 * 3];
static unsigned char shadowsidesbuf[65536];
static int shadowsideslistbuf[65536];

static void shadow_drawlight(entity_render_t *ent, int n, const int *list, const unsigned char *trispvs) { logi(26); lograw(&ent, 8); lograw(&list, 8); lograw(&trispvs, 8); logi(n); logmatrices(); }

static void rndaxis(vec3_t f, vec3_t l, vec3_t u)
{
	vec3_t angles;
	VectorSet(angles, rndf(-180, 180), rndf(-180, 180), rndi(3) ? 0 : rndf(-180, 180));
	if (rndi(5) == 0) { angles[0] = 90 * rndi(4); angles[1] = 90 * rndi(4); angles[2] = 0; }
	AngleVectorsFLU(angles, f, l, u);
	if (rndi(6) == 0) VectorNegate(l, l); // reflected
}
static void rndview(void)
{
	r_refdef_view_t *v = &r_refdef.view;
	vec3_t f, l, u, o;
	float plane[4];
	memset(v, 0, sizeof(*v));
	rndaxis(f, l, u);
	VectorSet(o, val(-1000, 1000), val(-1000, 1000), val(-500, 500));
	Matrix4x4_FromVectors(&v->matrix, f, l, u, o);
	VectorCopy(o, v->origin); VectorCopy(f, v->forward); VectorCopy(l, v->left); VectorNegate(l, v->right); VectorCopy(u, v->up);
	v->useperspective = rndi(5) != 0;
	v->usevieworiginculling = rndi(8) != 0;
	v->useclipplane = rndi(4) == 0;
	v->frustum_x = val(0.3, 2);
	v->frustum_y = val(0.3, 2);
	v->ortho_x = val(50, 2000);
	v->ortho_y = val(50, 2000);
	VectorSet(v->clipplane.normal, rndf(-1, 1), rndf(-1, 1), rndf(-1, 1));
	VectorNormalize(v->clipplane.normal);
	v->clipplane.dist = rndf(-500, 500);
	PlaneClassify(&v->clipplane);
	r_refdef.nearclip = rndi(4) ? 1 : rndf(0.1, 20);
	r_refdef.farclip = rndf(2000, 20000);
	VectorCopy(v->clipplane.normal, plane);
	plane[3] = -v->clipplane.dist;
	cvarset(v_flipped, rndi(8) == 0);
	(v->useperspective ? R_Viewport_InitPerspective : R_Viewport_InitOrtho3D)(&v->viewport, &v->matrix, rndi(3) ? 0 : rndi(300), rndi(3) ? 0 : rndi(300), rndi(20) ? 1 + rndi(1920) : 0, 1 + rndi(1080), v->useperspective ? v->frustum_x : v->ortho_x, v->useperspective ? v->frustum_y : v->ortho_y, r_refdef.nearclip, r_refdef.farclip, v->useclipplane && rndi(2) ? plane : NULL);
}
static void rndbox(float *mins, float *maxs, double spread, double size)
{
	int i;
	// around where the view looks, so that not everything is culled
	double d = rnd01() * spread;
	for (i = 0;i < 3;i++)
	{
		float c = r_refdef.view.origin[i] + r_refdef.view.forward[i] * d + rndf(-spread, spread) * 0.5;
		float s = rndf(0, size);
		mins[i] = wild && rndi(20) == 0 ? special() : c - s;
		maxs[i] = wild && rndi(20) == 0 ? special() : c + (rndi(20) ? s : 0);
	}
}
static void rndrtlight(rtlight_t *r)
{
	matrix4x4_t m;
	vec3_t mins, maxs, f, l, u;
	int i;
	memset(r, 0, sizeof(*r));
	rndbox(mins, maxs, 1000, 10);
	r->radius = rndi(30) ? val(20, 800) : 0;
	rndaxis(f, l, u);
	Matrix4x4_FromVectors(&m, f, l, u, mins);
	Matrix4x4_ConcatScale(&m, r->radius);
	r->matrix_lighttoworld = m;
	Matrix4x4_Invert_Full(&r->matrix_worldtolight, &m);
	for (i = 0;i < 3;i++)
	{
		r->color[i] = rndi(8) ? val(0, 2) : 0;
		r->shadoworigin[i] = mins[i];
		r->cullmins[i] = mins[i] - r->radius;
		r->cullmaxs[i] = mins[i] + r->radius;
	}
	if (rndi(20) == 0) VectorClear(r->color);
	r->style = rndi(3) ? 0 : rndi(300) - 10;
	r->shadow = rndi(5) != 0;
	r->ambientscale = rndi(3) ? 0 : rndf(0, 1);
	r->diffusescale = rndi(10) != 0;
	r->specularscale = rndi(3) != 0;
	r->isstatic = rndi(2);
	r->trace_timer = rndi(3) == 0 ? 0 : host.realtime - rndf(-0.1, 2);
	r->draw = rndi(8) != 0;
	r->castshadows = rndi(8) != 0;
	r->cached_numshadowentities_noselfshadow = rndi(4) == 0;
	VectorCopy(r->cullmins, r->cached_cullmins);
	VectorCopy(r->cullmaxs, r->cached_cullmaxs);
}
static void begin(unsigned long long seed, int w)
{
	int i, j;
	static const int flagbits[] = {RENDER_VIEWMODEL, RENDER_EXTERIORMODEL, RENDER_WORLDOBJECT, RENDER_NODEPTHTEST, RENDER_NOSELFSHADOW};
	rng = seed * 0x9E3779B97F4A7C15ull;
	rnd32(); rnd32();
	wild = w;
	initarena();
	arenaused = 0;
	numregions = 0;
	shuffle = rndi(2);
	queuerng = rnd32();
	texturetype = 0;
	host.realtime = 100 + rnd01() * 100000;
	cvarset(r_trippy, rndi(25) == 0);
	r_refdef.scene.lightmapintensity = 1;
	r_refdef.envmap = rndi(10) == 0;
	r_fb.water.hideplayer = rndi(10) == 0;
	r_fb.water.renderingscene = rndi(10) == 0;
	cvarset(chase_active, rndi(4) == 0);
	cvarset(r_drawviewmodel, rndi(5) != 0);
	cvarset(r_drawexteriormodel, rndi(5) != 0);
	cvarset(r_novis, rndi(5) == 0);
	cvarset(r_lockvisibility, rndi(30) == 0);
	cvarset(collision_extendmovelength, 16);
	cvarset(r_cullentities_trace, rndi(4) != 0);
	cvarset(r_cullentities_trace_entityocclusion, rndi(2));
	cvarset(r_cullentities_trace_samples, rndi(6) - 1);
	cvarset(r_cullentities_trace_tempentitysamples, rndi(20) - 1);
	cvarset(r_cullentities_trace_enlarge, rndi(3) ? 0 : rndf(0, 0.5));
	cvarset(r_cullentities_trace_expand, rndi(3) ? 0 : rndf(0, 20));
	cvarset(r_cullentities_trace_pad, rndi(3) ? 8 : rndf(0, 20));
	cvarset(r_cullentities_trace_eyejitter, rndi(3) ? 16 : rndf(0, 20));
	cvarset(r_cullentities_trace_delay, rndi(3) ? 1 : 0);
	cvarset(r_shadow_culllights_pvs, rndi(5) != 0);
	cvarset(r_shadow_culllights_trace, rndi(4) != 0);
	cvarset(r_shadow_culllights_trace_samples, rndi(6) - 1);
	cvarset(r_shadow_culllights_trace_tempsamples, rndi(20) - 1);
	cvarset(r_shadow_culllights_trace_enlarge, rndi(3) ? 0 : rndf(0, 0.5));
	cvarset(r_shadow_culllights_trace_expand, 8);
	cvarset(r_shadow_culllights_trace_pad, 8);
	cvarset(r_shadow_culllights_trace_eyejitter, 16);
	cvarset(r_shadow_culllights_trace_delay, rndi(3) ? 1 : 0);
	cvarset(r_shadow_lightintensityscale, rndi(3) ? 1 : rndf(0, 3));
	cvarset(r_shadow_scissor, rndi(8) != 0);
	cvarset(r_shadow_frontsidecasting, rndi(3));
	cvarset(r_shadow_realtime_world_compile, rndi(2));
	cvarset(r_shadow_realtime_world_compileshadow, rndi(2));
	cvarset(r_shadow_shadowmapping_precision, rndi(3) ? 1 : rndf(0, 4));
	cvarset(r_shadow_shadowmapping_minsize, rndi(3) ? 32 : rndi(256));
	cvarset(r_shadow_debuglight, rndi(10) ? -1 : rndi(NUMLIGHTS));
	r_shadow_shadowmode = rndi(20) ? R_SHADOW_SHADOWMODE_SHADOWMAP2D : R_SHADOW_SHADOWMODE_DISABLED;
	r_shadow_usingdeferredprepass = rndi(10) == 0;
	r_shadow_shadowmapborder = rndi(3) ? 5 : 1 + rndi(16);
	r_shadow_shadowmaptexturesize = 256 << rndi(6);
	i = 512 >> rndi(4);
	r_shadow_shadowmapmaxsize = bound(r_shadow_shadowmapborder + 1, i, r_shadow_shadowmaptexturesize / 4);
	rndview();
	for (i = 0;i < 256;i++) r_refdef.scene.rtlightstylevalue[i] = rndi(5) ? rndf(0, 2) : 0;
	r_refdef.scene.rtworld = rndi(2);
	r_refdef.scene.rtworldshadows = rndi(6) != 0;
	r_refdef.scene.rtdlightshadows = rndi(6) != 0;
	r_refdef.viewcache.world_novis = rndi(12) == 0;
	for (i = 0;i < 8;i++)
	{
		memset(models + i, 0, sizeof(models[i]));
		models[i].type = i == 1 ? mod_sprite : i & 2 ? mod_brushq3 : mod_alias;
		models[i].sprite.sprnum_type = rndi(8);
		if (i == 2) models[i].name[0] = '*';
		models[i].DrawShadowMap = i == 5 ? NULL : shadow_drawshadowmap;
		models[i].DrawLight = i == 6 ? NULL : shadow_drawlight;
		models[i].brush.submodel = i == 2;
	}
	memset(&world, 0, sizeof(world));
	if (rndi(8)) world.brush.TraceLineOfSight = shadow_lineofsight;
	if (rndi(8)) world.brush.BoxTouchingVisibleLeafs = shadow_visibleleafs;
	if (rndi(8)) world.brush.BoxTouchingLeafPVS = shadow_leafpvs;
	if (rndi(8)) world.GetLightInfo = shadow_getlightinfo;
	world.data_surfaces = surfaces;
	world.surfmesh.num_triangles = 100;
	VectorSet(world.normalmins, rndf(-3000, 0), rndf(-3000, 0), rndf(-1500, 0));
	VectorSet(world.normalmaxs, rndf(0, 3000), rndf(0, 3000), rndf(0, 1500));
	r_refdef.scene.worldmodel = rndi(15) ? &world : NULL;
	r_refdef.scene.worldentity = ents;
	for (i = 0;i < 256;i++) { worldleafs[i] = rndi(2); rndbox(surfaces[i].mins, surfaces[i].maxs, 600, 100); }
	r_refdef.viewcache.world_leafvisible = worldleafs;
	r_refdef.viewcache.entityvisible = entvisible;
	r_refdef.scene.entities = entlist;
	r_refdef.scene.numentities = rndi(10) ? rndi(NUMENTS + 1) : 0;
	for (i = 0;i < NUMENTS;i++)
	{
		entity_render_t *e = ents + i;
		vec3_t f, l, u, o;
		memset(e, 0, sizeof(*e));
		entlist[i] = e;
		e->model = rndi(9) ? models + rndi(8) : NULL;
		e->flags = (rndi(4) ? RENDER_SHADOW : 0) | (rndi(4) ? RENDER_LIGHT : 0);
		for (j = 0;j < 5;j++) if (rndi(8) == 0) e->flags |= flagbits[j];
		rndbox(e->mins, e->maxs, 1200, 60);
		e->last_trace_visibility = rndi(3) == 0 ? 0 : host.realtime - rndf(-0.1, 2);
		entvisible[i] = rndi(2);
		rndaxis(f, l, u);
		VectorSet(o, rndf(-900, 900), rndf(-900, 900), rndf(-900, 900));
		Matrix4x4_FromVectors(&e->matrix, f, l, u, o);
		if (rndi(3) == 0) Matrix4x4_ConcatScale(&e->matrix, rndf(0.3, 3));
		Matrix4x4_Invert_Full(&e->inversematrix, &e->matrix);
	}
	for (i = 0;i < NUMLIGHTS;i++)
	{
		memset(lights + i, 0, sizeof(lights[i]));
		rndrtlight(&lights[i].rtlight);
		lights[i].flags = rndi(4);
		lightflags[i] = rndi(6) != 0;
	}
	// some entities are where a light is, or nearly
	for (i = 0;i < NUMENTS;i += 1 + rndi(20))
	{
		const float *o = lights[rndi(NUMLIGHTS)].rtlight.shadoworigin;
		for (j = 0;j < 3;j++)
		{
			ents[i].matrix.m[j][3] = o[j] + (rndi(2) ? rndf(-0.4, 0.4) : 0);
			ents[i].mins[j] = o[j] - 20;
			ents[i].maxs[j] = o[j] + 20;
		}
	}
	lightarray.data = (unsigned char *)lights;
	lightarray.allocflags = lightflags;
	lightarray.numflaggedrecords = NUMLIGHTS;
	r_shadow_worldlightsarray.recordsize = sizeof(dlight_t);
	r_shadow_worldlightsarray.numrecordsperarray = NUMLIGHTS;
	r_shadow_worldlightsarray.numarrays = rndi(12) != 0;
	r_shadow_worldlightsarray.maxarrays = 1;
	r_shadow_worldlightsarray.arrays = &lightarray;
	r_refdef.scene.numlights = rndi(NUMDLIGHTS + 1);
	for (i = 0;i < NUMDLIGHTS;i++) { rndrtlight(dlights + i); r_refdef.scene.lights[i] = dlights + i; }
	r_shadow_scenelightlist = scenelights;
	r_shadow_scenenumlights = 0;
	for (i = 0;i < NUMLIGHTS;i++) if (rndi(3)) scenelights[r_shadow_scenenumlights++] = &lights[i].rtlight;
	for (i = 0;i < NUMDLIGHTS;i++) if (rndi(3)) scenelights[r_shadow_scenenumlights++] = dlights + i;
	for (i = 0;i < 8;i++)
	{
		texture_t *t = textures + i;
		int k;
		memset(t, 0, sizeof(*t));
		t->currentskinframe = rndi(4) ? skinframes + (i & 3) : NULL;
		for (k = 0;k < 4;k++) { skinframes[i & 3].avgcolor[k] = rndf(0, 1.2); t->refractcolor4f[k] = rndf(0, 1.2); }
		t->currentalpha = rndi(2) ? 1 : rndf(0, 1);
		t->currentmaterialflags = MATERIALFLAG_WALL | (rndi(3) ? 0 : MATERIALFLAG_ALPHA) | (rndi(4) ? 0 : MATERIALFLAG_ALPHATEST) | (rndi(3) ? 0 : MATERIALFLAG_WATERSHADER) | (rndi(3) ? 0 : MATERIALFLAG_REFRACTION);
		t->reflectmin = rndf(0, 0.5); t->reflectmax = rndf(0.5, 1);
		t->refractive_index = rndf(1, 2);
	}
	C_shadow_R_View_SetFrustum(NULL);
	REGION(r_refdef.view);
	REGION(r_refdef.stats);
	REGION(ents);
	REGION(entvisible);
	REGION(lights);
	REGION(dlights);
}

static void nothing(void) {}

// ---- view.rs, visible.rs ----

static int frustumscissor[4], usescissor, boxscissor[4], boxresult;
static vec3_t boxmins, boxmaxs;
static void c_frustum(void) { C_shadow_R_View_SetFrustum(usescissor ? frustumscissor : NULL); }
static void r_frustum(void) { R_shadow_R_View_SetFrustum(usescissor ? frustumscissor : NULL); }
static void c_scissor(void) { boxresult = C_shadow_R_ScissorForBBox(boxmins, boxmaxs, boxscissor); }
static void r_scissor(void) { boxresult = R_shadow_R_ScissorForBBox(boxmins, boxmaxs, boxscissor); }
void C_shadow_test_view(unsigned long long seed, int w)
{
	int i;
	begin(seed, w);
	REGION(boxscissor);
	REGION(boxresult);
	usescissor = rndi(2);
	frustumscissor[0] = r_refdef.view.viewport.x + rndi(500); frustumscissor[1] = r_refdef.view.viewport.y + rndi(500);
	frustumscissor[2] = rndi(500); frustumscissor[3] = rndi(500);
	compare_run("frustum", seed, c_frustum, r_frustum, NULL);
	covered[0] += usescissor; covered[1] += !r_refdef.view.useperspective; covered[2] += r_refdef.view.numfrustumplanes == 6;
	for (i = 0;i < 20;i++)
	{
		rndbox(boxmins, boxmaxs, 600, 300);
		compare_run("scissor", seed, c_scissor, r_scissor, NULL);
		covered[3] += boxresult;
		covered[4] += !boxresult && memcmp(boxscissor, &r_refdef.view.viewport.x, 8);
	}
}

static void c_entvis(void) { C_shadow_R_View_UpdateEntityVisible(); }
static void r_entvis(void) { R_shadow_R_View_UpdateEntityVisible(); }
void C_shadow_test_visible(unsigned long long seed, int w)
{
	int i;
	begin(seed, w);
	compare_run("entity visible", seed, c_entvis, r_entvis, NULL);
	for (i = 0;i < r_refdef.scene.numentities;i++) covered[5 + (entvisible[i] != 0)]++;
	covered[7] += loglen > 0;
}

// ---- lights ----

static rtlight_t *curlight;
static void clearplanes(rtlight_t *r)
{
	// planes beyond the count mean nothing
	int i;
	for (i = r->cached_numfrustumplanes;i < 5;i++) memset(r->cached_frustumplanes + i, 0, sizeof(mplane_t));
	for (i = 0;i < 5;i++) memset(&r->cached_frustumplanes[i].signbits + 1, 0, 3);
}
static void afterlight(void) { clearplanes(curlight); }
static void R_shadow_R_Shadow_ComputeShadowCasterCullingPlanes(rtlight_t *rtlight) { xrs_shadow_casterplanes(rtlight, &r_refdef.view, r_trippy.integer); }
static int R_shadow_R_Shadow_CullFrustumSides(rtlight_t *rtlight, float size, float border) { return xrs_shadow_frustumsides(rtlight, &r_refdef.view, size, border, r_refdef.nearclip, r_refdef.farclip); }
static void R_shadow_R_Shadow_PrepareLight(rtlight_t *rtlight) { xrs_lightframe_t f; R_shadow_R_Shadow_LightFrame(&f); xrs_shadow_preparelight(&f, rtlight); }
static void R_shadow_R_Shadow_DrawLightShadowMaps(rtlight_t *rtlight) { xrs_lightdraw_t d; R_shadow_R_Shadow_LightDraw(&d); xrs_shadow_drawlightshadowmaps(&d, rtlight); }
static void R_shadow_R_Shadow_DrawLight(rtlight_t *rtlight) { xrs_lightdraw_t d; R_shadow_R_Shadow_LightDraw(&d); xrs_shadow_drawlight(&d, rtlight); }
static void c_planes(void) { C_shadow_R_Shadow_ComputeShadowCasterCullingPlanes(curlight); }
static void r_planes(void) { R_shadow_R_Shadow_ComputeShadowCasterCullingPlanes(curlight); }
static void c_prepare(void) { C_shadow_R_Shadow_PrepareLight(curlight); }
static void r_prepare(void) { R_shadow_R_Shadow_PrepareLight(curlight); }
static void c_draw(void) { C_shadow_R_Shadow_DrawLightShadowMaps(curlight); }
static void r_draw(void) { R_shadow_R_Shadow_DrawLightShadowMaps(curlight); }
static entity_render_t *modelents[90];
static void c_light(void) { C_shadow_R_Shadow_DrawLight(curlight); }
static void r_light(void) { R_shadow_R_Shadow_DrawLight(curlight); }
static void c_entlight(void) { C_shadow_R_Shadow_SetupEntityLight(ents); logmatrices(); }
static void r_entlight(void) { R_shadow_R_Shadow_SetupEntityLight(ents); logmatrices(); }
static void c_pack(void) { C_shadow_shadow_packatlas(); }
static void r_pack(void) { R_shadow_shadow_packatlas(); }
void C_shadow_test_lights(unsigned long long seed, int w)
{
	int i, k, n;
	static unsigned char surfacesides[4096], leafpvs[4096], leafvisit[4096], surfpvs[4096], shadowtris[4096], lighttris[4096];
	static int surfacelist[4096], leaflist[4096];
	begin(seed, w);
	r_shadow_buffer_surfacesides = surfacesides; r_shadow_buffer_leafpvs = leafpvs; r_shadow_buffer_visitingleafpvs = leafvisit; r_shadow_buffer_surfacepvs = surfpvs;
	r_shadow_buffer_shadowtrispvs = shadowtris; r_shadow_buffer_lighttrispvs = lighttris; r_shadow_buffer_surfacelist = surfacelist; r_shadow_buffer_leaflist = leaflist;
	REGION(surfacesides);
	REGION(r_shadow_lightscissor);
	REGION(rsurface);
	memset(&rsurface, 0, sizeof(rsurface));
	world.DrawLight = rndi(12) ? shadow_drawlight : NULL;
	lightinfo_numleafs = rndi(8);
	for (i = 0;i < 8;i++) lightinfo_leafs[i] = rndi(256);
	lightinfo_numsurfaces = rndi(3) ? rndi(257) : rndi(6);
	for (i = 0;i < 256;i++) lightinfo_surfaces[i] = rndi(256);
	cvarset(r_shadow_bouncegrid, rndi(12) ? 1 : 2);
	r_refdef.viewcache.entityvisible = entvisible;
	// (casters always have a model with DrawShadowMap)
	for (i = k = 0;k < 90;i = (i + 1) % NUMENTS) if (ents[i].model && ents[i].model->DrawShadowMap) modelents[k++] = ents + i;
	for (k = 0;k < NUMLIGHTS + NUMDLIGHTS;k++)
	{
		curlight = k < NUMLIGHTS ? &lights[k].rtlight : dlights + k - NUMLIGHTS;
		compare_run("caster planes", seed, c_planes, r_planes, afterlight);
		covered[8] += curlight->cached_numfrustumplanes > 4;
		// compiled lights
		if (r_refdef.scene.worldmodel && rndi(4) == 0)
		{
			curlight->compiled = true;
			curlight->static_numleafs = rndi(8); curlight->static_leaflist = lightinfo_leafs;
			curlight->static_numsurfaces = rndi(257); curlight->static_surfacelist = lightinfo_surfaces;
			curlight->static_shadowmap_casters = rndi(64); curlight->static_shadowmap_receivers = rndi(64);
			curlight->static_leafpvs = pvs;
			curlight->static_shadowtrispvs = curlight->static_lighttrispvs = pvs;
		}
		curlight->castshadows = false;
		compare_run("prepare light", seed, c_prepare, r_prepare, afterlight);
		covered[9] += curlight->draw; covered[10] += curlight->castshadows; covered[11] += curlight->cached_numshadowentities > 0;
		covered[12] += curlight->cached_numlightentities > 0; covered[13] += curlight->shadowmapsidesize > r_shadow_shadowmapborder && curlight->shadowmapsidesize < r_shadow_shadowmapmaxsize;
		curlight->shadowmapatlassidesize = rndi(10) ? (rndi(4) ? curlight->shadowmapsidesize : r_shadow_shadowmapborder + 1 + rndi(500)) : 0;
		// one more entity of each kind, as few lights reach many
		if (rndi(3) == 0)
		{
			curlight->cached_shadowentities_noselfshadow = curlight->cached_lightentities_noselfshadow = modelents + rndi(50);
			curlight->cached_numshadowentities_noselfshadow = rndi(40); curlight->cached_numlightentities_noselfshadow = rndi(3);
		}
		loglen = 0;
		compare_run("draw shadow maps", seed, c_draw, r_draw, afterlight);
		for (i = 0;i + 4 <= (int)loglen;i += 4) if (*(int *)(logbuf + i) == 16) { covered[14]++; break; }
		if (rndi(3) == 0) curlight->draw = true;
		cvarset(r_showlighting, rndi(6) == 0);
		r_refdef.view.showdebug = rndi(4) != 0;
		compare_run("draw light", seed, c_light, r_light, afterlight);
		for (i = 0;i + 4 <= (int)loglen;i += 4) if (*(int *)(logbuf + i) == 26) { covered[31]++; break; }
		if (rsurface.rtlight) compare_run("entity light", seed, c_entlight, r_entlight, NULL);
	}
	// the atlas
	for (i = 0;i < 4;i++)
	{
		memset(rows, 0x55, sizeof(rows));
		r_shadow_shadowmapatlas_state.width = r_shadow_shadowmapatlas_state.height = r_shadow_shadowmaptexturesize;
		r_shadow_shadowmapatlas_state.rows = rows;
		n = rndi(2) ? 0 : 16 << rndi(5);
		r_shadow_shadowmapatlas_modelshadows_size = min(n, r_shadow_shadowmaptexturesize / 2);
		for (k = 0;k < r_shadow_scenenumlights;k++)
		{
			scenelights[k]->castshadows = rndi(8) != 0;
			// a light is never higher than the atlas: the C reads past the rows then
			n = rndi(3) ? rndi(r_shadow_shadowmapmaxsize) : 1 << rndi(10);
			scenelights[k]->shadowmapsidesize = bound(r_shadow_shadowmapborder, n, r_shadow_shadowmaptexturesize / 4);
		}
		if (i == 0) region("rows", rows, r_shadow_shadowmaptexturesize * sizeof(rows[0]));
		if (i == 0) REGION(r_shadow_shadowmapatlas_state);
		if (i == 0) REGION(r_shadow_shadowmapatlas_modelshadows_x);
		if (i == 0) REGION(r_shadow_shadowmapatlas_modelshadows_y);
		compare_run("atlas", seed, c_pack, r_pack, NULL);
		for (k = 0;k < r_shadow_scenenumlights;k++) covered[15 + (scenelights[k]->shadowmapatlassidesize == 0)]++;
	}
}

// ---- the lights of a frame, coronas ----

static int logged(int what) { int i, n = 0; for (i = 0;i + 4 <= (int)loglen;i += 4) n += *(int *)(logbuf + i) == what; return n; }

static void afterscene(void) { int i; for (i = 0;i < NUMLIGHTS;i++) clearplanes(&lights[i].rtlight); for (i = 0;i < NUMDLIGHTS;i++) clearplanes(dlights + i); }
static void c_scene(void) { C_shadow_shadow_scenelights(); }
static void r_scene(void) { R_shadow_shadow_scenelights(); }
static void c_scenedraw(void) { C_shadow_R_Shadow_DrawSceneLights(); }
static void r_scenedraw(void) { R_shadow_R_Shadow_DrawSceneLights(); }
static void c_coronas(void) { C_shadow_R_Shadow_DrawCoronas(); }
static void r_coronas_(void) { R_shadow_R_Shadow_DrawCoronas(); }
void C_shadow_test_scene(unsigned long long seed, int w)
{
	int i, k;
	static unsigned char b[7][4096]; static int l[2][4096];
	begin(seed, w);
	if (!r_refdef.scene.worldmodel) r_refdef.scene.worldmodel = &world;
	r_shadow_buffer_surfacesides = b[0]; r_shadow_buffer_leafpvs = b[1]; r_shadow_buffer_visitingleafpvs = b[2]; r_shadow_buffer_surfacepvs = b[3];
	r_shadow_buffer_shadowtrispvs = b[4]; r_shadow_buffer_lighttrispvs = b[5]; r_shadow_buffer_surfacelist = l[0]; r_shadow_buffer_leaflist = l[1];
	lightinfo_numleafs = 0;
	lightinfo_numsurfaces = rndi(257);
	for (i = 0;i < 256;i++) lightinfo_surfaces[i] = rndi(256);
	cvarset(r_shadow_bouncegrid, 0);
	cvarset(gl_flashblend, rndi(2));
	r_refdef.scene.rtdlight = rndi(3) != 0;
	for (i = 0;i < 256;i++) r_refdef.scene.lightstylevalue[i] = rndi(600);
	r_shadow_scenelightlist = NULL; r_shadow_scenemaxlights = r_shadow_scenenumlights = 0;
	if (rndi(2)) { r_shadow_scenemaxlights = 1 + rndi(20); r_shadow_scenelightlist = shadow_alloc(r_shadow_scenemaxlights * sizeof(rtlight_t *)); }
	memset(&rsurface, 0, sizeof(rsurface));
	world.DrawLight = shadow_drawlight;
	REGION(r_shadow_scenelightlist); REGION(r_shadow_scenemaxlights); REGION(r_shadow_scenenumlights); REGION(r_refdef.scene.numlights); REGION(rsurface); REGION(r_shadow_lightscissor);
	compare_run("scene lights", seed, c_scene, r_scene, afterscene);
	covered[32] += r_shadow_scenenumlights > 1; covered[33] += r_shadow_debuglight.integer >= 0 && r_shadow_scenenumlights; covered[34] += !r_refdef.scene.rtdlight && gl_flashblend.integer && r_refdef.scene.numlights;
	compare_run("draw scene lights", seed, c_scenedraw, r_scenedraw, afterscene);

	// coronas
	vid.renderpath = rndi(2) ? RENDERPATH_GL32 : RENDERPATH_GLES2;
	vid.support.glversion = rndi(3) ? 46 : 33;
	r_fb.water.renderingscene = rndi(20) == 0;
	r_shadow_occlusion_buf = rndi(2) ? 77 : 0;
	r_maxqueries = rndi(3) ? 0 : rndi(30);
	memset(r_queries, 0, sizeof(r_queries));
	for (i = 0;i < (int)r_maxqueries;i++) r_queries[i] = 100 + i;
	cvarset(r_coronas, rndi(10) ? rndf(0, 3) : 0);
	cvarset(r_coronas_occlusionquery, rndi(3) != 0);
	cvarset(r_coronas_occlusionsizescale, rndf(0.05, 1));
	for (i = 0;i < 3;i++) r_refdef.view.colormask[i] = rndi(2);
	for (k = 0;k < NUMLIGHTS + NUMDLIGHTS;k++)
	{
		rtlight_t *r = k < NUMLIGHTS ? &lights[k].rtlight : dlights + k - NUMLIGHTS;
		r->flags = rndi(5) ? 3 : rndi(4);
		r->corona = rndi(5) ? val(0, 2) : 0;
		r->coronasizescale = rndi(3) ? 0.25f : val(0, 1);
		r->corona_visibility = rndi(2) ? 0 : val(0, 1);
		r->corona_queryindex_visiblepixels = rndi(3) ? 0 : rndi(100);
		r->corona_queryindex_allpixels = rndi(3) ? 0 : rndi(100);
		if (rndi(3)) for (i = 0;i < 3;i++) r->currentcolor[i] = val(rndi(4) ? 0 : -1, 1);
		if (rndi(6) == 0) VectorMA(r_refdef.view.origin, 25 + rndi(20), r_refdef.view.forward, r->shadoworigin);
	}
	REGION(r_queries); REGION(r_numqueries); REGION(r_maxqueries); REGION(r_shadow_occlusion_buf);
	compare_run("coronas", seed, c_coronas, r_coronas_, NULL);
	if (seed % 50 == 0)
	{
		static dlight_t crowd[200]; static unsigned char used[200];
		memexpandablearray_array_t old = lightarray;
		for (i = 0;i < 200;i++) { crowd[i] = lights[rndi(NUMLIGHTS)]; used[i] = true; crowd[i].rtlight.corona_visibility = 0; VectorMA(r_refdef.view.origin, 40 + i, r_refdef.view.forward, crowd[i].rtlight.shadoworigin); VectorSet(crowd[i].rtlight.currentcolor, 1, 1, 1); crowd[i].rtlight.corona = 1; crowd[i].rtlight.flags = 3; }
		lightarray.data = (unsigned char *)crowd; lightarray.allocflags = used; lightarray.numflaggedrecords = 200;
		r_shadow_worldlightsarray.numrecordsperarray = 200; r_shadow_worldlightsarray.numarrays = 1;
		cvarset(r_shadow_debuglight, -1);
		REGION(crowd);
		compare_run("many coronas", seed, c_coronas, r_coronas_, NULL);
		lightarray = old;
		covered[46] += logged(46) > 128;
	}
	covered[35] += r_numqueries;
	for (i = 0;i + 4 <= (int)loglen;i += 4) { covered[36] += *(int *)(logbuf + i) == 46; covered[37] += *(int *)(logbuf + i) == 53; covered[38] += *(int *)(logbuf + i) == 39; }
}

// ---- filling in lights, the files they are in ----

static void shadow_compileshadowmap(entity_render_t *ent, vec3_t o, vec3_t d, float r, int n, const int *list) { logi(68); lograw(&ent, 8); logv(o); logi(d != NULL); lograw(&r, 4); logi(n); lograw(list, n * 4); lograw(&r_shadow_compilingrtlight, 8); }
static struct { matrix4x4_t m; vec3_t color; int style, isstatic, shadow, flags; float corona, sizescale, ambient, diffuse, specular; const char *cubemap; } update;
static void c_update(void) { C_shadow_R_RTLight_Update(dlights, update.isstatic, &update.m, update.color, update.style, update.cubemap, update.shadow, update.corona, update.sizescale, update.ambient, update.diffuse, update.specular, update.flags); }
static void r_update(void) { R_shadow_R_RTLight_Update(dlights, update.isstatic, &update.m, update.color, update.style, update.cubemap, update.shadow, update.corona, update.sizescale, update.ambient, update.diffuse, update.specular, update.flags); }
static void c_compile(void) { C_shadow_R_RTLight_Compile(dlights); }
static void r_compile(void) { R_shadow_R_RTLight_Compile(dlights); }
static void c_load(void) { C_shadow_R_Shadow_LoadWorldLights(); }
static void r_load(void) { R_shadow_R_Shadow_LoadWorldLights(); }
static void c_save(void) { C_shadow_R_Shadow_SaveWorldLights(); }
static void r_save(void) { R_shadow_R_Shadow_SaveWorldLights(); }
static void c_loadlights(void) { C_shadow_R_Shadow_LoadLightsFile(); }
static void r_loadlights(void) { R_shadow_R_Shadow_LoadLightsFile(); }
static void c_loadmap(void) { C_shadow_R_Shadow_LoadWorldLightsFromMap_LightArghliteTyrlite(); }
static void r_loadmap(void) { R_shadow_R_Shadow_LoadWorldLightsFromMap_LightArghliteTyrlite(); }
// what was freed has no order that matters
static size_t aftersavestart;
static void aftersave(void) { memset(arena + aftersavestart, 0, arenaused - aftersavestart); arenaused = aftersavestart; }

static char text[1 << 20];
static int textlen;
static void put(const char *f, ...) { va_list ap; va_start(ap, f); textlen += vsnprintf(text + textlen, sizeof(text) - textlen, f, ap); va_end(ap); if (textlen > (int)sizeof(text) - 4096) fatal("text"); }
static void putnumber(void)
{
	static const char *odd[] = {"inf", "-inf", "nan", "0x1p3", "1e39", "1e-42", "-0", "+5", ".5", "7.", "1e", "x", "-", "99999999999", "3,5", "0.1.2"};
	switch (rndi(8))
	{
	case 0: put("%d", rndi(2000) - 1000); break;
	case 1: put("%g", rndf(-1, 1)); break;
	case 2: put("%.9g", rndf(-4000, 4000)); break;
	case 3: if (wild && rndi(4) == 0) { put("%s", odd[rndi(16)]); break; }
	default: put("%f", rndf(rndi(2) ? 0 : -500, 500)); break;
	}
}
static void putend(void) { static const char *ends[] = {"\n", "\n", "\n", "\r\n", "\r", "\n\r"}; put("%s", ends[rndi(6)]); }
static void putname(void)
{
	int i;
	switch (rndi(9))
	{
	case 0: put("\"\""); break;
	case 1: put("cubemaps/%d", rndi(50)); break;
	case 2: put("\""); break;
	case 3: put("\"open"); break;
	case 4: put("open\""); break;
	case 5: put("\""); for (i = rndi(150);i >= 0;i--) put("%c", 'a' + i % 26); put("\""); break;
	default: put("\"cubemaps/%d\"", rndi(50)); break;
	}
}
static void rndtext(int kind)
{
	int i, j, n;
	static const int counts[] = {8, 9, 10, 11, 13, 14, 15, 16, 17, 18, 18, 13, 8};
	static const char *keys[] = {"light", "_light", "delay", "origin", "angle", "angles", "color", "_color", "wait", "classname", "classname", "style", "skin", "pflags", "scale", "fade", "origin  ", "", "  ", "_", "unknown"};
	static const char *classes[] = {"light", "light_fluoro", "light_fluorospark", "light_globe", "light_flame_large_yellow", "light_flame_small_yellow", "light_torch_small_white", "light_torch_small_walltorch", "lightning", "ligh", "worldspawn"};
	textlen = 0; text[0] = 0;
	for (i = rndi(12);i > 0;i--)
	{
		if (kind == 0) // .rtlights
		{
			if (rndi(4) == 0) put("!");
			n = rndi(40) ? counts[rndi(13)] : rndi(20);
			for (j = 0;j < n;j++) { if (j) put(rndi(9) ? " " : "\t "); if (j == 7) put("%d", rndi(20) - 2); else if (j == 8) putname(); else if (j == 17) put(rndi(9) ? "%d" : "0x%x", rndi(4)); else putnumber(); }
			if (i > 1 || rndi(4)) putend();
		}
		else if (kind == 1) // .lights
		{
			n = rndi(20) ? 14 : rndi(16);
			for (j = 0;j < n;j++) { if (j) put(" "); if (j == 13) put("%d", rndi(40) - 2); else if (j == 3 && rndi(4)) put("%f", rndf(0.0001, 0.05)); else putnumber(); }
			if (i > 1 || rndi(4)) putend();
		}
		else
		{
			put("{\n");
			if (rndi(8)) put("\"classname\" \"%s\"\n", classes[rndi(11)]);
			for (n = rndi(9);n > 0;n--)
			{
				const char *k = keys[rndi(21)];
				put("\"%s\" \"", k);
				if (!strcmp(k, "classname")) put("%s", classes[rndi(11)]);
				else if (!strcmp(k, "delay")) put("%d", rndi(8) - 1);
				else if (!strcmp(k, "skin") || !strcmp(k, "pflags")) { if (wild && rndi(5) == 0) putnumber(); else put("%d", rndi(40)); }
				else for (j = strstr(k, "origin") || strstr(k, "angles") || strstr(k, "color") ? 3 : strstr(k, "light") ? rndi(2) * 3 + 1 + (rndi(9) == 0) : rndi(12) != 0;j > 0;j--) { putnumber(); if (j > 1) put(" "); }
				put("\"\n");
			}
			if (rndi(30) == 0) { put("\"origin"); for (j = 300;j > 0;j--) put(" "); put("\" \"1 2 3\"\n"); }
			if (rndi(30)) put("}\n");
			if (rndi(20) == 0) put("// comment\n");
		}
	}
}
void C_shadow_test_files(unsigned long long seed, int w)
{
	int i;
	vec3_t f, l, u, o;
	static unsigned char b[7][4096]; static int li[2][4096];
	static const char *cubemaps[] = {NULL, "", "cubemaps/3", "a/name/that/is/longer/than/the/sixty/four/characters/there/are/in/a/light"};
	begin(seed, w);
	r_shadow_buffer_leafpvs = b[1]; r_shadow_buffer_visitingleafpvs = b[2]; r_shadow_buffer_surfacepvs = b[3];
	r_shadow_buffer_shadowtrispvs = b[4]; r_shadow_buffer_lighttrispvs = b[5]; r_shadow_buffer_surfacelist = li[0]; r_shadow_buffer_leaflist = li[1];
	cvarset(developer_extra, rndi(2));
	cvarset(r_shadow_lightradiusscale, rndi(2) ? 1 : val(0.1, 3));
	cvarset(r_editlights_quakelightsizescale, rndi(2) ? 1 : val(0.1, 3));
	world.type = rndi(2) ? mod_brushq3 : mod_brushq1;
	world.brush.num_leafs = rndi(60);
	world.surfmesh.num_triangles = rndi(100);
	world.CompileShadowMap = rndi(5) ? shadow_compileshadowmap : NULL;
	lightinfo_numleafs = rndi(9);
	lightinfo_numsurfaces = rndi(257);
	for (i = 0;i < 8;i++) lightinfo_leafs[i] = rnd32();
	for (i = 0;i < 256;i++) lightinfo_surfaces[i] = rndi(256);
	snprintf(cl.worldnamenoextension, sizeof(cl.worldnamenoextension), "maps/test");
	cl.worldmodel = rndi(30) ? &world : NULL;

	rndaxis(f, l, u);
	VectorSet(o, val(-1000, 1000), val(-1000, 1000), val(-1000, 1000));
	Matrix4x4_FromVectors(&update.m, f, l, u, o);
	Matrix4x4_ConcatScale(&update.m, val(0, 500));
	for (i = 0;i < 3;i++) update.color[i] = val(0, 2);
	update.style = rndi(20) - 1; update.isstatic = rndi(2); update.shadow = rndi(2); update.flags = rndi(4);
	update.corona = val(0, 1); update.sizescale = val(0, 1); update.ambient = val(0, 1); update.diffuse = val(0, 1); update.specular = val(0, 1);
	update.cubemap = cubemaps[rndi(4)];
	REGION(dlights); REGION(r_shadow_compilingrtlight); REGION(com_token); REGION(com_token_len);
	compare_run("update light", seed, c_update, r_update, NULL);
	compare_run("compile light", seed, c_compile, r_compile, NULL);
	covered[43] += developer_extra.integer && dlights[0].static_numlighttrispvsbytes;
	covered[44] += logged(68) > 0;
	update.cubemap = cubemaps[rndi(4)];
	dlights[0].static_meshchain_shadow_shadowmap = rndi(2) ? (shadowmesh_t *)models : NULL;
	compare_run("update compiled light", seed, c_update, r_update, NULL);

	arenaused = 0;
	rndtext(0);
	filetext = rndi(40) ? text : NULL;
	compare_run("load rtlights", seed, c_load, r_load, NULL);
	covered[39] += logged(66); covered[40] += logged(60);
	arenaused = 0;
	rndtext(1);
	compare_run("load lights", seed, c_loadlights, r_loadlights, NULL);
	covered[45] += logged(66);
	arenaused = 0;
	rndtext(2);
	filetext = rndi(3) ? text : NULL;
	world.brush.entities = rndi(3) ? text : NULL;
	compare_run("load map lights", seed, c_loadmap, r_loadmap, NULL);
	covered[41] += logged(66);

	for (i = 0;i < NUMLIGHTS;i++)
	{
		dlight_t *d = lights + i;
		int full = rndi(3) == 0;
		VectorSet(d->origin, val(-4000, 4000), val(-4000, 4000), val(-4000, 4000));
		if (rndi(2)) VectorSet(d->angles, val(0, 360), val(0, 360), val(0, 360)); else VectorClear(d->angles);
		VectorSet(d->color, val(0, 2), val(0, 2), val(0, 2));
		d->radius = val(0, 1000); d->style = rndi(20) - 1; d->shadow = rndi(3);
		d->corona = rndi(3) ? 0 : val(0, 1);
		d->coronasizescale = full && rndi(2) ? val(0, 1) : 0.25f; d->ambientscale = full && rndi(2) ? val(0, 1) : rndi(2) ? 0 : -0.0f; d->diffusescale = full && rndi(2) ? 0 : 1; d->specularscale = full && rndi(2) ? 0 : 1;
		d->flags = full && rndi(2) ? rndi(4) : LIGHTFLAG_REALTIMEMODE;
		d->cubemapname[0] = 0;
		if (rndi(2)) shadow_strlcpy(d->cubemapname, cubemaps[1 + rndi(3)], sizeof(d->cubemapname));
	}
	if (rndi(20) == 0) memset(lightflags, 0, sizeof(lightflags));
	arenaused = aftersavestart = 0;
	compare_run("save rtlights", seed, c_save, r_save, aftersave);
	covered[42] += logged(65);
	cl.worldmodel = NULL;
}

static mod_alloclightmap_state_t blockstate;
static int blockw, blockh, blockx, blocky, blockok;
static void c_reset(void) { C_shadow_Mod_AllocLightmap_Reset(&blockstate); }
static void r_reset(void) { R_shadow_Mod_AllocLightmap_Reset(&blockstate); }
static void c_block(void) { blockok = C_shadow_Mod_AllocLightmap_Block(&blockstate, blockw, blockh, &blockx, &blocky); }
static void r_block(void) { blockok = R_shadow_Mod_AllocLightmap_Block(&blockstate, blockw, blockh, &blockx, &blocky); }
void C_shadow_test_blocks(unsigned long long seed, int w)
{
	int i, most;
	begin(seed, w);
	numregions = 0;
	REGION(blockstate); REGION(blockx); REGION(blocky); REGION(blockok);
	blockstate.width = 1 + rndi(200); blockstate.height = 2 + rndi(200); blockstate.rows = rows; blockstate.currentY = rndi(100);
	region("rows", rows, sizeof(rows[0]) * (blockstate.height + 1));
	memset(rows, 0x55, sizeof(rows));
	compare_run("atlas reset", seed, c_reset, r_reset, NULL);
	most = 1 + rndi(80);
	for (i = 0;i < 60;i++)
	{
		blockw = rndi(30) ? 1 + rndi(most) : rndi(400);
		// at the full height or more the C reads past the rows
		blockh = 1 + rndi(most); if (blockh >= blockstate.height) blockh = blockstate.height - 1;
		compare_run("atlas block", seed, c_block, r_block, NULL);
		covered[17 + (blockok != 0)]++;
	}
}

// ---- model shadows ----

static void c_model1(void) { C_shadow_r_shadow_nummodelshadows = 0; C_shadow_R_Shadow_PrepareModelShadows(); }
static void r_model1(void) { R_shadow_r_shadow_nummodelshadows = 0; R_shadow_R_Shadow_PrepareModelShadows(); }
static void c_model2(void) { C_shadow_R_Shadow_DrawModelShadowMaps(); }
static void r_model2(void) { R_shadow_R_Shadow_DrawModelShadowMaps(); }
void C_shadow_test_models(unsigned long long seed, int w)
{
	static char dir[64], focus[64];
	begin(seed, w);
	REGION(r_shadow_shadowmapmatrix); REGION(r_shadow_modelshadowmap_parameters); REGION(r_shadow_modelshadowmap_texturescale);
	REGION(r_shadow_shadowmapatlas_modelshadows_x); REGION(r_shadow_shadowmapatlas_modelshadows_y); REGION(r_shadow_shadowmapatlas_modelshadows_size);
	if (rndi(6) == 0) dpsnprintf(dir, sizeof(dir), "%d %d %d", rndi(3) - 1, rndi(3) - 1, rndi(3) - 1);
	else dpsnprintf(dir, sizeof(dir), "%f %f %f", rndf(-1, 1), rndf(-1, 1), rndf(-1, 1));
	if (rndi(6) == 0) dpsnprintf(dir, sizeof(dir), "%.9g %.9g %.9g", r_refdef.view.forward[0], r_refdef.view.forward[1], r_refdef.view.forward[2]);
	if (rndi(2)) memcpy(focus, "0 0 0", 6);
	else dpsnprintf(focus, sizeof(focus), "%f %f %f", rndf(-100, 100), rndf(-100, 100), rndf(-100, 100));
	r_shadows_throwdirection.string = dir;
	r_shadows_focus.string = focus;
	cvarset(r_shadows, rndi(20) != 0);
	cvarset(r_shadows_darken, 0.5);
	cvarset(r_shadows_throwdistance, rndf(10, 1000));
	cvarset(r_shadows_shadowmapscale, rndf(0.1, 1));
	cvarset(r_shadows_shadowmapbias, rndi(2) ? -1 : 0.1);
	cvarset(r_shadows_castfrombmodels, rndi(2));
	cvarset(r_shadow_shadowmapping_bias, 0.03);
	cvarset(r_shadow_shadowmapping_nearclip, 1);
	compare_run("prepare model shadows", seed, c_model1, r_model1, NULL);
	if (C_shadow_r_shadow_nummodelshadows != R_shadow_r_shadow_nummodelshadows || memcmp(C_shadow_r_shadow_modelshadows, R_shadow_r_shadow_modelshadows, C_shadow_r_shadow_nummodelshadows * sizeof(entity_render_t *))) fatal("model shadows seed %llu", seed);
	covered[19] += C_shadow_r_shadow_nummodelshadows;
	if (r_shadow_shadowmapatlas_modelshadows_size)
		compare_run("draw model shadows", seed, c_model2, r_model2, NULL);
}

// ---- sides ----

void C_shadow_test_sides(unsigned long long seed, int w)
{
	int i, j, a, b;
	begin(seed, w);
	for (i = 0;i < 200;i++)
	{
		vec3_t p[3];
		float bias = rndi(4) ? rndf(1, 1.2) : val(0, 2), radius = val(0, 0.5), size = rndf(0.05, 2);
		for (j = 0;j < 9;j++) p[j / 3][j % 3] = j > 2 && rndi(3) ? p[0][j % 3] + rndf(-0.1, 0.1) : val(-size, size);
		if (rndi(8) == 0) p[0][1] = p[0][0];
		if (rndi(8) == 0) p[1][2] = -p[1][1];
		a = C_shadow_R_Shadow_CalcTriangleSideMask(p[0], p[1], p[2], bias);
		b = R_shadow_R_Shadow_CalcTriangleSideMask(p[0], p[1], p[2], bias);
		if (a != b) fatal("triangle sides seed %llu: %x %x", seed, a, b);
		covered[20 + (a != 0 && a != 0x3f)]++;
		a = C_shadow_R_Shadow_CalcSphereSideMask(p[0], radius, bias);
		b = R_shadow_R_Shadow_CalcSphereSideMask(p[0], radius, bias);
		if (a != b) fatal("sphere sides seed %llu: %x %x", seed, a, b);
	}
	for (i = 0;i < NUMLIGHTS;i++)
	{
		float size = 16 << rndi(6), border = 1 + rndi(15);
		a = C_shadow_R_Shadow_CullFrustumSides(&lights[i].rtlight, size, border);
		b = R_shadow_R_Shadow_CullFrustumSides(&lights[i].rtlight, size, border);
		if (a != b) fatal("frustum sides seed %llu: %x %x", seed, a, b);
		covered[22] += a != 0x3f;
	}
}

#define MAXTRIS 4000
static float verts[3 * 3 * MAXTRIS];
static int elems[3 * MAXTRIS], choosefirst, choosenum, chooseresult, choosetotals[6], usetotals, usedir;
static matrix4x4_t choosematrix;
static vec3_t chooseorigin, choosedir, chooselmins, chooselmaxs, choosesmins, choosesmaxs;
static shadowmesh_t choosemesh;
static rtlight_t chooselight;
static void choose(int (*f)(int, int, const float *, const int *, const matrix4x4_t *, const vec3_t, const vec3_t, const vec3_t, const vec3_t, const vec3_t, const vec3_t, int *), void (*list)(int, int, const float *, const int *, int, const int *, const unsigned char *, const int *))
{
	numshadowsides = 0;
	memset(choosetotals, 0, sizeof(choosetotals));
	chooseresult = f(choosefirst, choosenum / 2, verts, elems, &choosematrix, chooseorigin, usedir ? choosedir : NULL, chooselmins, chooselmaxs, choosesmins, choosesmaxs, usetotals ? choosetotals : NULL);
	chooseresult |= f(choosefirst + choosenum / 2, choosenum - choosenum / 2, verts, elems, &choosematrix, chooseorigin, usedir ? choosedir : NULL, chooselmins, chooselmaxs, choosesmins, choosesmaxs, usetotals ? choosetotals : NULL) << 8;
	if (usetotals)
		list(3 * MAXTRIS, MAXTRIS, verts, elems, numshadowsides, choosetotals, shadowsides, shadowsideslist);
}
static void c_choose(void) { choose(C_shadow_R_Shadow_ChooseSidesFromBox, C_shadow_R_Shadow_ShadowMapFromList); }
static void r_choose(void) { choose(R_shadow_R_Shadow_ChooseSidesFromBox, R_shadow_R_Shadow_ShadowMapFromList); }
static void choosesetup(double spread, double size)
{
	int i, j;
	rtlight_t *l = &lights[0].rtlight;
	vec3_t o;
	VectorCopy(l->shadoworigin, chooseorigin);
	choosematrix = l->matrix_worldtolight;
	for (i = 0;i < MAXTRIS;i++)
	{
		for (j = 0;j < 3;j++) o[j] = chooseorigin[j] + rndf(-spread, spread);
		for (j = 0;j < 9;j++) verts[i * 9 + j] = wild && rndi(200) == 0 ? special() : o[j % 3] + rndf(-size, size);
		for (j = 0;j < 3;j++) elems[i * 3 + j] = rndi(12) ? i * 3 + j : rndi(3 * MAXTRIS);
		if (rndi(20) == 0) elems[i * 3 + 1] = elems[i * 3]; // flat
	}
	for (j = 0;j < 3;j++) { chooselmins[j] = chooseorigin[j] - l->radius; chooselmaxs[j] = chooseorigin[j] + l->radius; }
	shadowsides = shadowsidesbuf; shadowsideslist = shadowsideslistbuf; maxshadowsides = 65536;
	shadowelements = shadowelementsbuf; maxshadowtriangles = 65536;
	r_shadow_compilingrtlight = &chooselight;
	chooselight.static_meshchain_shadow_shadowmap = &choosemesh;
	r_shadow_shadowmapmaxsize = max(r_shadow_shadowmapmaxsize, r_shadow_shadowmapborder + 1);
}
void C_shadow_test_choose(unsigned long long seed, int w)
{
	begin(seed, w);
	choosesetup(rndf(50, 900), rndf(1, 100));
	choosefirst = rndi(100);
	choosenum = rndi(4) ? rndi(MAXTRIS - 100) : rndi(9);
	usetotals = rndi(4) != 0;
	usedir = rndi(3) == 0;
	VectorSet(choosedir, rndf(-1, 1), rndf(-1, 1), rndf(-1, 1));
	if (rndi(2)) { VectorCopy(chooselmins, choosesmins); VectorCopy(chooselmaxs, choosesmaxs); choosesmins[0] += 1; choosesmaxs[0] -= 1; }
	else { VectorCopy(chooselmins, choosesmins); VectorCopy(chooselmaxs, choosesmaxs); choosesmins[rndi(3)] -= 1; }
	memset(shadowsidesbuf, 0x55, sizeof(shadowsidesbuf));
	memset(shadowsideslistbuf, 0x55, sizeof(shadowsideslistbuf));
	memset(shadowelementsbuf, 0x55, sizeof(shadowelementsbuf));
	numregions = 0;
	REGION(choosetotals); REGION(chooseresult); REGION(numshadowsides); REGION(choosemesh);
	region("sides", shadowsidesbuf, MAXTRIS + 16);
	region("sides list", shadowsideslistbuf, (MAXTRIS + 16) * 4);
	region("elements", shadowelementsbuf, sizeof(shadowelementsbuf));
	// what is written beyond the count means nothing
	compare_run("choose sides", seed, c_choose, r_choose, nothing);
	covered[23] += numshadowsides; covered[24] += choosenum - numshadowsides; covered[25] += usedir && numshadowsides;
}

// ---- bounce grid ----

static void c_grid(void) { C_shadow_R_Shadow_UpdateBounceGridTexture(); }
static void r_grid(void) { R_shadow_R_Shadow_UpdateBounceGridTexture(); }
static void aftergrid(void)
{
	int i;
	r_shadow_bouncegrid_state_t *s = &r_shadow_bouncegrid_state;
	// the tasks hold function pointers
	if (s->photons_tasks) for (i = 0;i < s->settings.maxphotons;i++) s->photons_tasks[i].func = NULL;
	if (s->slices_tasks) for (i = 0;i < s->resolution[2];i++) s->slices_tasks[i].func = NULL;
	s->cleartex_task.func = s->assignphotons_task.func = s->enqueuephotons_task.func = s->photons_done_task.func = NULL;
	s->enqueue_slices_task.func = s->slices_done_task.func = s->blurpixels_task.func = NULL;
	s->cleartex_task.yieldcount = 0;
	// what the blur leaves in the other buffer is never read
	if (s->highpixels && s->blurpixels[1]) memset(s->blurpixels[s->highpixels_index ^ 1], 0, s->numpixels * sizeof(float[4]));
}
static void gridsetup(int photons, double spacing)
{
	int i;
	memset(&r_shadow_bouncegrid_state, 0, sizeof(r_shadow_bouncegrid_state));
	r_shadow_bouncegrid_state.capable = true;
	r_shadow_bouncegrid_state.allowdirectionalshading = rndi(8) != 0;
	vid.maxtexturesize_3d = 64 << rndi(4);
	cvarset(r_shadow_bouncegrid, 1 + (rndi(5) == 0));
	cvarset(r_shadow_bouncegrid_static, rndi(3) == 0);
	cvarset(r_shadow_bouncegrid_threaded, rndi(3) != 0);
	cvarset(r_shadow_bouncegrid_blur, rndi(2));
	cvarset(r_shadow_bouncegrid_floatcolors, rndi(3));
	cvarset(r_shadow_bouncegrid_lightpathsize, rndi(3) ? 64 : rndf(0, 200));
	cvarset(r_shadow_bouncegrid_static_directionalshading, rndi(2));
	cvarset(r_shadow_bouncegrid_dynamic_directionalshading, rndi(2));
	cvarset(r_shadow_bouncegrid_dynamic_dlightparticlemultiplier, 1);
	cvarset(r_shadow_bouncegrid_dynamic_hitmodels, rndi(2));
	cvarset(r_shadow_bouncegrid_dynamic_culllightpaths, rndi(2));
	cvarset(r_shadow_bouncegrid_includedirectlighting, rndi(2));
	cvarset(r_shadow_bouncegrid_static_lightradiusscale, 5);
	cvarset(r_shadow_bouncegrid_dynamic_lightradiusscale, rndi(2) ? 5 : 1);
	cvarset(r_shadow_bouncegrid_static_maxbounce, rndi(7));
	cvarset(r_shadow_bouncegrid_dynamic_maxbounce, rndi(7));
	cvarset(r_shadow_bouncegrid_particlebounceintensity, rndi(3) ? 1 : 4);
	cvarset(r_shadow_bouncegrid_particleintensity, rndi(3) ? 1 : rndf(0, 2000));
	cvarset(r_shadow_bouncegrid_static_maxphotons, photons);
	cvarset(r_shadow_bouncegrid_dynamic_maxphotons, photons);
	cvarset(r_shadow_bouncegrid_static_quality, rndi(3) ? 1 : 0.01);
	cvarset(r_shadow_bouncegrid_dynamic_quality, rndi(3) ? 1 : 0.01);
	cvarset(r_shadow_bouncegrid_static_spacing, spacing);
	cvarset(r_shadow_bouncegrid_dynamic_spacing, spacing);
	cvarset(r_shadow_bouncegrid_dynamic_x, rndi(8) ? 16 + rndi(48) : 1);
	cvarset(r_shadow_bouncegrid_dynamic_y, 16 + rndi(48));
	cvarset(r_shadow_bouncegrid_dynamic_z, 16 + rndi(16));
	cvarset(r_shadow_bouncegrid_dynamic_updateinterval, 0);
	cvarset(r_shadow_bouncegrid_static_bounceminimumintensity, 0.01);
	cvarset(r_shadow_bouncegrid_dynamic_bounceminimumintensity, 0.05);
	cvarset(r_shadow_bouncegrid_normalizevectors, rndi(4) != 0);
	cvarset(r_shadow_bouncegrid_rng_type, rndi(3));
	cvarset(r_shadow_bouncegrid_rng_seed, rndi(4) ? rndi(1000) : -1);
	cvarset(r_shadow_bouncegrid_subsamples, 1 + rndi(4));
	cvarset(r_shadow_bouncegrid_intensity, 4);
	for (i = 0;i < NUMLIGHTS;i++) if (rndi(2)) lights[i].flags = 3;
	REGION(r_shadow_bouncegrid_state);
	REGION(texturetype);
}
static void clearpixels(void) { memset(r_shadow_bouncegrid_state.highpixels, 0, r_shadow_bouncegrid_state.numpixels * sizeof(float[4])); }
static void c_allslices(void) { int i; clearpixels(); for (i = 1;i < r_shadow_bouncegrid_state.resolution[2] - 1;i++) C_shadow_R_Shadow_BounceGrid_Slice(i); }
// without the sorted paths, as when there are too many
static void r_allslices(void) { int i; clearpixels(); for (i = r_shadow_bouncegrid_state.resolution[2] - 2;i > 0;i--) xrs_bouncegrid_slice(&r_shadow_bouncegrid_state, NULL, i); }
void C_shadow_test_grid(unsigned long long seed, int w)
{
	int frame;
	r_shadow_bouncegrid_state_t *s = &r_shadow_bouncegrid_state;
	begin(seed, 0);
	wild = w;
	gridsetup(rndi(5) ? 50 + rndi(400) : 1, rndf(100, 300));
	for (frame = 0;frame < 3;frame++)
	{
		int i, used = 0;
		compare_run("bounce grid", seed * 4 + frame, c_grid, r_grid, aftergrid);
		covered[26] += s->numphotons > 0;
		if (s->photons) for (i = 0;i < s->numphotons;i++) used += s->photons[i].numpaths;
		covered[27] += used;
		if (s->highpixels) for (i = 0;i < s->numpixels * 4;i++) if (s->highpixels[i]) { covered[28]++; break; }
		if (s->texture && s->settings.staticmode) covered[29]++;
		if (s->pixelbands > 1) covered[30]++;
		if (s->highpixels && s->photons) compare_run("unsorted slices", seed * 4 + frame, c_allslices, r_allslices, NULL);
		host.realtime += rnd01();
		if (rndi(2)) r_refdef.view.origin[0] += rndf(-300, 300);
		if (rndi(4) == 0) cvarset(r_shadow_bouncegrid_blur, !r_shadow_bouncegrid_blur.integer);
	}
}

// ---- benchmarks ----

static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec * 1e-9; }
static void bench(const char *name, int times, void (*c)(void), void (*r)(void), void (*reset)(void))
{
	double best[2] = {1e9, 1e9}, t;
	int i, k, side;
	size_t start = arenaused;
	unsigned int q = queuerng;
	for (i = 0;i < 40;i++)
		for (side = 0;side < 2;side++)
		{
			t = 0;
			for (k = 0;k < times;k++)
			{
				double a;
				queuerng = q; queued = 0;
				arenaused = start;
				if (reset) reset();
				a = now();
				(side ? r : c)();
				t += now() - a;
			}
			if (best[side] > t) best[side] = t;
		}
	printf("%-28s C %9.2f us, Rust %9.2f us, C/Rust %.2f\n", name, best[0] / times * 1e6, best[1] / times * 1e6, best[0] / best[1]);
	fflush(stdout);
}
static float benchtris[1024][9];
static int benchsink;
static void c_tris(void) { int i; for (i = 0;i < 1024;i++) benchsink += C_shadow_R_Shadow_CalcTriangleSideMask(benchtris[i], benchtris[i] + 3, benchtris[i] + 6, 1.01f); }
static void r_tris(void) { int i; for (i = 0;i < 1024;i++) benchsink += R_shadow_R_Shadow_CalcTriangleSideMask(benchtris[i], benchtris[i] + 3, benchtris[i] + 6, 1.01f); }
static void c_fsides(void) { int i; for (i = 0;i < NUMLIGHTS;i++) benchsink += C_shadow_R_Shadow_CullFrustumSides(&lights[i].rtlight, 256, 5); }
static void r_fsides(void) { int i; for (i = 0;i < NUMLIGHTS;i++) benchsink += R_shadow_R_Shadow_CullFrustumSides(&lights[i].rtlight, 256, 5); }
static float benchboxes[256][2][3];
static void c_scissors(void) { int i; for (i = 0;i < 256;i++) benchsink += C_shadow_R_ScissorForBBox(benchboxes[i][0], benchboxes[i][1], boxscissor); }
static void r_scissors(void) { int i; for (i = 0;i < 256;i++) benchsink += R_shadow_R_ScissorForBBox(benchboxes[i][0], benchboxes[i][1], boxscissor); }
static void c_allplanes(void) { int i; for (i = 0;i < NUMLIGHTS;i++) C_shadow_R_Shadow_ComputeShadowCasterCullingPlanes(&lights[i].rtlight); }
static void r_allplanes(void) { int i; for (i = 0;i < NUMLIGHTS;i++) R_shadow_R_Shadow_ComputeShadowCasterCullingPlanes(&lights[i].rtlight); }
static void c_allprepare(void) { int i; for (i = 0;i < NUMLIGHTS;i++) C_shadow_R_Shadow_PrepareLight(&lights[i].rtlight); }
static void r_allprepare(void) { int i; for (i = 0;i < NUMLIGHTS;i++) R_shadow_R_Shadow_PrepareLight(&lights[i].rtlight); }
static void c_alldraw(void) { int i; for (i = 0;i < NUMLIGHTS;i++) C_shadow_R_Shadow_DrawLightShadowMaps(&lights[i].rtlight); }
static void r_alldraw(void) { int i; for (i = 0;i < NUMLIGHTS;i++) R_shadow_R_Shadow_DrawLightShadowMaps(&lights[i].rtlight); }
static void c_alllight(void) { int i; for (i = 0;i < NUMLIGHTS;i++) C_shadow_R_Shadow_DrawLight(&lights[i].rtlight); }
static void r_alllight(void) { int i; for (i = 0;i < NUMLIGHTS;i++) R_shadow_R_Shadow_DrawLight(&lights[i].rtlight); }
// a map with many lights, only a few of them for this mode, as with r_shadow_realtime_world 0; out of the cache
#define MANY 600
static dlight_t *manylights;
static unsigned char *flushed;
static void flush(void) { int i; for (i = 0;i < 24 << 20;i += 64) flushed[i]++; }
static void c_updates(void) { int i; for (i = 0;i < 100;i++) c_update(); }
static void r_updates(void) { int i; for (i = 0;i < 100;i++) r_update(); }
static void c_uncompiled(void) { dlights[0].compiled = false; c_compile(); }
static void r_uncompiled(void) { dlights[0].compiled = false; r_compile(); }
static void benchfiles(void)
{
	int i;
	static unsigned char big[4][65536]; static int li[2][4096];
	r_shadow_buffer_leafpvs = big[0]; r_shadow_buffer_surfacepvs = big[1]; r_shadow_buffer_shadowtrispvs = big[2]; r_shadow_buffer_lighttrispvs = big[3];
	r_shadow_buffer_surfacelist = li[0]; r_shadow_buffer_leaflist = li[1];
	Matrix4x4_CreateFromQuakeEntity(&update.m, 1, 2, 3, 10, 20, 0, 300);
	VectorSet(update.color, 1, 1, 1); update.cubemap = NULL; update.style = -1; update.shadow = 1; update.flags = 3;
	bench("RTLight_Update x100", 20, c_updates, r_updates, NULL);
	r_refdef.scene.worldmodel = cl.worldmodel = &world;
	world.GetLightInfo = shadow_getlightinfo; world.CompileShadowMap = NULL;
	world.surfmesh.num_triangles = 100000; world.brush.num_leafs = 4000;
	lightinfo_numleafs = 8; lightinfo_numsurfaces = 200;
	cvarset(developer_extra, 0);
	bench("RTLight_Compile, 100000 triangles", 20, c_uncompiled, r_uncompiled, NULL);
	rng = 5; wild = 0; textlen = 0;
	for (i = 0;i < 400;i++) put("%f %f %f %f 1.000000 0.900000 0.700000 0 \"\" %f 0.000000 45.000000 0.000000 0.250000 0.000000 1.000000 1.000000 2\n", rndf(-4000, 4000), rndf(-4000, 4000), rndf(-900, 900), rndf(100, 900), rndf(0, 1));
	filetext = text;
	bench("load 400 rtlights", 5, c_load, r_load, NULL);
	textlen = 0;
	for (i = 0;i < 2000;i++) put("{\n\"classname\" \"%s\"\n\"origin\" \"%d %d %d\"\n\"light\" \"300\"\n\"_color\" \"1 0.5 0.25\"\n\"targetname\" \"t%d\"\n}\n", i & 3 ? "func_wall" : "light", i, i, i, i);
	bench("2000 map entities", 5, c_loadmap, r_loadmap, NULL);
	bench("save 24 rtlights", 20, c_save, r_save, NULL);
	cl.worldmodel = NULL; world.surfmesh.num_triangles = 100;
}
static void benchscene(void)
{
	int i;
	static unsigned char flags[MANY];
	static rtlight_t *list[MANY + NUMDLIGHTS];
	memexpandablearray_array_t old = lightarray;
	manylights = calloc(MANY, sizeof(dlight_t));
	flushed = calloc(1, 24 << 20);
	for (i = 0;i < MANY;i++) { manylights[i] = lights[i % NUMLIGHTS]; manylights[i].flags = manylights[i].rtlight.flags = i % 60 ? LIGHTFLAG_REALTIMEMODE : LIGHTFLAG_NORMALMODE; manylights[i].rtlight.corona = i % 3 == 0; flags[i] = true; }
	lightarray.data = (unsigned char *)manylights; lightarray.allocflags = flags; lightarray.numflaggedrecords = MANY;
	r_shadow_worldlightsarray.numrecordsperarray = MANY; r_shadow_worldlightsarray.numarrays = 1;
	r_shadow_scenelightlist = list; r_shadow_scenemaxlights = MANY + NUMDLIGHTS;
	r_refdef.scene.rtworld = false; r_refdef.scene.rtdlight = true; r_refdef.scene.numlights = NUMDLIGHTS;
	cvarset(r_shadow_debuglight, -1);
	bench("scene lights, 600 in map", 1, c_scene, r_scene, flush);
	cvarset(r_coronas, 1); cvarset(r_coronas_occlusionquery, 0); r_fb.water.renderingscene = false;
	bench("coronas, 600 in map", 1, c_coronas, r_coronas_, flush);
	bench("  in the cache", 20, c_coronas, r_coronas_, NULL);
	lightarray = old;
	r_shadow_worldlightsarray.numrecordsperarray = NUMLIGHTS;
	r_shadow_scenelightlist = scenelights;
	r_shadow_scenenumlights = NUMLIGHTS;
	for (i = 0;i < NUMLIGHTS;i++) scenelights[i] = &lights[i].rtlight;
}
static r_shadow_bouncegrid_state_t gridstart;
static void resetgrid(void) { r_shadow_bouncegrid_state = gridstart; }
// the parts of the bounce grid on their own, on a finished frame
static void c_slices(void) { int i; for (i = 1;i < r_shadow_bouncegrid_state.resolution[2] - 1;i++) C_shadow_R_Shadow_BounceGrid_Slice(i); }
static void r_slices(void)
{
	int i;
	R_shadow_r_shadow_bouncegrid_paths = xrs_bouncegrid_sortpaths(&r_shadow_bouncegrid_state);
	for (i = 1;i < r_shadow_bouncegrid_state.resolution[2] - 1;i++) R_shadow_R_Shadow_BounceGrid_Slice(i);
	xrs_bouncegrid_freepaths(R_shadow_r_shadow_bouncegrid_paths);
	R_shadow_r_shadow_bouncegrid_paths = NULL;
}
static taskqueue_task_t benchtask;
static void c_blur(void) { C_shadow_R_Shadow_BounceGrid_BlurPixels_Task(&benchtask); }
static void r_blur(void) { R_shadow_R_Shadow_BounceGrid_BlurPixels_Task(&benchtask); }
static void c_convert(void) { C_shadow_R_Shadow_BounceGrid_ConvertPixelsAndUpload(); }
static void r_convert(void) { R_shadow_R_Shadow_BounceGrid_ConvertPixelsAndUpload(); }
static float *benchpixels;
static void resetpixels(void)
{
	r_shadow_bouncegrid_state.highpixels_index = 0;
	r_shadow_bouncegrid_state.highpixels = r_shadow_bouncegrid_state.blurpixels[0];
	memcpy(r_shadow_bouncegrid_state.highpixels, benchpixels, r_shadow_bouncegrid_state.numpixels * sizeof(float[4]));
}
static void c_assign(void) { r_shadow_bouncegrid_state.numphotons = 0; C_shadow_R_Shadow_BounceGrid_AssignPhotons_Task(&benchtask); }
static void r_assign(void) { r_shadow_bouncegrid_state.numphotons = 0; R_shadow_R_Shadow_BounceGrid_AssignPhotons_Task(&benchtask); }
void C_shadow_bench(void)
{
	int i, j;
	unsigned long long seed;
	// a plain scene: perspective view, all lights and entities in reach
	for (seed = 1;;seed++) { begin(seed, 0); if (r_refdef.view.useperspective && !r_refdef.view.useclipplane && !r_trippy.integer && r_refdef.scene.numentities > 150 && r_refdef.scene.worldmodel && world.GetLightInfo && world.brush.BoxTouchingVisibleLeafs && !r_novis.integer && !r_refdef.viewcache.world_novis && r_shadow_scissor.integer && r_shadow_culllights_trace.integer && !r_shadow_usingdeferredprepass) break; }
	quiet = 1;
	numregions = 0;
	cvarset(r_shadow_bouncegrid, 1);
	{
		static unsigned char b[7][4096]; static int l[2][4096];
		r_shadow_buffer_surfacesides = b[0]; r_shadow_buffer_leafpvs = b[1]; r_shadow_buffer_visitingleafpvs = b[2]; r_shadow_buffer_surfacepvs = b[3];
		r_shadow_buffer_shadowtrispvs = b[4]; r_shadow_buffer_lighttrispvs = b[5]; r_shadow_buffer_surfacelist = l[0]; r_shadow_buffer_leaflist = l[1];
	}
	lightinfo_numleafs = 0; lightinfo_numsurfaces = 256;
	for (i = 0;i < 256;i++) lightinfo_surfaces[i] = i;
	for (i = 0;i < NUMLIGHTS;i++) lights[i].rtlight.shadow = true;
	usescissor = 0;
	bench("SetFrustum", 200, c_frustum, r_frustum, NULL);
	for (i = 0;i < 256;i++) rndbox(benchboxes[i][0], benchboxes[i][1], 600, 200);
	bench("ScissorForBBox x256", 20, c_scissors, r_scissors, NULL);
	bench("UpdateEntityVisible", 20, c_entvis, r_entvis, NULL);
	for (i = 0;i < 1024;i++) for (j = 0;j < 9;j++) benchtris[i][j] = j > 2 ? benchtris[i][j % 3] + rndf(-0.1, 0.1) : rndf(-1, 1);
	bench("CalcTriangleSideMask x1024", 20, c_tris, r_tris, NULL);
	bench("CullFrustumSides x24", 50, c_fsides, r_fsides, NULL);
	bench("ShadowCasterPlanes x24", 50, c_allplanes, r_allplanes, NULL);
	bench("PrepareLight x24", 5, c_allprepare, r_allprepare, NULL);
	cvarset(r_shadow_culllights_trace, 0);
	bench("  without traces", 5, c_allprepare, r_allprepare, NULL);
	c_allprepare();
	for (i = 0;i < NUMLIGHTS;i++) lights[i].rtlight.shadowmapatlassidesize = lights[i].rtlight.shadowmapsidesize = 256;
	bench("DrawLightShadowMaps x24", 5, c_alldraw, r_alldraw, NULL);
	bench("DrawLight x24", 5, c_alllight, r_alllight, NULL);
	benchscene();
	benchfiles();
	memset(rows, 0, sizeof(rows));
	r_shadow_shadowmaptexturesize = r_shadow_shadowmapatlas_state.width = r_shadow_shadowmapatlas_state.height = 2048;
	r_shadow_shadowmapatlas_state.rows = rows;
	bench("shadow map atlas", 20, c_pack, r_pack, NULL);
	choosesetup(600, 20);
	choosefirst = 0; choosenum = MAXTRIS; usetotals = 1; usedir = 0;
	VectorCopy(chooselmins, choosesmins); VectorCopy(chooselmaxs, choosesmaxs); choosesmins[0] -= 1;
	cvarset(r_shadow_frontsidecasting, 1);
	lights[0].rtlight.radius = 300;
	bench("ChooseSides+list 4000 tris", 5, c_choose, r_choose, NULL);
	// bounce grid with 64 unit cells
	for (i = 0;i < 2;i++)
	{
		gridsetup(3000, 64);
		shuffle = 0;
		cvarset(r_shadow_bouncegrid, 1); cvarset(r_shadow_bouncegrid_static, 0); cvarset(r_shadow_bouncegrid_threaded, 0);
		cvarset(r_shadow_bouncegrid_blur, 1); cvarset(r_shadow_bouncegrid_floatcolors, i ? 1 : 0);
		cvarset(r_shadow_bouncegrid_dynamic_directionalshading, i); r_shadow_bouncegrid_state.allowdirectionalshading = true;
		cvarset(r_shadow_bouncegrid_lightpathsize, 64); cvarset(r_shadow_bouncegrid_dynamic_quality, 1); cvarset(r_shadow_bouncegrid_dynamic_maxbounce, 5);
		cvarset(r_shadow_bouncegrid_dynamic_x, 64); cvarset(r_shadow_bouncegrid_dynamic_y, 64); cvarset(r_shadow_bouncegrid_dynamic_z, 32);
		cvarset(r_shadow_bouncegrid_dynamic_culllightpaths, 0); cvarset(r_shadow_bouncegrid_includedirectlighting, 1);
		cvarset(r_shadow_bouncegrid_rng_type, 0); cvarset(r_shadow_bouncegrid_rng_seed, 0); cvarset(r_shadow_bouncegrid_subsamples, 1); cvarset(r_shadow_bouncegrid_particleintensity, 1);
		cvarset(r_shadow_bouncegrid_dynamic_updateinterval, 0);
		r_refdef.scene.numlights = NUMDLIGHTS;
		cvarset(r_shadow_culllights_trace, 0);
		world.brush.BoxTouchingVisibleLeafs = NULL;
		cvarset(r_shadow_debuglight, -1);
		cvarset(r_shadow_lightintensityscale, 1);
		c_grid();
		gridstart = r_shadow_bouncegrid_state;
		printf("%d photons, %dx%dx%d, %d bands\n", gridstart.numphotons, gridstart.resolution[0], gridstart.resolution[1], gridstart.resolution[2], gridstart.pixelbands);
		bench(i ? "whole grid, directional" : "whole grid", 1, c_grid, r_grid, resetgrid);
		resetgrid();
		bench("  assign photons", 1, c_assign, r_assign, NULL);
		resetgrid();
		c_grid();
		benchpixels = realloc(benchpixels, gridstart.numpixels * sizeof(float[4]));
		memset(r_shadow_bouncegrid_state.blurpixels[0], 0, gridstart.numpixels * sizeof(float[4]));
		r_shadow_bouncegrid_state.highpixels_index = 0;
		r_shadow_bouncegrid_state.highpixels = r_shadow_bouncegrid_state.blurpixels[0];
		bench("  slices", 1, c_slices, r_slices, NULL);
		memset(r_shadow_bouncegrid_state.blurpixels[0], 0, gridstart.numpixels * sizeof(float[4]));
		c_slices();
		memcpy(benchpixels, r_shadow_bouncegrid_state.highpixels, gridstart.numpixels * sizeof(float[4]));
		bench("  blur", 1, c_blur, r_blur, resetpixels);
		bench("  convert", 1, c_convert, r_convert, resetpixels);
	}
	quiet = 0;
}
