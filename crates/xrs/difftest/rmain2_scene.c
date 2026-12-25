// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// The engine around the slices of gl_rmain.c that difftest/rmain2.rs cuts out. A scene is a random series of calls,
// made from a seed; everything the slices call and change goes to a log. It is compiled into the original C and into
// the port, which run one after the other in the same memory (the arena), so that their pointers can be compared.
// (What starts at the first column and isn't static gets a prefix, see rmain2.rs.)

typedef struct test_result_s
{
	size_t words; // of the log
	size_t used; // bytes of the arena
	uint64_t counts[28]; // how often interesting things happened
}
test_result_t;

static unsigned char *arena;
static size_t arena_used, arena_max;
static uint64_t *test_log;
static size_t log_used, log_max;
static qbool fast; // for benchmarks: no log
static uint64_t counts[28];
enum { N_PROGRAMS, N_BROKEN, N_COMPILED, N_UNIFORM, N_BIND, N_DRAWN, N_NOMODEL, N_CACHED, N_CVAR, N_QUEUED, N_LIGHTMAPS, N_NOWORLD, N_TARGETS, N_REUSED, N_FREED, N_QUADS, N_GHOSTS, N_TRIVIAL, N_SCENES, N_OFFSCREEN, N_FAILED, N_CAMERAS, N_PVS, N_SORTED, N_DECALS, N_DECALSFADED, N_DECALSDRAWN, N_TOOMANY };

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
static float anyfloat(uint32_t (*r)(uint32_t))
{
	switch (r(12))
	{
	case 0: return 0;
	case 1: return 1;
	case 2: return -0.0f;
	case 3: return -1;
	case 4: return 0.5f;
	case 5: return (int)r(8193) - 4096;
	default: return ((int)r(2000001) - 1000000) * (1.0f / 250000.0f);
	}
}
static float rndf(void) { return anyfloat(rnd); }
static void rndv(float *v, int n) { while (n--) *v++ = rndf(); }
static void rndv2(float *v, int n) { while (n--) *v++ = anyfloat(rnd2); }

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
	if (!p || fast) return 0;
	if (b >= arena && b < arena + arena_max) return (1ull << 40) + (b - arena);
	if ((size_t)p > 1000000) abort(); // something else than a handle
	return (uint64_t)(size_t)p;
}
static uint32_t canonical(uint32_t u) { return (u & 0x7fffffff) > 0x7f800000 ? 0x7fc00000 : u; }
static uint32_t fbits(float f) { uint32_t u; memcpy(&u, &f, 4); return canonical(u); }
static void putf(const char *tag, const float *v, int n) { int i; if (fast) return; if (!v) { put(TAG(tag, 99), 0); return; } for (i = 0;i < n;i++) put(TAG(tag, i), fbits(v[i])); }
static void puts4(const char *tag, uint64_t a, uint64_t b, uint64_t c, uint64_t d) { if (fast) return; put(TAG(tag, 0), a); put(TAG(tag, 1), b); put(TAG(tag, 2), c); put(TAG(tag, 3), d); }
static uint64_t hash(const void *data, size_t size)
{
	const unsigned char *b = (const unsigned char *)data;
	uint64_t h = size;
	if (fast) return 0;
	while (size--) h = (h ^ *b++) * 0x100000001B3ull;
	return h;
}
static uint64_t hashwords(const void *data, size_t n)
{
	const uint32_t *b = (const uint32_t *)data;
	uint64_t h = n;
	if (fast) return 0;
	while (n--) h = (h ^ canonical(*b++)) * 0x9E3779B97F4A7C15ull, h ^= h >> 29;
	return h;
}

// memory, never used twice in a scene, and the test clears it
static void *test_alloc(size_t size)
{
	void *p;
	size = (size + 63) & ~(size_t)63;
	if (arena_used + size > arena_max) abort();
	p = arena + arena_used;
	arena_used += size;
	return p;
}
static void *test_mem_alloc(size_t size)
{
	void *p = !size ? NULL : fast ? calloc(1, size) : test_alloc(size);
	puts4("allo", size, ptr(p), 0, 0);
	return p;
}
static void test_mem_free(void *p) { put(TAG("free", 0), fast ? 0 : ptr(p)); if (fast) free(p); }
#undef Mem_Alloc
#define Mem_Alloc(pool, size) test_mem_alloc(size)
#undef Mem_Free
#define Mem_Free(p) test_mem_free(p)

// variables of the engine
rsurfacestate_t rsurface;
r_refdef_t r_refdef;
viddef_t vid;
client_state_t cl;
host_static_t host;
r_framebufferstate_t r_fb;
mempool_t *r_main_mempool;
rtexturepool_t *r_main_texturepool;
qbool vid_gammatables_trivial, r_shadow_usingshadowmap2d, r_shadow_shadowmapvsdct;
mempool_t *tempmempool;
int image_width, image_height;
rtexture_t *r_texture_normalizationcube, *r_texture_fogattenuation, *r_texture_fogheighttexture;
rtexture_t *r_texture_gammaramps, *r_texture_whitecube, *r_shadow_shadowmap2ddepthbuffer, *r_shadow_shadowmap2ddepthtexture, *r_shadow_shadowmapvsdcttexture, *r_shadow_attenuationgradienttexture, *r_shadow_prepassgeometrynormalmaptexture;
float r_shadow_lightshadowmap_texturescale[4], r_shadow_lightshadowmap_parameters[4], gl_modelview16f[16], gl_modelviewprojection16f[16];
const float r_screenvertex3f[12] = {0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0};
int polygonelement3i[(POLYGONELEMENTS_MAXPOINTS-2)*3];
unsigned short polygonelement3s[(POLYGONELEMENTS_MAXPOINTS-2)*3];

// cvars, by kind of value
cvar_t r_trippy, v_glslgamma_2d, r_hdr_irisadaptation, r_showsurfaces, r_speeds, r_lockvisibility, r_lockpvs, r_q1bsp_lightmap_updates_enabled, r_q1bsp_lightmap_updates_hidden_surfaces, r_q1bsp_lightmap_updates_combine;
cvar_t r_useinfinitefarclip, r_usedepthtextures, r_viewfbo, r_viewscale_fpsscaling, r_bloom, r_glsl_postprocess, r_fxaa, r_water, r_water_lowquality, r_water_cameraentitiesonly, r_water_scissormode, r_water_hideplayer, chase_active;
cvar_t r_shadows, r_shadow_realtime_world, r_shadow_realtime_dlight, r_dynamic, r_drawparticles, r_drawdecals, r_shadow_gloss, r_shadow_glossexact, r_fog_exp2, developer_extra;
cvar_t r_glsl_postprocess_uservec1_enable, r_glsl_postprocess_uservec2_enable, r_glsl_postprocess_uservec3_enable, r_glsl_postprocess_uservec4_enable;
cvar_t r_hdr_irisadaptation_multiplier, r_hdr_irisadaptation_minvalue, r_hdr_irisadaptation_maxvalue, r_hdr_irisadaptation_value, r_hdr_irisadaptation_fade_up, r_hdr_irisadaptation_fade_down, r_hdr_irisadaptation_radius;
cvar_t r_viewscale, r_viewscale_fpsscaling_target, r_viewscale_fpsscaling_multiply, r_viewscale_fpsscaling_stepmax, r_viewscale_fpsscaling_stepsize, r_viewscale_fpsscaling_min;
cvar_t r_bloom_resolution, r_bloom_blur, r_bloom_colorscale, r_bloom_colorexponent, r_bloom_brighten, r_bloom_colorsubtract, r_motionblur, r_damageblur, r_motionblur_velocityfactor, r_motionblur_velocityfactor_minspeed, r_motionblur_velocityfactor_maxspeed;
cvar_t r_motionblur_mousefactor, r_motionblur_mousefactor_minspeed, r_motionblur_mousefactor_maxspeed, r_motionblur_averaging, r_motionblur_minblur, r_motionblur_maxblur, r_motionblur_randomize, r_glsl_saturation, r_colorfringe, r_rendertarget_debug;
cvar_t cl_decals_models, cl_decals_max, cl_decals_bias, cl_decals_newsystem_intensitymultiplier, cl_decals_time, cl_decals_fadetime, r_polygonoffset_decals_factor, r_polygonoffset_decals_offset;
cvar_t r_water_clippingplanebias, r_water_resolutionmultiplier, r_shadow_glossexponent, r_shadow_gloss2exponent, r_glsl_postprocess_uservec1, r_glsl_postprocess_uservec2, r_glsl_postprocess_uservec3, r_glsl_postprocess_uservec4;
static cvar_t *const switches[] = {&r_trippy, &v_glslgamma_2d, &r_hdr_irisadaptation, &r_showsurfaces, &r_speeds, &r_lockvisibility, &r_lockpvs, &r_q1bsp_lightmap_updates_enabled, &r_q1bsp_lightmap_updates_hidden_surfaces, &r_q1bsp_lightmap_updates_combine,
	&r_useinfinitefarclip, &r_usedepthtextures, &r_viewfbo, &r_viewscale_fpsscaling, &r_bloom, &r_glsl_postprocess, &r_fxaa, &r_water, &r_water_lowquality, &r_water_cameraentitiesonly, &r_water_scissormode, &r_water_hideplayer, &chase_active,
	&r_shadows, &r_shadow_realtime_world, &r_shadow_realtime_dlight, &r_dynamic, &r_drawparticles, &r_drawdecals, &r_shadow_gloss, &r_shadow_glossexact, &cl_decals_models, &r_fog_exp2, &developer_extra,
	&r_glsl_postprocess_uservec1_enable, &r_glsl_postprocess_uservec2_enable, &r_glsl_postprocess_uservec3_enable, &r_glsl_postprocess_uservec4_enable};
/// with their defaults
static const struct { cvar_t *var; float value; } numbers[] = {{&r_hdr_irisadaptation_multiplier, 2}, {&r_hdr_irisadaptation_minvalue, 0.5}, {&r_hdr_irisadaptation_maxvalue, 4}, {&r_hdr_irisadaptation_value, 1}, {&r_hdr_irisadaptation_fade_up, 0.1}, {&r_hdr_irisadaptation_fade_down, 0.5}, {&r_hdr_irisadaptation_radius, 15},
	{&r_viewscale, 1}, {&r_viewscale_fpsscaling_target, 70}, {&r_viewscale_fpsscaling_multiply, 5}, {&r_viewscale_fpsscaling_stepmax, 1}, {&r_viewscale_fpsscaling_stepsize, 0.01}, {&r_viewscale_fpsscaling_min, 0.0625},
	{&r_bloom_resolution, 320}, {&r_bloom_blur, 4}, {&r_bloom_colorscale, 1}, {&r_bloom_colorexponent, 1}, {&r_bloom_brighten, 1}, {&r_bloom_colorsubtract, 0.1}, {&r_motionblur, 0.5}, {&r_damageblur, 0.5}, {&r_motionblur_velocityfactor, 1}, {&r_motionblur_velocityfactor_minspeed, 400}, {&r_motionblur_velocityfactor_maxspeed, 800},
	{&r_motionblur_mousefactor, 2}, {&r_motionblur_mousefactor_minspeed, 0}, {&r_motionblur_mousefactor_maxspeed, 50}, {&r_motionblur_averaging, 0.1}, {&r_motionblur_minblur, 0.5}, {&r_motionblur_maxblur, 0.9}, {&r_motionblur_randomize, 0.1}, {&r_glsl_saturation, 1}, {&r_colorfringe, 0}, {&r_rendertarget_debug, -1},
	{&cl_decals_max, 4096}, {&cl_decals_bias, 0.125}, {&cl_decals_newsystem_intensitymultiplier, 2}, {&cl_decals_time, 20}, {&cl_decals_fadetime, 1}, {&r_polygonoffset_decals_factor, 0}, {&r_polygonoffset_decals_offset, -14},
	{&r_water_clippingplanebias, 1}, {&r_water_resolutionmultiplier, 0.5}, {&r_shadow_glossexponent, 32}, {&r_shadow_gloss2exponent, 16}};
static void set(cvar_t *c, float value) { c->value = value; c->integer = (int)value; }
static int cvarnumber(const cvar_t *c)
{
	int i;
	for (i = 0;i < COUNT(switches);i++) if (switches[i] == c) return i;
	for (i = 0;i < COUNT(numbers);i++) if (numbers[i].var == c) return 100 + i;
	abort();
}
void Cvar_SetValueQuick(cvar_t *c, float value) { set(c, value); puts4("cvar", cvarnumber(c), fbits(value), 0, 0); counts[N_CVAR]++; }
void Sys_Error(const char *error, ...) { puts(error); abort(); }
#undef vsnprintf
char *va(char *buf, size_t buflen, const char *format, ...)
{
	va_list args;
	va_start(args, format); vsnprintf(buf, buflen, format, args); va_end(args);
	return buf;
}
static void text(const char *fmt, va_list args) { char s[1024]; vsnprintf(s, sizeof(s), fmt, args); put(TAG("text", 0), hash(s, strlen(s))); }
#undef dp_strlcpy
#define dp_strlcpy(dst, src, size) memcpy(dst, src, size)
void Con_DPrintf(const char *fmt, ...) { va_list args; va_start(args, fmt); text(fmt, args); va_end(args); }
void Con_Printf(const char *fmt, ...) { va_list args; va_start(args, fmt); text(fmt, args); va_end(args); }

// OpenGL. The port leaves out setting uniforms to what they are, so only what they are in the end is compared.
#undef CHECKGLERROR
#define CHECKGLERROR
#define PROGRAMS 256
#define UNIFORMS 91
static uint32_t (*uniforms)[UNIFORMS][16]; // of each program
static int numprograms, currentprogram;
#define GLFUNC(type, name, params) static type GLAPIENTRY gl_##name params; type (GLAPIENTRY *qgl##name) params = gl_##name; static type GLAPIENTRY gl_##name params
static void uniform(int location, const float *v, int n)
{
	int i;
	if (location >> 7 != currentprogram || (location & 127) >= UNIFORMS) abort();
	for (i = 0;i < n;i++) uniforms[currentprogram][location & 127][i] = fbits(v[i]);
	counts[N_UNIFORM]++;
}
GLFUNC(void, UseProgram, (GLuint program)) { put(TAG("uprg", 0), program); currentprogram = program; }
GLFUNC(void, Uniform1f, (GLint location, GLfloat a)) { float v[] = {a}; uniform(location, v, 1); }
GLFUNC(void, Uniform2f, (GLint location, GLfloat a, GLfloat b)) { float v[] = {a, b}; uniform(location, v, 2); }
GLFUNC(void, Uniform3f, (GLint location, GLfloat a, GLfloat b, GLfloat c)) { float v[] = {a, b, c}; uniform(location, v, 3); }
GLFUNC(void, Uniform4f, (GLint location, GLfloat a, GLfloat b, GLfloat c, GLfloat d)) { float v[] = {a, b, c, d}; uniform(location, v, 4); }
GLFUNC(void, UniformMatrix3fv, (GLint location, GLsizei n, GLboolean transpose, const GLfloat *v)) { if (n != 1 || transpose) abort(); uniform(location, v, 9); }
GLFUNC(void, UniformMatrix4fv, (GLint location, GLsizei n, GLboolean transpose, const GLfloat *v)) { if (n != 1 || transpose) abort(); uniform(location, v, 16); }
GLFUNC(void, BindBufferRange, (GLenum target, GLuint index, GLuint buffer, GLintptr offset, GLsizeiptr size)) { puts4("ubuf", target, (uint64_t)index << 32 | buffer, offset, size); }
void GL_Backend_FreeProgram(unsigned int prog) { put(TAG("fprg", 0), prog); }

// the engine's GL state
void GL_AlphaToCoverage(qbool a) { put(TAG("alph", 0), a); }
void GL_DepthTest(int a) { put(TAG("dtst", 0), a); }
void GL_CullFace(int a) { put(TAG("cull", 0), a); }
void GL_BlendFunc(int a, int b) { puts4("blnd", a, b, 0, 0); }
void GL_Color(float r, float g, float b, float a) { puts4("colo", fbits(r), fbits(g), fbits(b), fbits(a)); }
void GL_Clear(int mask, const float *color, float depth, int stencil) { puts4("clea", mask, color != NULL, fbits(depth), stencil); }
void GL_Scissor(int x, int y, int w, int h) { puts4("scis", x, y, w, h); }
void GL_ScissorTest(int a) { put(TAG("scit", 0), a); }
void R_Mesh_TexBind(unsigned int unit, rtexture_t *t) { puts4("texb", unit, ptr(t), 0, 0); counts[N_BIND]++; }
void R_Mesh_SetRenderTargets(int fbo) { put(TAG("fbob", 0), fbo); }
void R_SetViewport(const r_viewport_t *v) { put(TAG("setv", 0), hashwords(v, sizeof(*v) / 4)); }
void R_EntityMatrix(const matrix4x4_t *m) { put(TAG("enti", 0), hashwords(m, 16)); }
void R_ClearScreen(qbool fog) { put(TAG("cscr", 0), fog); }
void R_Mesh_PrepareVertices_Generic_Arrays(int n, const float *v, const float *c, const float *t) { put(TAG("pgen", n), v == r_screenvertex3f); putf("pgec", c, 0); putf("pget", t, 8); }
void R_Mesh_PrepareVertices_Mesh_Arrays(int n, const float *v, const float *sv, const float *tv, const float *nv, const float *c, const float *t, const float *l) { puts4("pmes", n, v == r_screenvertex3f, !sv && !tv && !nv, !c); putf("pmet", t, 8); putf("pmel", l, 8); }
void R_Mesh_Draw(int firstvertex, int numvertices, int firsttriangle, int numtriangles, const int *element3i, const r_meshbuffer_t *b3i, int o3i, const unsigned short *element3s, const r_meshbuffer_t *b3s, int o3s)
{
	puts4("draw", firstvertex, numvertices, firsttriangle, numtriangles); puts4("dra2", element3i == polygonelement3i && !b3i && !o3i, element3s == polygonelement3s && !b3s && !o3s, 0, 0); counts[N_QUADS]++;
}

// the view; the padding has no meaning
static uint64_t viewhash(void)
{
	static r_refdef_view_t v;
	if (fast) return 0;
	memset(&v, 0, sizeof(v));
	memcpy(&v, &r_refdef.view, offsetof(r_refdef_view_t, usecustompvs) + 1);
	memcpy(&v.clipplane, &r_refdef.view.clipplane, sizeof(v) - offsetof(r_refdef_view_t, clipplane));
	return hashwords(&v, sizeof(v) / 4);
}
static void anyviewport(const char *tag, r_viewport_t *v, const matrix4x4_t *m, int x, int y, int w, int h, const float *f, int n, const float *plane)
{
	puts4(tag, x, y, w, h); put(TAG(tag, 4), hashwords(m, 16)); putf("vpor", f, n); putf("npla", plane, 4);
	memset(v, 0, sizeof(*v));
	v->cameramatrix = *m; v->viewmatrix = *m; v->x = x; v->y = y; v->width = w; v->height = h;
}
void R_Viewport_InitOrtho(r_viewport_t *v, const matrix4x4_t *m, int x, int y, int w, int h, float x1, float y1, float x2, float y2, float zNear, float zFar, const float *p) { float f[] = {x1, y1, x2, y2, zNear, zFar}; anyviewport("ort2", v, m, x, y, w, h, f, 6, p); }
void R_Viewport_InitOrtho3D(r_viewport_t *v, const matrix4x4_t *m, int x, int y, int w, int h, float fx, float fy, float zNear, float zFar, const float *p) { float f[] = {fx, fy, zNear, zFar}; anyviewport("ort3", v, m, x, y, w, h, f, 4, p); }
void R_Viewport_InitPerspective(r_viewport_t *v, const matrix4x4_t *m, int x, int y, int w, int h, float fx, float fy, float zNear, float zFar, const float *p) { float f[] = {fx, fy, zNear, zFar}; anyviewport("pers", v, m, x, y, w, h, f, 4, p); }
void R_Viewport_InitPerspectiveInfinite(r_viewport_t *v, const matrix4x4_t *m, int x, int y, int w, int h, float fx, float fy, float zNear, const float *p) { float f[] = {fx, fy, zNear}; anyviewport("infi", v, m, x, y, w, h, f, 3, p); }
void R_ResetViewRendering2D(int fbo, rtexture_t *d, rtexture_t *c, int x, int y, int w, int h) { puts4("rs2d", fbo, ptr(d), ptr(c), x); puts4("rs22", y, w, h, 0); }
void R_ResetViewRendering3D(int fbo, rtexture_t *d, rtexture_t *c, int x, int y, int w, int h) { puts4("rs3d", fbo, ptr(d), ptr(c), x); puts4("rs32", y, w, h, viewhash()); }
void R_RenderScene(int fbo, rtexture_t *d, rtexture_t *c, int x, int y, int w, int h)
{
	puts4("scen", fbo, ptr(d), ptr(c), x); puts4("sce2", y, w, h, viewhash()); puts4("sce3", r_fb.water.hideplayer, r_fb.water.renderingscene, 0, 0);
	put(TAG("scpv", 0), r_refdef.scene.worldmodel && r_refdef.viewcache.world_pvsbits ? hash(r_refdef.viewcache.world_pvsbits, r_refdef.scene.worldmodel->brush.num_pvsclusterbytes) : 0);
	counts[N_SCENES]++;
}
qbool CL_VM_TransformView(int entnum, matrix4x4_t *m, mplane_t *plane, vec3_t origin)
{
	put(TAG("cltr", 0), entnum); put(TAG("cltr", 1), hashwords(m, 16)); put(TAG("cltr", 2), hashwords(plane, 6)); counts[N_CAMERAS]++;
	rndv2(origin, 3);
	if (rnd2(5)) { rndv2(&m->m[0][0], 12); rndv2(plane->normal, 4); }
	return true;
}
qbool R_ScissorForBBox(const float *mins, const float *maxs, int *scissor)
{
	int i;
	putf("mins", mins, 3); putf("maxs", maxs, 3);
	for (i = 0;i < 4;i++) scissor[i] = rnd2(500);
	i = rnd2(5) == 0; counts[N_OFFSCREEN] += i;
	return i;
}
static qbool stereo, stereomasking;
qbool R_Stereo_Active(void) { put(TAG("ster", 0), stereo); return stereo; }
qbool R_Stereo_ColorMasking(void) { put(TAG("ster", 1), stereomasking); return stereomasking; }

// textures are numbers
static size_t numtextures;
static int nomemory; // percent
rtexture_t *R_LoadTexture2D(rtexturepool_t *pool, const char *name, int w, int h, const unsigned char *data, textype_t type, int flags, int miplevel, const unsigned int *palette)
{
	rtexture_t *t = (int)rnd2(100) < nomemory ? NULL : (rtexture_t *)++numtextures;
	puts4("load", hash(name, strlen(name)), (uint64_t)w << 32 | h, (uint64_t)type << 32 | flags, ptr(t)); puts4("loa2", data ? hash(data, (size_t)w * h * 4) : 0, miplevel, palette != NULL, 0);
	return t;
}
rtexture_t *R_LoadTextureCubeMap(rtexturepool_t *pool, const char *name, int w, const unsigned char *data, textype_t type, int flags, int miplevel, const unsigned int *palette) { puts4("cube", w, type, flags, hash(data, w * w * 24)); return (rtexture_t *)++numtextures; }
void R_UpdateTexture(rtexture_t *t, const unsigned char *data, int x, int y, int z, int w, int h, int d, int combine) { puts4("uptx", ptr(t), hash(data, w * h * 4), x + y + z + d, combine); }
unsigned char *loadimagepixelsbgra(const char *name, qbool complain, qbool fixtrans, qbool srgb, int *miplevel)
{
	unsigned char *p;
	int i;
	put(TAG("limg", 0), hash(name, strlen(name)));
	image_width = fast ? 128 : 1 + rnd2(rnd2(3) ? 20 : 200); image_height = 1; if (!fast && rnd2(5) == 0) return NULL;
	p = (unsigned char *)Mem_Alloc(NULL, image_width * 4);
	for (i = 0;i < image_width * 4;i++) p[i] = rnd2(5) ? rnd2(256) : 255;
	return p;
}
rtexture_t *R_LoadTextureRenderBuffer(rtexturepool_t *pool, const char *name, int w, int h, textype_t type)
{
	rtexture_t *t = (int)rnd2(100) < nomemory ? NULL : (rtexture_t *)++numtextures;
	puts4("lorb", hash(name, strlen(name)), (uint64_t)w << 32 | h, type, ptr(t));
	return t;
}
int R_Mesh_CreateFramebufferObject(rtexture_t *d, rtexture_t *a, rtexture_t *b, rtexture_t *c, rtexture_t *e) { put(TAG("fboc", 0), ptr(d)); puts4("fbo2", ptr(a), ptr(b), ptr(c), ptr(e)); counts[N_TARGETS]++; return rnd2(10) ? (int)++numtextures : 0; }
void R_FreeTexture(rtexture_t *t) { put(TAG("ftex", 0), ptr(t)); counts[N_FREED]++; }
void R_Mesh_DestroyFramebufferObject(int fbo) { put(TAG("fbod", 0), fbo); }
void R_Mesh_CopyToTexture(rtexture_t *t, int tx, int ty, int x, int y, int w, int h) { puts4("copy", ptr(t), tx, ty, x); puts4("cop2", y, w, h, 0); counts[N_GHOSTS]++; }

// entities and surfaces
#define ENTITIES 100
static entity_render_t *entities[ENTITIES];
/// drawing one entity can hide others
static void touched(const char *what, entity_render_t *ent)
{
	puts4(what, ptr(ent), 0, 0, 0);
	if (!fast && rnd2(20) == 0 && r_refdef.scene.numentities) r_refdef.viewcache.entityvisible[rnd2(r_refdef.scene.numentities)] ^= 1;
}
qbool R_AnimCache_GetEntity(entity_render_t *ent, qbool a, qbool b) { touched("anim", ent); puts4("ani2", a, b, 0, 0); counts[N_CACHED]++; return true; }
static void R_DrawNoModel(entity_render_t *ent) { touched("nomo", ent); counts[N_NOMODEL]++; }
static void test_draw(entity_render_t *ent) { touched("mdra", ent); counts[N_DRAWN]++; }
static void test_drawsky(entity_render_t *ent) { touched("msky", ent); }
static void test_drawdepth(entity_render_t *ent) { touched("mdep", ent); }
static void test_drawdebug(entity_render_t *ent) { touched("mdeb", ent); }
static void test_drawwater(entity_render_t *ent) { touched("mwat", ent); }
void R_CompleteLightPoint(float *ambient, float *diffuse, float *lightdir, const vec3_t p, const int flags, float lightmapintensity, float ambientintensity)
{
	putf("lpnt", p, 3); puts4("lpn2", flags, fbits(lightmapintensity), fbits(ambientintensity), 0);
	rndv2(ambient, 3); rndv2(diffuse, 3); rndv2(lightdir, 3);
}
void RSurf_ActiveModelEntity(const entity_render_t *ent, qbool a, qbool b, qbool c)
{
	const model_t *m = ent->model;
	puts4("acti", ptr(ent), a, b, c); rsurface.entity = (entity_render_t *)ent;
	if (!m) return;
	rsurface.modelelement3i = m->surfmesh.data_element3i; rsurface.modelvertex3f = m->surfmesh.data_vertex3f; rsurface.modelnormal3f = a ? m->surfmesh.data_normal3f : NULL; rsurface.modelnumtriangles = m->surfmesh.num_triangles;
	rsurface.matrix = ent->matrix; rsurface.inversematrix = ent->inversematrix; rsurface.inversematrixscale = 1.0f / ent->scale; rsurface.ent_flags = ent->flags;
}
void RSurf_ActiveCustomEntity(const matrix4x4_t *matrix, const matrix4x4_t *inversematrix, int entflags, double shadertime, float r, float g, float b, float a, int numvertices, const float *vertex3f, const float *texcoord2f, const float *normal3f, const float *svector3f, const float *tvector3f, const float *color4f, int numtriangles, const int *element3i, const unsigned short *element3s, qbool wantnormals, qbool wanttangents)
{
	float color[] = {r, g, b, a, shadertime};
	puts4("cust", hashwords(matrix, 16), hashwords(inversematrix, 16), entflags, numvertices); putf("cuco", color, 5);
	puts4("cus2", ptr(vertex3f), ptr(texcoord2f), ptr(color4f), !normal3f && !svector3f && !tvector3f); puts4("cus3", numtriangles, ptr(element3i), ptr(element3s), wantnormals | wanttangents << 1);
}
int BIH_GetTriangleListForBox(const bih_t *bih, int maxtriangles, int *indices, int *surfaces, const float *mins, const float *maxs)
{
	const model_t *m = rsurface.entity->model;
	int i, n = rnd2(4) ? rnd2(20) : rnd2(300);
	puts4("bih ", ptr(bih), maxtriangles, 0, 0); putf("bihm", mins, 3); putf("bihM", maxs, 3);
	for (i = 0;i < n && i < maxtriangles;i++) { indices[i] = rnd2(m->surfmesh.num_triangles); surfaces[i] = rnd2(m->num_surfaces); }
	counts[N_TOOMANY] += n > maxtriangles;
	return n;
}
void GL_DepthMask(int a) { put(TAG("dmsk", 0), a); }
void GL_DepthRange(float a, float b) { puts4("drng", fbits(a), fbits(b), 0, 0); }
void GL_PolygonOffset(float a, float b) { puts4("poly", fbits(a), fbits(b), 0, 0); }
static skinframe_t particleframe;
client_static_t cls;
static skinframe_t *decalskinframe = &particleframe;
static void R_DrawDebugModel(void) { put(TAG("dbgm", 0), ptr(rsurface.entity)); }
void R_BuildLightMap(const entity_render_t *ent, msurface_t *surface, int combine) { puts4("ligh", ptr(ent), ptr(surface), combine, 0); ent->model->brushq1.lightmapupdateflags[surface - ent->model->data_surfaces] = false; counts[N_LIGHTMAPS]++; }
static void R_QueueModelSurfaceList(entity_render_t *ent, int n, const msurface_t **list, int flags, qbool a, qbool b, qbool c, qbool d)
{
	int i;
	puts4("queu", ptr(ent), n, flags, a | b << 1 | c << 2 | d << 3); counts[N_QUEUED]++;
	if (!fast) for (i = 0;i < n;i++) put(TAG("queS", i), ptr(list[i]));
	puts4("rsur", ptr(rsurface.lightmaptexture), ptr(rsurface.deluxemaptexture), rsurface.uselightmaptexture, ptr(rsurface.texture)); puts4("rsu2", ptr(rsurface.rtlight), ptr(rsurface.entity), 0, 0);
}
static mleaf_t *leaf;
static mleaf_t *test_pointinleaf(model_t *model, const vec3_t p) { putf("leaf", p, 3); leaf->clusterindex = (int)rnd2(3) - 1; return leaf; }
static size_t test_fatpvs(model_t *model, const vec3_t org, vec_t radius, unsigned char **pvsbuffer, mempool_t *pool, qbool merge)
{
	int i;
	putf("fpvs", org, 3); puts4("fpv2", fbits(radius), merge, ptr(*pvsbuffer), 0); counts[N_PVS]++;
	if (!*pvsbuffer) *pvsbuffer = (unsigned char *)Mem_Alloc(pool, model->brush.num_pvsclusterbytes);
	for (i = 0;i < model->brush.num_pvsclusterbytes;i++) (*pvsbuffer)[i] = rnd2(256) | (merge ? (*pvsbuffer)[i] : 0);
	return model->brush.num_pvsclusterbytes;
}
static void stable_sort(void *base, size_t n, size_t size, int (*compare)(const void *, const void *))
{
	void **a = (void **)base, *x;
	size_t i, j;
	if (fast) { qsort(base, n, size, compare); return; }
	for (i = 1;i < n;i++) { x = a[i]; for (j = i;j && compare(&a[j - 1], &x) > 0;j--) a[j] = a[j - 1]; a[j] = x; }
	counts[N_SORTED]++;
}
static void R_View_Update(const int *myscissor);
static void R_BindSkeletalUniformBlock(void);
void R_AnimCache_CacheVisibleEntities(void);
r_glsl_permutation_t *r_glsl_permutation;
#ifdef XRS_RUST
static const xrs_rsurf_env_t xrs_rsurf_env = {.fogplaneviewabove = &r_refdef.fogplaneviewabove, .fogmasktable = r_refdef.fogmasktable};
#define GLPOINTER(name) &qgl##name
const xrs_material_env_t xrs_material_env =
{
	.rsurface = &rsurface, .permutation = &r_glsl_permutation, .stats = r_refdef.stats, .screentodepth = r_refdef.view.viewport.screentodepth, .worldmodel = &r_refdef.scene.worldmodel, .worldentity = &r_refdef.scene.worldentity,
	.allowalphatocoverage = &vid.allowalphatocoverage, .fogenabled = &r_refdef.fogenabled, .screentexturesize = &r_fb.screentexturewidth, .usingshadowmap2d = &r_shadow_usingshadowmap2d, .shadowmapvsdct = &r_shadow_shadowmapvsdct,
	.lightshadowmap_texturescale = r_shadow_lightshadowmap_texturescale, .lightshadowmap_parameters = r_shadow_lightshadowmap_parameters, .r_texture_whitecube = &r_texture_whitecube, .r_texture_gammaramps = &r_texture_gammaramps,
	.r_shadow_attenuationgradienttexture = &r_shadow_attenuationgradienttexture, .r_shadow_prepassgeometrynormalmaptexture = &r_shadow_prepassgeometrynormalmaptexture, .r_shadow_shadowmap2ddepthbuffer = &r_shadow_shadowmap2ddepthbuffer,
	.r_shadow_shadowmap2ddepthtexture = &r_shadow_shadowmap2ddepthtexture, .r_shadow_shadowmapvsdcttexture = &r_shadow_shadowmapvsdcttexture, .r_trippy = &r_trippy.integer, .r_shadow_gloss = &r_shadow_gloss.integer, .r_shadow_glossexact = &r_shadow_glossexact.integer,
	.r_shadow_glossexponent = &r_shadow_glossexponent.value, .r_shadow_gloss2exponent = &r_shadow_gloss2exponent.value, .uniform1f = GLPOINTER(Uniform1f), .uniform2f = GLPOINTER(Uniform2f), .uniform3f = GLPOINTER(Uniform3f), .uniform4f = GLPOINTER(Uniform4f),
	.uniformMatrix3fv = GLPOINTER(UniformMatrix3fv), .uniformMatrix4fv = GLPOINTER(UniformMatrix4fv), .rsurf_env = &xrs_rsurf_env, .depthmask = GL_DepthMask, .depthrange = GL_DepthRange, .polygonoffset_set = GL_PolygonOffset, .blendfunc = GL_BlendFunc, .alphatocoverage = GL_AlphaToCoverage, .depthtest = GL_DepthTest, .cullface = GL_CullFace, .texbind = R_Mesh_TexBind, .bindskeleton = R_BindSkeletalUniformBlock,
};
#endif

// THE SLICES
static int broken; // percent of the programs that don't compile
static uint64_t scene;
static void R_GLSL_CompilePermutation(r_glsl_permutation_t *p, unsigned int mode, uint64_t permutation)
{
	uint64_t h = (permutation * 977 + mode + 1) * (scene * 2 + 1) * 0x9E3779B97F4A7C15ull;
	int i;
	puts4("comp", ptr(p), mode, permutation, p->compiled);
	if (p->compiled)
		return;
	p->compiled = true;
	p->program = 0;
	if ((int)((h >> 33) % 100) < broken || numprograms + 1 == PROGRAMS)
	{
		counts[N_BROKEN]++;
		return;
	}
	p->program = ++numprograms; counts[N_PROGRAMS]++;
	for (i = 0;i < 30;i++) (&p->tex_Texture_First)[i] = (h ^= h << 13, h ^= h >> 7, h ^= h << 17, h >> 32) % 100 < 80 ? i : -1;
	for (i = 0;i < UNIFORMS;i++) (&p->loc_Texture_First)[i] = (h ^= h << 13, h ^= h >> 7, h ^= h << 17, h >> 32) % 100 < 80 ? p->program << 7 | i : -1;
	p->ubibind_Skeletal_Transform12_UniformBlock = h >> 60; p->ubiloc_Skeletal_Transform12_UniformBlock = h >> 63 ? 0 : -1;
	memset(uniforms[p->program], 0, sizeof(uniforms[0]));
#ifdef XRS_RUST
	xrs_material_program(p);
#endif
}
// AFTER COMPILING
static void R_View_Update(const int *myscissor)
{
	int i;
	puts4("upda", myscissor != NULL, viewhash(), 0, 0);
	for (i = 0;myscissor && i < 4;i++) put(TAG("upds", i), myscissor[i]);
	R_Main_ResizeViewCache();
	for (i = 0;i < r_refdef.scene.numentities;i++) r_refdef.viewcache.entityvisible[i] = rnd2(2);
}

static int benchsurfaces;
static model_t *models[8];
static entity_render_t *world;

static void put_program(void)
{
	r_glsl_permutation_t *p = r_glsl_permutation;
	puts4("perm", ptr(p), p ? p->mode : 0, p ? p->permutation : 0, p ? p->program : 0);
	put(TAG("unif", 0), hash(uniforms[currentprogram], sizeof(uniforms[0]))); counts[N_COMPILED]++;
}
static void put_target(const char *tag, const r_rendertarget_t *t)
{
	put(TAG(tag, 0), ptr(t));
	if (!t) return;
	putf(tag, t->texcoord2f, 8);
	puts4(tag, t->texturewidth, t->textureheight, t->depthtextype, t->depthisrenderbuffer);
	puts4(tag, t->colortextype[0], t->colortextype[1], t->colortextype[2], t->colortextype[3]);
	puts4(tag, t->fbo, ptr(t->depthtexture), ptr(t->colortexture[0]), ptr(t->colortexture[1]));
	put(TAG(tag, 1), hash(&t->lastusetime, 8));
}
static void put_fb(void)
{
	int i;
	put_target("scrt", r_fb.rt_screen); put_target("blot", r_fb.rt_bloom);
	puts4("fbst", r_fb.textype, r_fb.screentexturewidth, r_fb.screentextureheight, ptr(r_fb.ghosttexture));
	puts4("fbs2", r_fb.bloomwidth, r_fb.bloomheight, r_fb.ghosttexture_valid, r_fb.usedepthtextures);
	putf("fbs3", r_fb.ghosttexcoord2f, 8); putf("fbs4", r_fb.offsettexcoord2f, 8);
	put(TAG("fbs5", 0), hash(&r_fb.water, offsetof(r_waterstate_t, waterplanes)));
	puts4("fbs6", r_fb.water.enabled, r_fb.water.renderingscene, r_fb.water.hideplayer, 0); putf("fbs7", r_fb.water.screenscale, 4);
	for (i = 0;i < bound(0, r_fb.water.numwaterplanes, MAX_WATERPLANES);i++)
	{
		r_waterstate_waterplane_t *p = r_fb.water.waterplanes + i;
		puts4("wpla", ptr(p->rt_reflection), ptr(p->rt_refraction), ptr(p->rt_camera), p->materialflags);
		puts4("wpl2", ptr(p->pvsbits), p->pvsvalid, p->camera_entity, 0);
	}
}
static void put_viewcache(void)
{
	r_refdef_viewcache_t *c = &r_refdef.viewcache;
	puts4("vica", c->maxentities, c->world_numleafs, c->world_numsurfaces, 0); puts4("vic2", ptr(c->entityvisible), ptr(c->world_leafvisible), ptr(c->world_surfacevisible), ptr(c->world_pvsbits));
}

static void anymatrix(matrix4x4_t *m)
{
	if (CHANCE(20)) *m = identitymatrix;
	else if (CHANCE(50)) { float a[6]; rndv(a, 6); Matrix4x4_CreateFromQuakeEntity(m, a[0] * 100, a[1] * 100, a[2] * 100, a[3] * 50, a[4] * 100, CHANCE(50) ? 0 : a[5] * 100, 1); }
	else rndv(&m->m[0][0], 12);
}
static rtexture_t *anytexture(void) { return (rtexture_t *)(size_t)(CHANCE(10) ? 0 : 500000 + rnd(5)); }
static void anycvars(void)
{
	int i, all = CHANCE(20);
	for (i = 0;i < COUNT(switches);i++) if (all || CHANCE(20)) set(switches[i], CHANCE(40) ? 0 : CHANCE(70) ? 1 : (int)rnd(5) - 1);
	for (i = 0;i < COUNT(numbers);i++) if (all || CHANCE(20)) set(numbers[i].var, CHANCE(50) ? numbers[i].value : CHANCE(70) ? numbers[i].value * rnd(300) * 0.01f : CHANCE(50) ? rndf() : 0);
	if (r_bloom_blur.value > 100) set(&r_bloom_blur, 100 + rnd(8) * 0.5f);
	if (!CHANCE(10)) set(&r_showsurfaces, 0);
	if (r_viewscale.value < 0) set(&r_viewscale, 0.5);
}
static void anystate(void)
{
	static const char *vectors[] = {"0 0 0 0", "1 2 3 4", "0.5 -1", "", "x", "1e10 -3 .25 7"};
	cvar_t *strings[] = {&r_glsl_postprocess_uservec1, &r_glsl_postprocess_uservec2, &r_glsl_postprocess_uservec3, &r_glsl_postprocess_uservec4};
	int i;
	for (i = 0;i < 4;i++) strings[i]->string = vectors[rnd(COUNT(vectors))];
	vid.allowalphatocoverage = CHANCE(50); vid.sRGB2D = CHANCE(20); vid.stencil = CHANCE(80); vid_gammatables_trivial = CHANCE(50);
	vid.mode.height = 100 + rnd(1000); vid.mode.samples = CHANCE(80) ? 0 : 1 << rnd(4); vid.maxtexturesize_2d = CHANCE(80) ? 16384 : 1 + rnd(1500); vid.renderpath = CHANCE(90) ? RENDERPATH_GL32 : RENDERPATH_GLES2;
	stereo = CHANCE(20); stereomasking = CHANCE(20);
	r_shadow_usingshadowmap2d = CHANCE(50); r_shadow_shadowmapvsdct = CHANCE(50);
	r_texture_gammaramps = anytexture(); r_texture_whitecube = anytexture(); r_shadow_shadowmap2ddepthbuffer = anytexture(); r_shadow_shadowmap2ddepthtexture = anytexture(); r_shadow_shadowmapvsdcttexture = anytexture(); r_shadow_attenuationgradienttexture = anytexture(); r_shadow_prepassgeometrynormalmaptexture = anytexture();
	rndv(r_shadow_lightshadowmap_texturescale, 4); rndv(r_shadow_lightshadowmap_parameters, 4);
	r_refdef.fogenabled = CHANCE(50); r_refdef.envmap = CHANCE(10); r_refdef.lastdrawscreentime = rnd(1000) * 0.0001; r_refdef.nearclip = 1 + rnd(3); r_refdef.farclip = 1000 + rnd(100000);
	rndv(r_refdef.viewblend, 4); r_refdef.scene.lightmapintensity = rndf(); r_refdef.scene.ambientintensity = rndf();
	cl.oldtime = cl.time; cl.time += CHANCE(10) ? 0 : rnd(1000) * 0.0001; cl.realframetime = rnd(1000) * 0.0001; rndv(cl.viewangles, 3); rndv(cl.movement_velocity, 3); if (CHANCE(50)) VectorScale(cl.movement_velocity, 300, cl.movement_velocity);
	cl.cshifts[CSHIFT_DAMAGE].percent = CHANCE(50) ? 0 : rnd(150);
	r_refdef.scene.worldmodel = CHANCE(90) ? world->model : NULL;
}
static void anyview(void)
{
	r_refdef_view_t *v = &r_refdef.view;
	anymatrix(&v->matrix); rndv(v->origin, 15); rndv(v->clipplane.normal, 4); if (CHANCE(30)) VectorSet(v->clipplane.normal, 0, 0, 1); PlaneClassify(&v->clipplane);
	v->useclipplane = CHANCE(50); v->usecustompvs = CHANCE(20); v->frustum_x = rndf(); v->frustum_y = rndf(); v->ortho_x = rndf(); v->ortho_y = rndf();
	v->useperspective = CHANCE(80); v->usevieworiginculling = CHANCE(80); v->x = rnd(20); v->y = rnd(20); v->width = 1 + rnd(2000); v->height = 1 + rnd(1200);
	v->clear = CHANCE(50); v->ismain = CHANCE(80); v->showdebug = CHANCE(50); v->cullface_front = GL_BACK; v->cullface_back = GL_FRONT; v->colorscale = rndf(); v->quality = 1;
	rndv(v->viewport.screentodepth, 2);
}

static void programs(void)
{
	int i, n = 1 + rnd(20);
	uint64_t some = rnd(65536) << 16 | rnd(65536);
	for (i = 0;i < n;i++)
	{
		if (CHANCE(30)) { rndv(gl_modelview16f, 16); rndv(gl_modelviewprojection16f, 16); }
		if (CHANCE(10)) r_shadow_gloss.integer = rnd(4);
		if (CHANCE(20)) r_trippy.integer = rnd(2);
		switch (rnd(8))
		{
		case 0: case 1: R_SetupShader_Generic(anytexture(), CHANCE(50), CHANCE(50), CHANCE(30)); break;
		case 2: R_SetupShader_Generic_NoTexture(CHANCE(50), CHANCE(50)); break;
		case 3: case 4:
			{
				static r_meshbuffer_t buffer;
				buffer.bufferobject = rnd(100); rsurface.batchskeletaltransform3x4buffer = CHANCE(70) ? &buffer : NULL; rsurface.batchskeletaltransform3x4offset = rnd(1000); rsurface.batchskeletaltransform3x4size = rnd(1000);
				R_SetupShader_DepthOrShadow(CHANCE(50), CHANCE(30), CHANCE(50));
				break;
			}
		case 5:
			{
				static rtlight_t light;
				rtlight_t *l = &light;
				rndv(l->currentcolor, 3); l->ambientscale = rndf(); l->diffusescale = rndf(); l->specularscale = rndf(); rndv(l->shadoworigin, 3); anymatrix(&l->matrix_lighttoworld); l->currentcubemap = CHANCE(50) ? r_texture_whitecube : anytexture();
				rsurface.rtlight = l;
				anymatrix(&r_refdef.view.viewport.viewmatrix); rndv(r_refdef.view.viewport.screentodepth, 2); r_fb.screentexturewidth = rnd(3) * 500; r_fb.screentextureheight = rnd(3000);
				R_SetupShader_DeferredLight(l);
				rsurface.rtlight = NULL;
				break;
			}
		case 6: R_SetupShader_SetPermutationGLSL(rnd(SHADERMODE_COUNT), CHANCE(50) ? some : CHANCE(50) ? some & (rnd(65536) << 16 | rnd(65536)) : 1ull << rnd(32)); break;
		case 7: if (CHANCE(5)) { R_GLSL_Restart_f(NULL); put(TAG("rest", 0), 0); } break;
		}
		put_program();
	}
}

static void entityloops(void)
{
	int i, percent = rnd(5) * 25;
	r_refdef.scene.numentities = CHANCE(10) ? 0 : CHANCE(20) ? rnd(8) : rnd(ENTITIES + 1);
	R_Main_ResizeViewCache(); put_viewcache();
	for (i = 0;i < r_refdef.scene.numentities;i++) r_refdef.viewcache.entityvisible[i] = CHANCE(percent) ? 1 + rnd(255) : 0;
	for (i = 0;i < ENTITIES;i++) { entities[i]->model = CHANCE(10) ? NULL : models[rnd(COUNT(models))]; entities[i]->skinnum = (int)rnd(3) - 1; }
	for (i = rnd(4);i >= 0;i--)
		switch (rnd(8))
		{
		case 0: R_AnimCache_CacheVisibleEntities(); break;
		case 1: put(TAG("sky ", 0), !!R_DrawBrushModelsSky()); break;
		case 2: case 3: R_DrawModels(); break;
		case 4: R_DrawModelsDepth(); break;
		case 5: R_DrawModelsDebug(); break;
		case 6: R_DrawModelsAddWaterPlanes(); break;
		case 7: { int j; R_SortEntities(); for (j = 0;j < ENTITIES;j++) put(TAG("sort", j), ptr(entities[j])); break; }
		}
}

static void iris(void)
{
	int i;
	float p[3];
	rndv(r_refdef.view.forward, 3);
	for (i = 0;i < 3;i++) { rndv(p, 3); if (CHANCE(50)) set(&r_hdr_irisadaptation_value, CHANCE(30) ? 1 : rnd(500) * 0.01f); R_HDR_UpdateIrisAdaptation(p); }
}

static void surfaces(void)
{
	int i, n = 1 + rnd(3);
	for (i = 0;i < n;i++)
	{
		entity_render_t *ent = CHANCE(50) ? world : entities[rnd(ENTITIES)];
		model_t *m = ent->model;
		int j;
		if (ent == world && !m) continue;
		if (m)
		{
			if (ent == world)
			{
				int percent = CHANCE(20) ? 0 : CHANCE(50) ? 5 : rnd(101);
				if (r_refdef.scene.worldmodel != m || CHANCE(20)) { r_refdef.scene.worldmodel = m; R_Main_ResizeViewCache(); }
				if (r_refdef.viewcache.world_numsurfaces != m->num_surfaces) R_Main_ResizeViewCache();
				for (j = 0;j < m->num_surfaces;j++) r_refdef.viewcache.world_surfacevisible[j] = CHANCE(percent) ? 1 + rnd(255) : 0;
			}
			for (j = 0;j < MAX_LIGHTSTYLES;j++) if (CHANCE(5)) r_refdef.scene.lightstylevalue[j] = rnd(3) * 100;
			if (m->brushq1.lightmapupdateflags && CHANCE(30)) m->brushq1.lightmapupdateflags[rnd(m->num_surfaces)] = true;
		}
		rsurface.lightmaptexture = anytexture(); rsurface.deluxemaptexture = anytexture(); rsurface.uselightmaptexture = true;
		if (r_refdef.scene.lightmapintensity <= 0) r_refdef.scene.lightmapintensity = rnd(3);
		R_DrawModelSurfaces(ent, CHANCE(20), CHANCE(80), CHANCE(30), CHANCE(5), CHANCE(20), CHANCE(20));
		puts4("rsu3", ptr(rsurface.entity), ptr(rsurface.lightmaptexture), rsurface.uselightmaptexture, r_maxsurfacelist);
		if (m) { puts4("mods", m->modelsurfaces_sortedpos_checked, ptr(m->modelsurfaces_sortedpos), 0, 0); if (ent == world && !m->modelsurfaces_sortedpos) counts[N_NOWORLD]++; }
	}
}

static void tables(void)
{
	if (CHANCE(10)) R_BuildNormalizationCube();
	r_refdef.fog_start = rndf() * 100; r_refdef.fog_alpha = CHANCE(80) ? rnd(100) * 0.01f : rndf(); r_refdef.fogrange = rndf() * (CHANCE(50) ? 1 : 10000); r_refdef.fog_density = rndf(); r_texture_fogattenuation = anytexture();
	R_BuildFogTexture(); put(TAG("fogt", 0), hashwords(r_refdef.fogmasktable, FOGMASKTABLEWIDTH)); putf("fogp", &r_refdef.fogmasktable_start, 4);
	memcpy(r_refdef.fog_height_texturename, CHANCE(30) ? "\0\0\0" : "fog", 4); r_texture_fogheighttexture = anytexture();
	R_BuildFogHeightTexture(); puts4("fogh", r_refdef.fog_height_tablesize, ptr(r_refdef.fog_height_table1d), ptr(r_refdef.fog_height_table2d), ptr(r_texture_fogheighttexture));
	r_refdef.fog_height_table1d = r_refdef.fog_height_table2d = NULL;
}

static void views(void)
{
	anyview();
	switch (rnd(3))
	{
	case 0: R_SetupView(CHANCE(80), CHANCE(50), NULL, NULL, rnd(50), rnd(50), rnd(1000), rnd(1000)); break;
	case 1: R_RenderView_UpdateViewVectors(); break;
	case 2: R_Main_ResizeViewCache(); put_viewcache(); break;
	}
	put(TAG("view", 0), viewhash());
}

static void targets(void)
{
	static const textype_t types[] = {TEXTYPE_UNUSED, TEXTYPE_COLORBUFFER, TEXTYPE_COLORBUFFER16F};
	int i, n = rnd(12);
	for (i = 0;i < n;i++)
	{
		uint64_t before = counts[N_TARGETS];
		if (CHANCE(20)) host.realtime += rnd(100) * 0.005;
		if (CHANCE(10)) R_RenderTarget_FreeUnused(CHANCE(10));
		else put_target("targ", R_RenderTarget_Get(64 << rnd(2), 64 << rnd(2), CHANCE(50) ? TEXTYPE_UNUSED : TEXTYPE_DEPTHBUFFER24STENCIL8, CHANCE(50), types[rnd(3)], types[rnd(2)], CHANCE(80) ? 0 : types[rnd(3)], CHANCE(80) ? 0 : types[rnd(3)]));
		if (counts[N_TARGETS] == before) counts[N_REUSED]++;
	}
}

static void waterplanes(void)
{
	static const int kinds[] = {MATERIALFLAG_WATERSHADER, MATERIALFLAG_REFLECTION, MATERIALFLAG_REFRACTION, MATERIALFLAG_REFRACTION | MATERIALFLAG_REFLECTION, MATERIALFLAG_CAMERA, MATERIALFLAG_CAMERA | MATERIALFLAG_REFRACTION, MATERIALFLAG_WALL};
	int i;
	uint64_t cvars = counts[N_CVAR];
	r_fb.water.numwaterplanes = rnd(CHANCE(80) ? 4 : MAX_WATERPLANES + 1);
	for (i = 0;i < r_fb.water.numwaterplanes;i++)
	{
		r_waterstate_waterplane_t *p = r_fb.water.waterplanes + i;
		vec3_t center;
		memset(p, 0, sizeof(*p));
		p->rt_camera = (r_rendertarget_t *)(size_t)1; // from the last frame
		p->materialflags = kinds[rnd(COUNT(kinds))]; p->camera_entity = CHANCE(50) ? 0 : MAX_EDICTS + rnd(100);
		rndv(p->plane.normal, 4); PlaneClassify(&p->plane); rndv(p->mins, 6); rndv(center, 3);
		if (CHANCE(70)) test_planepvs(p, center);
		if (CHANCE(20)) test_planepvs(p, center);
	}
	if (!r_refdef.scene.worldmodel || !r_refdef.scene.worldmodel->brush.num_pvsclusterbytes || !r_refdef.scene.worldmodel->brush.FatPVS) r_refdef.viewcache.world_pvsbits = NULL;
	else r_refdef.viewcache.world_pvsbits = (unsigned char *)Mem_Alloc(NULL, r_refdef.scene.worldmodel->brush.num_pvsclusterbytes);
	if (r_refdef.viewcache.world_pvsbits || !r_refdef.scene.worldmodel || !r_refdef.scene.worldmodel->brush.num_pvsclusterbytes)
		R_Water_ProcessPlanes(rnd(3), anytexture(), anytexture(), rnd(10), rnd(10), rnd(1000), rnd(1000));
	if (counts[N_CVAR] != cvars && r_water.integer == 0) counts[N_FAILED]++;
	put(TAG("view", 0), viewhash()); put_viewcache();
}

static void put_decals(const entity_render_t *ent)
{
	const decalsystem_t *d = &ent->decalsystem;
	int n = d->numdecals;
	puts4("deca", ptr(ent), ptr(d->model), d->maxdecals, n); put(TAG("dect", 0), hash(&d->lastupdatetime, 8));
	if (!d->decals) return;
	puts4("decp", ptr(d->decals), ptr(d->element3i), ptr(d->element3s), ptr(d->vertex3f));
	puts4("decd", hashwords(d->decals, n * sizeof(tridecal_t) / 4), hashwords(d->vertex3f, d->maxdecals * 9), hashwords(d->texcoord2f, d->maxdecals * 6), hashwords(d->color4f, d->maxdecals * 12));
	puts4("dece", hashwords(d->element3i, d->maxdecals * 3), d->element3s ? hash(d->element3s, d->maxdecals * 6) : 0, 0, 0);
}
static void decals(void)
{
	int i, j, n = 1 + rnd(4), some = 1 + rnd(8);
	r_refdef.scene.numentities = rnd(10); r_refdef.fogplaneviewabove = CHANCE(50); r_refdef.scene.worldmodel = world->model; R_Main_ResizeViewCache();
	particleframe.base = anytexture();
	rndv(rsurface.localvieworigin, 3); rndv(rsurface.fogplane, 4); rsurface.fogheightfade = rndf(); rsurface.fogplaneviewdist = rndf(); rsurface.fogmasktabledistmultiplier = rnd(1000); rsurface.basepolygonfactor = rndf(); rsurface.basepolygonoffset = rndf();
	rndv(r_refdef.fogmasktable, FOGMASKTABLEWIDTH); rndv(r_refdef.view.origin, 3);
	for (j = 0;j < world->model->num_surfaces;j++) r_refdef.viewcache.world_surfacevisible[j] = CHANCE(70);
	for (i = -1;i < 10;i++)
	{
		entity_render_t *ent = i < 0 ? world : entities[i];
		if (CHANCE(30) && i >= 0) ent->model = CHANCE(10) ? NULL : models[rnd(COUNT(models))];
		ent->allowdecals = CHANCE(90); ent->alpha = CHANCE(90) ? 1 : rnd(100) * 0.01f; ent->flags = CHANCE(80) ? 0 : 1 << rnd(24); ent->shadertime = rndf(); ent->scale = 0.25f * (1 + rnd(8));
		Matrix4x4_CreateFromQuakeEntity(&ent->matrix, rndf(), rndf(), rndf(), CHANCE(50) ? 0 : rndf() * 90, CHANCE(50) ? 0 : rndf() * 90, CHANCE(70) ? 0 : rndf() * 90, ent->scale); Matrix4x4_Invert_Simple(&ent->inversematrix, &ent->matrix);
		rndv(ent->mins, 3); rndv(ent->maxs, 3); if (CHANCE(60)) { VectorSet(ent->mins, -99, -99, -99); VectorSet(ent->maxs, 99, 99, 99); }
	}
	for (i = 0;i < n;i++)
	{
		int spawned = 0;
		for (j = rnd(some);j > 0;j--)
		{
			vec3_t origin, normal;
			rndv(origin, 3); if (CHANCE(20)) VectorScale(origin, 1000, origin);
			if (CHANCE(20)) VectorSet(normal, 0, 0, (int)rnd(3) - 1); else rndv(normal, 3);
			R_DecalSystem_SplatEntities(origin, normal, rndf(), rndf(), rndf(), CHANCE(70) ? 1 : rndf(), rndf(), rndf(), rndf(), rndf(), CHANCE(90) ? 0.25f * (1 + rnd(20)) : rnd(3) * 1e3f);
		}
		if (CHANCE(20)) cl.decalsequence = CHANCE(50) ? rnd(5) : cl.decalsequence + rnd(6000);
		R_DecalSystem_ApplySplatEntitiesQueue(); put(TAG("dseq", cl.decalsequence), r_decalsystem_numqueued);
		for (j = -1;j < 10;j++)
		{
			entity_render_t *ent = j < 0 ? world : entities[j];
			put_decals(ent); spawned += ent->decalsystem.numdecals;
			if (CHANCE(60)) { int before = ent->decalsystem.numdecals; R_DrawModelDecals_FadeEntity(ent); put_decals(ent); counts[N_DECALSFADED] += before != ent->decalsystem.numdecals; }
			if (CHANCE(60)) { uint64_t before = counts[N_QUADS]; R_DrawModelDecals_Entity(ent); put_decals(ent); counts[N_DECALSDRAWN] += before != counts[N_QUADS]; }
		}
		counts[N_DECALS] += spawned;
		r_refdef.scene.time += rnd(100) * (CHANCE(80) ? 0.01 : 1);
		if (CHANCE(20)) { entity_render_t *ent = entities[rnd(10)]; ent->model = models[rnd(COUNT(models))]; }
	}
}

/// the order of a real frame
static void wholeframe(void)
{
	int w = r_refdef.view.width, h = r_refdef.view.height;
	qbool trivial;
	anyview(); w = r_refdef.view.width; h = r_refdef.view.height;
	if (CHANCE(80)) host.realtime += rnd(100) * 0.001;
	R_Bloom_StartFrame(); put_fb(); put(TAG("fps ", 0), fbits(viewscalefpsadjusted));
	trivial = R_BlendView_IsTrivial(CHANCE(50) ? w : r_fb.rt_screen->texturewidth, CHANCE(50) ? h : r_fb.rt_screen->textureheight, w, h);
	put(TAG("triv", 0), trivial); counts[N_TRIVIAL] += trivial;
	R_Water_StartFrame(r_fb.rt_screen->texturewidth, r_fb.rt_screen->textureheight); put_fb();
	R_Main_ResizeViewCache();
	if (CHANCE(60)) { waterplanes(); put_fb(); }
	R_MotionBlurView(rnd(3), anytexture(), anytexture(), rnd(10), rnd(10), w, h); put(TAG("mblu", 0), fbits(cl.motionbluralpha)); put_fb();
	if (CHANCE(80)) { R_BlendView(anytexture(), rnd(3), anytexture(), anytexture(), rnd(10), rnd(10), w, h); put_fb(); put_program(); }
	R_RenderTarget_FreeUnused(CHANCE(2));
}

static void makemesh(model_t *m)
{
	static texture_t *textures;
	surfmesh_t *mesh = &m->surfmesh;
	int i;
	mesh->num_vertices = 3 + rnd(60); mesh->num_triangles = 1 + rnd(80); mesh->isanimated = CHANCE(30);
	mesh->data_vertex3f = (float *)test_alloc(mesh->num_vertices * sizeof(float[3])); mesh->data_normal3f = (float *)test_alloc(mesh->num_vertices * sizeof(float[3])); mesh->data_element3i = (int *)test_alloc(mesh->num_triangles * sizeof(int[3]));
	rndv(mesh->data_vertex3f, mesh->num_vertices * 3); rndv(mesh->data_normal3f, mesh->num_vertices * 3);
	for (i = 0;i < mesh->num_triangles * 3;i++) mesh->data_element3i[i] = rnd(mesh->num_vertices);
	m->render_bih.numleafs = CHANCE(40); m->collision_bih.numleafs = CHANCE(40); m->brush.data_leafs = CHANCE(70) ? (mleaf_t *)m : NULL;
	textures = (texture_t *)test_alloc(4 * sizeof(texture_t));
	textures[1].currentmaterialflags = MATERIALFLAG_WALL; textures[2].currentmaterialflags = 1 << rnd(24); textures[3].surfaceflags = 1 << rnd(8);
	for (i = 0;i < m->num_surfaces;i++)
	{
		msurface_t *surface = m->data_surfaces + i;
		surface->texture = CHANCE(5) ? NULL : textures + (CHANCE(80) ? rnd(2) : 2 + rnd(2));
		surface->num_firsttriangle = rnd(mesh->num_triangles); surface->num_triangles = rnd(mesh->num_triangles - surface->num_firsttriangle + 1); if (surface->num_triangles > 5) surface->num_triangles = rnd(5);
		rndv(surface->mins, 3); rndv(surface->maxs, 3); if (CHANCE(70)) { VectorSet(surface->mins, -9, -9, -9); VectorSet(surface->maxs, 9, 9, 9); }
	}
}
static void makemodel(model_t *m)
{
	int i, n, start, end;
	m->num_surfaces = n = benchsurfaces ? benchsurfaces : 1 + rnd(CHANCE(80) ? 40 : 2000);
	start = benchsurfaces || CHANCE(60) ? 0 : rnd(n); end = benchsurfaces || CHANCE(60) ? n : CHANCE(10) ? start : start + rnd(n - start + 1);
	m->submodelsurfaces_start = start; m->submodelsurfaces_end = end;
	m->data_surfaces = (msurface_t *)test_alloc(n * sizeof(msurface_t));
	m->modelsurfaces_sorted = (int *)test_alloc(n * sizeof(int));
	for (i = 0;i < n;i++) { m->modelsurfaces_sorted[i] = i; }
	makemesh(m);
	// normally sorted within the submodel
	if (benchsurfaces || CHANCE(85)) { for (i = end - 1;i > start;i--) { int j = start + rnd(i - start + 1), t = m->modelsurfaces_sorted[i]; m->modelsurfaces_sorted[i] = m->modelsurfaces_sorted[j]; m->modelsurfaces_sorted[j] = t; } }
	else for (i = 0;i < n;i++) m->modelsurfaces_sorted[i] = rnd(n);
	m->wantnormals = rnd(2); m->wanttangents = rnd(2);
	m->Draw = CHANCE(80) ? test_draw : NULL; m->DrawSky = CHANCE(50) ? test_drawsky : NULL; m->DrawDepth = CHANCE(80) ? test_drawdepth : NULL; m->DrawDebug = CHANCE(80) ? test_drawdebug : NULL; m->DrawAddWaterPlanes = CHANCE(50) ? test_drawwater : NULL;
	m->brush.num_leafs = rnd(50); m->brush.num_pvsclusterbytes = CHANCE(80) ? 1 + rnd(100) : 0; m->brush.FatPVS = CHANCE(80) ? test_fatpvs : NULL; m->brush.PointInLeaf = CHANCE(80) ? test_pointinleaf : NULL;
	if (CHANCE(60))
	{
		m->brushq1.lightmapupdateflags = (unsigned char *)test_alloc(n);
		m->brushq1.num_lightstyles = rnd(6);
		m->brushq1.data_lightstyleinfo = (model_brush_lightstyleinfo_t *)test_alloc(6 * sizeof(model_brush_lightstyleinfo_t));
		for (i = 0;i < m->brushq1.num_lightstyles;i++)
		{
			model_brush_lightstyleinfo_t *s = m->brushq1.data_lightstyleinfo + i;
			int j;
			s->style = rnd(MAX_LIGHTSTYLES); s->value = rnd(3) * 100; s->numsurfaces = rnd(20); s->surfacelist = (int *)test_alloc(20 * sizeof(int));
			for (j = 0;j < 20;j++) s->surfacelist[j] = rnd(n);
		}
	}
}

static void reset(uint64_t seed, unsigned char *memory, size_t size)
{
	int i;
	scene = seed;
	rng = seed * 0x9E3779B97F4A7C15ull | 1; rng2 = seed * 0xD6E8FEB86659FD93ull | 1; srand((unsigned int)seed);
	r_decalsystem_numqueued = 0;
	arena = memory; arena_max = size; arena_used = 64; log_used = 0; numtextures = 0; numprograms = 0; currentprogram = 0;
	memset(counts, 0, sizeof(counts)); memset(&rsurface, 0, sizeof(rsurface)); memset(&r_refdef, 0, sizeof(r_refdef)); memset(&vid, 0, sizeof(vid)); memset(&cl, 0, sizeof(cl)); memset(&host, 0, sizeof(host)); memset(&r_fb, 0, sizeof(r_fb));
	memset(r_glsl_permutationhash, 0, sizeof(r_glsl_permutationhash)); r_glsl_permutation = NULL;
	r_maxsurfacelist = 0; r_surfacelist = NULL; viewscalefpsadjusted = 1; host.realtime = 1;
	if (!uniforms) uniforms = (uint32_t (*)[UNIFORMS][16])calloc(PROGRAMS, sizeof(*uniforms));
	memset(uniforms[0], 0, sizeof(uniforms[0]));
	Mem_ExpandableArray_NewArray(&r_glsl_permutationarray, NULL, 3072, 256); // the records are larger with the port, but what comes after them has to be at the same place
	Mem_ExpandableArray_NewArray(&r_fb.rendertargets, NULL, sizeof(r_rendertarget_t), CHANCE(50) ? 128 : 3);
	for (i = 0;i < COUNT(switches);i++) set(switches[i], 0);
	for (i = 0;i < COUNT(numbers);i++) set(numbers[i].var, numbers[i].value);
	broken = CHANCE(50) ? 0 : CHANCE(80) ? 30 : 90; nomemory = CHANCE(80) ? 0 : 20;
	leaf = (mleaf_t *)test_alloc(sizeof(*leaf));
	for (i = 0;i < COUNT(models);i++) { models[i] = (model_t *)test_alloc(sizeof(model_t)); makemodel(models[i]); benchsurfaces = 0; }
	for (i = 0;i < ENTITIES;i++) entities[i] = (entity_render_t *)test_alloc(sizeof(entity_render_t));
	for (i = 0;i < ENTITIES;i++) entities[i]->model = CHANCE(10) ? NULL : models[rnd(COUNT(models))];
	world = (entity_render_t *)test_alloc(sizeof(entity_render_t)); world->model = models[0];
	r_refdef.scene.worldentity = world; r_refdef.scene.entities = entities; r_refdef.scene.numentities = rnd(ENTITIES + 1);
	anystate(); anycvars(); anyview();
}

/// one random scene; the log and the arena are what can be compared
void TEST_NAME(run)(uint64_t seed, unsigned char *memory, size_t size, uint64_t *log, size_t logsize, test_result_t *result)
{
	int i, n;
	fast = false;
	test_log = log; log_max = logsize;
	reset(seed, memory, size);
	for (i = 0, n = 1 + rnd(12);i < n;i++)
	{
		int j;
		if (CHANCE(60)) anystate();
		if (CHANCE(60)) anycvars();
		switch (rnd(13))
		{
		case 12: put(TAG("TABL", 0), 0); tables(); break;
		case 10: case 11: put(TAG("DECA", 0), 0); decals(); break;
		case 0: case 1: put(TAG("PROG", 0), 0); programs(); break;
		case 2: case 3: put(TAG("ENTI", 0), 0); entityloops(); break;
		case 4: put(TAG("IRIS", 0), 0); iris(); break;
		case 5: put(TAG("SURF", 0), 0); surfaces(); break;
		case 6: put(TAG("VIEW", 0), 0); views(); break;
		case 7: put(TAG("TARG", 0), 0); targets(); break;
		default: put(TAG("FRAM", 0), 0); wholeframe(); break;
		}
		for (j = 0;j < r_stat_count;j++) if (r_refdef.stats[j]) put(TAG("stat", j), r_refdef.stats[j]);
	}
	result->words = log_used; result->used = arena_used; memcpy(result->counts, counts, sizeof(counts));
}

#include <time.h>
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec * 1e-9; }

/// `what`: see tests/rmain2_diff.rs. Other data every round, but the same for both sides. Returns the seconds without
/// making the data.
double TEST_NAME(bench)(int what, uint64_t round, unsigned char *memory, size_t size, uint64_t *log, size_t logsize)
{
	static uint32_t choice[4096];
	double start;
	int i, j;
	fast = false; test_log = log; log_max = logsize;
	benchsurfaces = what == 3 ? 20000 : what == 6 ? 500 : 0;
	reset(round * 7919 + 13, memory, size);
	broken = nomemory = 0;
	for (i = 0;i < COUNT(switches);i++) set(switches[i], 0);
	for (i = 0;i < COUNT(numbers);i++) set(numbers[i].var, numbers[i].value);
	set(&cl_decals_models, 1); stereo = stereomasking = false; vid.maxtexturesize_2d = 16384; vid.renderpath = RENDERPATH_GL32;
	r_refdef.scene.worldmodel = world->model; r_refdef.scene.numentities = ENTITIES; r_refdef.scene.lightmapintensity = 1; r_refdef.fogenabled = false;
	R_Main_ResizeViewCache();
	for (i = 0;i < ENTITIES;i++) { r_refdef.viewcache.entityvisible[i] = CHANCE(40); entities[i]->allowdecals = true; entities[i]->alpha = entities[i]->scale = 1; entities[i]->matrix = entities[i]->inversematrix = identitymatrix; rndv(entities[i]->mins, 3); for (j = 0;j < 3;j++) entities[i]->maxs[j] = entities[i]->mins[j] + 1; }
	world->allowdecals = true; world->alpha = world->scale = 1; world->matrix = world->inversematrix = identitymatrix; particleframe.base = anytexture();
	for (i = 0;i < COUNT(choice);i++) choice[i] = rnd(1 << 30);
	switch (what)
	{
	case 0:
		for (i = 0;i < 64;i++) R_SetupShader_Generic((rtexture_t *)(size_t)(i & 1), i & 2, i & 4, i & 8), R_SetupShader_DepthOrShadow(i & 1, i & 2, false);
		fast = true; start = now();
		for (i = 0;i < 1000;i++) { uint32_t c = choice[i]; if (c & 48) R_SetupShader_Generic((rtexture_t *)(size_t)(c >> 8 & 3), c & 2, c & 4, c & 8); else R_SetupShader_DepthOrShadow(c & 1, c & 2, false); }
		return now() - start;
	case 1:
		for (i = 0;i < 32;i++) R_SetupShader_SetPermutationGLSL(choice[i] >> 8 & 3, choice[i] & 255);
		fast = true; start = now();
		for (i = 32;i < 1032;i++) { uint32_t c = choice[choice[i] & 31]; R_SetupShader_SetPermutationGLSL(c >> 8 & 3, c & 255); }
		return now() - start;
	case 2:
		fast = true; start = now();
		for (i = 0;i < 10;i++) R_DrawModels();
		return now() - start;
	case 3:
		for (i = 0;i < world->model->num_surfaces;i++) r_refdef.viewcache.world_surfacevisible[i] = CHANCE(15);
		R_DrawModelSurfaces(world, false, true, false, false, false, false);
		fast = true; start = now();
		for (i = 0;i < 5;i++) R_DrawModelSurfaces(world, false, true, i & 1, false, false, false);
		return now() - start;
	case 4:
		fast = true; start = now();
		for (i = 0;i < 1000;i++) { r_refdef.view.matrix.m[0][3] = choice[i] & 1023; R_RenderView_UpdateViewVectors(); R_SetupView(true, 1, NULL, NULL, 0, 0, 1920, 1080); }
		return now() - start;
	case 5: // bloom and what goes with it
		set(&r_bloom, 1); set(&r_glsl_postprocess, 1); r_refdef.view.width = 1920; r_refdef.view.height = 1080;
		for (i = 0;i < 2;i++) { R_Bloom_StartFrame(); R_MotionBlurView(1, NULL, NULL, 0, 0, 1920, 1080); R_BlendView(r_fb.rt_screen->colortexture[0], 0, NULL, NULL, 0, 0, 1920, 1080); R_RenderTarget_FreeUnused(false); host.realtime += 0.01; }
		start = now(); fast = true;
		for (i = 0;i < 100;i++) { R_Bloom_StartFrame(); R_MotionBlurView(1, NULL, NULL, 0, 0, 1920, 1080); R_BlendView(r_fb.rt_screen->colortexture[0], 0, NULL, NULL, 0, 0, 1920, 1080); R_RenderTarget_FreeUnused(false); host.realtime += 0.01; }
		return now() - start;
	case 6:
	case 7:
		for (i = 0;i < 64;i++) { vec3_t o, d; rndv(o, 3); rndv(d, 3); R_DecalSystem_SplatEntities(o, d, 1, 1, 1, 1, 0, 0, 1, 1, 0.5f + rnd(8) * 0.125f); }
		r_refdef.scene.time = 1; fast = what == 6; start = now(); // new arrays of decals are from calloc then
		R_DecalSystem_ApplySplatEntitiesQueue();
		if (what == 6) { start = now() - start; for (i = -1;i < ENTITIES;i++) R_DecalSystem_Reset(i < 0 ? &world->decalsystem : &entities[i]->decalsystem); return start; }
		for (i = 0;i < world->model->num_surfaces;i++) r_refdef.viewcache.world_surfacevisible[i] = 1;
		fast = true; start = now();
		for (i = 0;i < 5;i++) { r_refdef.scene.time += 0.01; for (j = -1;j < ENTITIES;j++) { entity_render_t *e = j < 0 ? world : entities[j]; R_DrawModelDecals_FadeEntity(e); R_DrawModelDecals_Entity(e); } }
		return now() - start;
	case 8:
		fast = true; memcpy(r_refdef.fog_height_texturename, "fog", 4); start = now();
		R_BuildFogHeightTexture();
		return now() - start;
	case 9:
		fast = true; start = now();
		R_BuildNormalizationCube();
		return now() - start;
	case 10:
		fast = true; r_refdef.fog_alpha = 1; r_refdef.fogrange = 1000 + rnd(5000); r_refdef.fog_density = 0.5f; start = now();
		R_BuildFogTexture();
		return now() - start;
	case 11:
		fast = true; start = now();
		R_SortEntities();
		return now() - start;
	}
	return 0;
}
