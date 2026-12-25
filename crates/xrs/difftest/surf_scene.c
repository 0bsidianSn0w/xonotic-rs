// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// The engine around the slices of gl_rsurf.c that difftest/surf.rs cuts out: a random world (BSP tree, leafs with
// portals, surfaces, triangles, lightmaps) made from a seed. Everything the slices call goes to a log. It is compiled
// into the original C and into the port, which run one after the other in the same memory (the arena), so that their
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
enum { N_LEAFS, N_PORTALS, N_SEE, N_LIT, N_SHADOW, N_LITSURFACES, N_RETRY, N_BIH, N_PORTALVIS, N_WATER, N_BATCH, N_LIGHTING, N_TRANSPARENT, N_LIGHTMAP, N_STAINED, N_NAN };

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
/// a float from a to b, often a whole number so that things touch exactly
static float range(float a, float b) { float f = a + (b - a) * (rnd(1 << 24) * (1.0f / 16777216.0f)); return CHANCE(40) ? (float)(int)f : f; }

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
	return (uint64_t)(size_t)p; // handles
}
static uint32_t fbits(float f) { uint32_t u; memcpy(&u, &f, 4); return f != f ? 0x7fc00000 : u; }
static void putf(const char *tag, const float *v, int n) { int i; if (fast) return; for (i = 0;i < n;i++) put(TAG(tag, i), fbits(v[i])); }
static void puts4(const char *tag, uint64_t a, uint64_t b, uint64_t c, uint64_t d) { if (fast) return; put(TAG(tag, 0), a); put(TAG(tag, 1), b); put(TAG(tag, 2), c); put(TAG(tag, 3), d); }
static uint64_t hash(const void *data, size_t size)
{
	const unsigned char *b = (const unsigned char *)data;
	uint64_t h = size;
	while (size--) h = (h ^ *b++) * 0x100000001B3ull;
	return h;
}

// memory that both sides share, never used twice in a scene; the test clears it
static void *test_alloc(size_t size)
{
	void *p;
	size = (size + 63) & ~(size_t)63;
	if (arena_used + size > arena_max) abort();
	p = arena + arena_used;
	arena_used += size;
	return p;
}
#define NEW(type, n) ((type *)test_alloc((n) * sizeof(type)))
// The engine's memory isn't compared: the leaf tables come from Mem_Alloc here and from xrs_mem_alloc in the port, and
// the lightmap buffer has unused parts.
#undef Mem_Alloc
#define Mem_Alloc(pool, size) calloc(1, size)
#undef Mem_Free
#define Mem_Free(p) free(p)

// variables of the engine
rsurfacestate_t rsurface;
r_refdef_t r_refdef;
r_framebufferstate_t r_fb;
host_static_t host;
viddef_t vid;
client_state_t cl;
client_static_t cls;
svbsp_t r_svbsp;
mempool_t *r_main_mempool;
rtexture_t *r_texture_blanknormalmap = (rtexture_t *)77;
rtlight_t *r_shadow_compilingrtlight;
qbool r_shadow_usingdeferredprepass;
cvar_t r_trippy, r_novis, r_nearclip, r_shadow_sortsurfaces, r_shadow_frontsidecasting, r_shadow_realtime_world_compileportalculling, r_shadow_realtime_dlight_portalculling,
	r_shadow_realtime_world_compilesvbsp, r_shadow_realtime_dlight_svbspculling, r_shadow_usebihculling, developer_extra, r_transparent_sortsurfacesbynearest, vid_sRGB, vid_sRGB_fallback, r_q1bsp_lightmap_updates_combine;
static void set(cvar_t *c, float value) { c->value = value; c->integer = (int)value; }

// functions of the engine
qbool R_CanSeeBox(int numsamples, vec_t eyejitter, vec_t entboxenlarge, vec_t entboxexpand, vec_t pad, vec3_t eye, vec3_t entboxmins, vec3_t entboxmaxs)
{
	float f[4] = {eyejitter, entboxenlarge, entboxexpand, pad};
	put(TAG("cans", numsamples), 0); putf("canf", f, 4); putf("cane", eye, 3); putf("canm", entboxmins, 3); putf("canx", entboxmaxs, 3);
	counts[N_SEE]++;
	return rnd2(3) != 0;
}
/// what was asked for last: the real one does nothing for the same texture, so the port may ask less often
static texture_t *currenttexture;
texture_t *R_GetCurrentTexture(texture_t *t)
{
	if (t != currenttexture) put(TAG("curt", 0), ptr(t));
	currenttexture = t;
	return t->currentframe;
}
void RSurf_ActiveModelEntity(const entity_render_t *ent, qbool wantnormals, qbool wanttangents, qbool prepass)
{
	puts4("acti", ptr(ent), wantnormals, wanttangents, prepass);
	rsurface.entity = (entity_render_t *)ent;
	currenttexture = NULL;
}
void R_Water_AddWaterPlane(msurface_t *surface, int entno) { puts4("watr", ptr(surface), entno, 0, 0); counts[N_WATER]++; }
void *R_FrameData_Alloc(size_t size) { put(TAG("fram", 0), size); return test_alloc(size); }
void R_FrameData_SetMark(void) { put(TAG("mark", 0), 0); }
void R_FrameData_ReturnToMark(void) { put(TAG("mark", 1), 0); }
void Portal_Visibility(model_t *model, const vec3_t eye, int *leaflist, unsigned char *leafpvs, int *numleafspointer, int *surfacelist, unsigned char *surfacepvs, int *numsurfacespointer, const mplane_t *frustumplanes, int numfrustumplanes, int exact, const float *boxmins, const float *boxmaxs, float *updateleafsmins, float *updateleafsmaxs, unsigned char *shadowtrispvs, unsigned char *lighttrispvs, unsigned char *visitingleafpvs)
{
	int i, n = rnd2(10);
	puts4("por1", ptr(model), ptr(leaflist), ptr(leafpvs), *numleafspointer); puts4("por2", ptr(surfacelist), ptr(surfacepvs), *numsurfacespointer, ptr(frustumplanes));
	puts4("por3", numfrustumplanes, exact, ptr(shadowtrispvs), ptr(lighttrispvs)); put(TAG("por4", 0), ptr(visitingleafpvs));
	putf("pore", eye, 3); putf("porm", boxmins, 3); putf("porx", boxmaxs, 3); putf("poru", updateleafsmins, 3); putf("porv", updateleafsmaxs, 3);
	for (i = 0;i < n;i++) { surfacelist[(*numsurfacespointer)++] = rnd2(model->num_surfaces); leaflist[(*numleafspointer)++] = rnd2(model->brush.num_leafs); }
	for (i = 0;i < 3;i++) { updateleafsmins[i] -= rnd2(500); updateleafsmaxs[i] += rnd2(500); }
	counts[N_PORTALVIS]++;
}
#undef vsnprintf
void Con_DPrintf(const char *fmt, ...)
{
	char s[1024];
	va_list args;
	va_start(args, fmt); vsnprintf(s, sizeof(s), fmt, args); va_end(args);
	put(TAG("warn", 0), hash(s, strlen(s)));
}
void GL_CullFace(int state) { put(TAG("cull", 0), state); }
static void putlist(const char *tag, int n, const msurface_t **list) { int i; if (fast) return; put(TAG(tag, n), ptr(rsurface.texture)); for (i = 0;i < n;i++) put(TAG("item", i), ptr(list[i])); }
void RSurf_PrepareVerticesForBatch(int batchneed, int n, const msurface_t **list)
{
	put(TAG("need", 0), batchneed); putlist("prep", n, list);
	rsurface.batchnumvertices = rnd2(1000); rsurface.batchvertex3f = (float *)(size_t)(16 * rnd2(100)); rsurface.batchvertex3f_vertexbuffer = (r_meshbuffer_t *)(size_t)rnd2(3); rsurface.batchvertex3f_bufferoffset = rnd2(100);
	counts[N_BATCH]++;
}
void R_Mesh_PrepareVertices_Vertex3f(int n, const float *v, const r_meshbuffer_t *b, int offset) { puts4("vert", n, ptr(v), ptr(b), offset); }
void RSurf_DrawBatch(void) { put(TAG("draw", 0), 0); }
void R_Shadow_RenderLighting(int n, const msurface_t **list) { putlist("lite", n, list); counts[N_LIGHTING]++; }
static void R_Q1BSP_DrawLight_TransparentCallback(const entity_render_t *ent, const rtlight_t *rtlight, int numsurfaces, int *surfacelist) { }
void R_MeshQueue_AddTransparent(dptransparentsortcategory_t category, const vec3_t center, void (*callback)(const entity_render_t *ent, const rtlight_t *rtlight, int numsurfaces, int *surfacelist), const entity_render_t *ent, int surfacenumber, const rtlight_t *rtlight)
{
	puts4("tran", category, ptr(ent), surfacenumber, ptr(rtlight)); put(TAG("call", 0), callback == R_Q1BSP_DrawLight_TransparentCallback); putf("cent", center, 3);
	counts[N_TRANSPARENT]++;
}
void R_UpdateTexture(rtexture_t *rt, const unsigned char *data, int x, int y, int z, int width, int height, int depth, int combine)
{
	if (fast) return;
	puts4("upd1", ptr(rt), hash(data, width * height * 4), x, y); puts4("upd2", z, width, height, depth); put(TAG("upd3", 0), combine);
	counts[N_LIGHTMAP]++;
}
void Image_MakesRGBColorsFromLinear_Lightmap(unsigned char *pout, const unsigned char *pin, int n) { put(TAG("srgb", 0), n); while (n-- > 0) { pout[0] ^= 85; pout += 4; } }

// THE SLICES
#define MAXPLANES 12
static model_t *world, *otherworld;
static entity_render_t *worldentity, *otherentity;
static unsigned char *pvs, *fatpvs;
static mplane_t *frustum;
static int numtextures, worldleafs, worldnodes;
static texture_t *textures;
static float worldsize;
static qbool nulltextures;

static unsigned char *test_getpvs(model_t *model, const vec3_t p) { putf("getp", p, 3); return pvs; }
static size_t test_fatpvs(model_t *model, const vec3_t org, vec_t radius, unsigned char **buffer, mempool_t *pool, qbool merge) { putf("fatp", org, 3); puts4("fat2", fbits(radius), merge, ptr(*buffer), 0); *buffer = fatpvs; return 0; }
static mleaf_t *viewleaf;
static mleaf_t *test_pointinleaf(model_t *model, const vec3_t p) { putf("poin", p, 3); return viewleaf; }

static void anyplane(mplane_t *p, const float *through)
{
	int i;
	memset(p, 0, sizeof(*p));
	if (CHANCE(70)) p->normal[rnd(3)] = CHANCE(85) ? 1 : -1;
	else
	{
		for (i = 0;i < 3;i++) p->normal[i] = (int)rnd(201) - 100;
		if (p->normal[0] == 0 && p->normal[1] == 0) p->normal[2] = 1;
		VectorNormalize(p->normal);
	}
	p->dist = DotProduct(p->normal, through);
	PlaneClassify(p);
}

/// makes the nodes of a box, `leafs` leafs in it
static mnode_t *makenode(model_t *m, mnode_t *node, const float *mins, const float *maxs, int leafs);
static mnode_t *makechild(model_t *m, const float *mins, const float *maxs, int leafs)
{
	int i;
	mleaf_t *leaf;
	if (leafs > 1) return makenode(m, m->brush.data_nodes + m->brush.num_nodes++, mins, maxs, leafs);
	leaf = m->brush.data_leafs + m->brush.num_leafs++;
	for (i = 0;i < 3;i++) { leaf->mins[i] = mins[i] - (CHANCE(10) ? 8 : 0); leaf->maxs[i] = maxs[i] + (CHANCE(10) ? 8 : 0); }
	leaf->clusterindex = CHANCE(10) ? -1 : (int)rnd(m->brush.num_pvsclusters);
	leaf->numleafsurfaces = CHANCE(20) ? 0 : rnd(14);
	leaf->firstleafsurface = NEW(int, leaf->numleafsurfaces + 1);
	return (mnode_t *)leaf;
}
static mnode_t *makenode(model_t *m, mnode_t *node, const float *mins, const float *maxs, int leafs)
{
	mplane_t *plane = m->brush.data_planes + m->brush.num_planes++;
	float middle[3], frontmins[3], backmaxs[3];
	int i, axis, front;
	for (i = 0;i < 3;i++) middle[i] = range(mins[i] * 0.75f + maxs[i] * 0.25f, mins[i] * 0.25f + maxs[i] * 0.75f);
	for (axis = 0, i = 1;i < 3;i++) if (maxs[i] - mins[i] > maxs[axis] - mins[axis]) axis = i;
	if (CHANCE(80)) { memset(plane, 0, sizeof(*plane)); plane->normal[axis] = 1; plane->dist = middle[axis]; PlaneClassify(plane); }
	else anyplane(plane, middle);
	VectorCopy(mins, node->mins); VectorCopy(maxs, node->maxs);
	VectorCopy(mins, frontmins); VectorCopy(maxs, backmaxs);
	if (plane->type < 3) frontmins[plane->type] = backmaxs[plane->type] = plane->dist;
	node->plane = plane;
	front = leafs / 2;
	node->children[0] = makechild(m, frontmins, maxs, front);
	node->children[1] = makechild(m, mins, backmaxs, leafs - front);
	return node;
}

static void makelightmap(msurface_t *s)
{
	static const int sizes[] = {0, 15, 16, 32, 64, 64, 128, 256, 288, 100};
	msurface_lightmapinfo_t *l = s->lightmapinfo = NEW(msurface_lightmapinfo_t, 1);
	int i, j, n;
	l->texinfo = NEW(mtexinfo_t, 1);
	for (i = 0;i < 2;i++)
	{
		l->extents[i] = CHANCE(1) ? 4000 + rnd(200) : sizes[rnd(COUNT(sizes))]; l->lightmaporigin[i] = rnd(1000);
		if (l->extents[i] >= 4000) l->extents[0] = l->extents[i], l->extents[1] = 32;
	}
	for (i = 0;i < 2;i++)
	{
		if (CHANCE(80)) l->texinfo->vecs[i][(i + rnd(2)) % 3] = CHANCE(80) ? 1 : -1; else for (j = 0;j < 3;j++) l->texinfo->vecs[i][j] = range(-2, 2);
		l->texinfo->vecs[i][3] = range(-100, 100);
		l->texturemins[i] = (int)(DotProduct(s->mins, l->texinfo->vecs[i])) & ~15;
	}
	for (i = 0;i < MAXLIGHTMAPS;i++) l->styles[i] = CHANCE(40) ? 255 : rnd(255);
	n = ((l->extents[0] >> 4) + 1) * ((l->extents[1] >> 4) + 1) * 3;
	if (CHANCE(90)) { l->samples = NEW(unsigned char, n * MAXLIGHTMAPS); for (i = 0;i < n * MAXLIGHTMAPS;i++) l->samples[i] = CHANCE(5) ? 255 : rnd(256); }
	if (CHANCE(80)) { l->nmapsamples = NEW(unsigned char, n * MAXLIGHTMAPS); for (i = 0;i < n * MAXLIGHTMAPS;i++) l->nmapsamples[i] = CHANCE(5) ? 128 : rnd(256); }
	if (CHANCE(80)) { l->stainsamples = NEW(unsigned char, n); memset(l->stainsamples, 255, n); if (CHANCE(20)) for (i = 0;i < n;i++) l->stainsamples[i] = rnd(256); }
	s->lightmaptexture = (rtexture_t *)(size_t)(100 + rnd(5)); s->deluxemaptexture = CHANCE(30) ? r_texture_blanknormalmap : (rtexture_t *)(size_t)(200 + rnd(5));
}

extern int C_BIH_Build(bih_t *bih, int numleafs, bih_leaf_t *leafs, int maxnodes, bih_node_t *nodes, int *temp_leafsort, int *temp_leafsortscratch);
static void makebih(model_t *m)
{
	int i, j, k, n = m->surfmesh.num_triangles;
	bih_leaf_t *leafs = NEW(bih_leaf_t, n + 1);
	for (i = 0;i < m->num_surfaces;i++)
	{
		const msurface_t *s = m->data_surfaces + i;
		for (j = s->num_firsttriangle;j < s->num_firsttriangle + s->num_triangles;j++)
		{
			bih_leaf_t *l = leafs + j;
			const int *e = m->surfmesh.data_element3i + j * 3;
			l->type = CHANCE(3) ? BIH_COLLISIONTRIANGLE : BIH_RENDERTRIANGLE;
			l->surfaceindex = i; l->itemindex = j;
			for (k = 0;k < 3;k++)
			{
				const float *a = m->surfmesh.data_vertex3f + e[0] * 3, *b = m->surfmesh.data_vertex3f + e[1] * 3, *c = m->surfmesh.data_vertex3f + e[2] * 3;
				l->mins[k] = min(a[k], min(b[k], c[k])) - 1;
				l->maxs[k] = max(a[k], max(b[k], c[k])) + 1;
			}
		}
	}
	C_BIH_Build(&m->render_bih, n, leafs, n + 1, NEW(bih_node_t, n + 1), NEW(int, n + 1), NEW(int, n + 1));
}

static int kinds_flags(int i)
{
	static const int kinds[] = {
		MATERIALFLAG_WALL, MATERIALFLAG_WALL, MATERIALFLAG_WALL, MATERIALFLAG_WALL | MATERIALFLAG_NOSHADOW, MATERIALFLAG_WALL | MATERIALFLAG_NOCULLFACE, MATERIALFLAG_WALL | MATERIALFLAG_ALPHA | MATERIALFLAG_BLENDED,
		MATERIALFLAG_SKY | MATERIALFLAG_NOSHADOW, MATERIALFLAG_WALL | MATERIALFLAG_NORTLIGHT, MATERIALFLAG_WALL | MATERIALFLAG_WATERSHADER, MATERIALFLAG_WALL | MATERIALFLAG_REFLECTION | MATERIALFLAG_NOCULLFACE,
		MATERIALFLAG_WALL | MATERIALFLAG_NODEPTHTEST, MATERIALFLAG_WALL | MATERIALFLAG_CAMERA, MATERIALFLAG_WALL | MATERIALFLAG_REFRACTION | MATERIALFLAG_BLENDED};
	return kinds[i % COUNT(kinds)];
}

static model_t *makeworld(int leafs, int surfaces, qbool lightmaps)
{
	model_t *m = NEW(model_t, 1);
	mleaf_t *leaf;
	float mins[3], maxs[3];
	int i, j, k, n;
	m->num_surfaces = surfaces;
	m->submodelsurfaces_end = surfaces - rnd(surfaces / 8 + 1); m->submodelsurfaces_start = rnd(m->submodelsurfaces_end / 8 + 1);
	m->data_surfaces = NEW(msurface_t, surfaces);
	m->surfmesh.data_vertex3f = NEW(float, surfaces * 10 * 3);
	m->surfmesh.data_element3i = NEW(int, surfaces * 10 * 3);
	for (i = 0;i < surfaces;i++)
	{
		msurface_t *s = m->data_surfaces + i;
		float *v, center[3], size = CHANCE(10) ? 600 : range(8, 200);
		int triangles = CHANCE(3) ? 0 : 1 + rnd(9);
		s->num_firsttriangle = m->surfmesh.num_triangles; s->num_triangles = triangles;
		s->num_firstvertex = m->surfmesh.num_vertices; s->num_vertices = 3 + rnd(7);
		s->texture = i && nulltextures && CHANCE(5) ? NULL : textures + (CHANCE(50) ? i * numtextures / surfaces : (int)rnd(numtextures));
		for (j = 0;j < 3;j++) center[j] = range(-worldsize, worldsize);
		k = rnd(3);
		for (j = 0;j < s->num_vertices;j++)
		{
			v = m->surfmesh.data_vertex3f + (s->num_firstvertex + j) * 3;
			for (n = 0;n < 3;n++) v[n] = center[n] + (n == k ? 0 : range(-size, size));
			if (!j) { VectorCopy(v, s->mins); VectorCopy(v, s->maxs); }
			for (n = 0;n < 3;n++) { s->mins[n] = min(s->mins[n], v[n]); s->maxs[n] = max(s->maxs[n], v[n]); }
		}
		for (j = 0;j < triangles * 3;j++) m->surfmesh.data_element3i[s->num_firsttriangle * 3 + j] = s->num_firstvertex + rnd(s->num_vertices);
		if (CHANCE(20)) for (n = 0;n < 3;n++) { s->mins[n] -= 1; s->maxs[n] += 1; }
		m->surfmesh.num_triangles += triangles; m->surfmesh.num_vertices += s->num_vertices;
		if (lightmaps) makelightmap(s);
	}
	m->brush.num_pvsclusters = 1 + rnd(leafs); m->brush.num_pvsclusterbytes = (m->brush.num_pvsclusters + 7) >> 3;
	m->brush.data_planes = NEW(mplane_t, leafs); m->brush.data_nodes = NEW(mnode_t, leafs); m->brush.data_leafs = NEW(mleaf_t, leafs);
	for (i = 0;i < 3;i++) { mins[i] = -worldsize; maxs[i] = worldsize; }
	VectorCopy(mins, m->normalmins); VectorCopy(maxs, m->normalmaxs);
	if (leafs == 1) makechild(m, mins, maxs, 1), m->brush.data_nodes = (mnode_t *)m->brush.data_leafs;
	else makenode(m, m->brush.data_nodes + m->brush.num_nodes++, mins, maxs, leafs);
	for (i = 0;i < m->brush.num_nodes;i++) { mnode_t *node = m->brush.data_nodes + i; node->firstsurface = rnd(surfaces); k = rnd(5); node->numsurfaces = min(k, surfaces - (int)node->firstsurface); }
	for (i = 0, leaf = m->brush.data_leafs;i < m->brush.num_leafs;i++, leaf++)
	{
		// mostly surfaces that touch the leaf
		for (j = 0;j < leaf->numleafsurfaces;j++)
			for (k = 0;k < 20;k++)
			{
				const msurface_t *s = m->data_surfaces + (leaf->firstleafsurface[j] = rnd(surfaces));
				if (BoxesOverlap(leaf->mins, leaf->maxs, s->mins, s->maxs)) break;
			}
	}
	if (CHANCE(85))
	{
		m->brush.num_portals = leafs * 3; m->brush.data_portals = NEW(mportal_t, m->brush.num_portals);
		m->brush.data_portalpoints = NEW(mvertex_t, m->brush.num_portals * 6);
		for (i = 0;i < m->brush.num_portals;i++)
		{
			mportal_t *p = m->brush.data_portals + i;
			float *v;
			p->here = m->brush.data_leafs + rnd(leafs);
			// often a leaf nearby
			p->past = m->brush.data_leafs + (CHANCE(70) ? (int)((p->here - m->brush.data_leafs) + rnd(5)) % leafs : (int)rnd(leafs));
			p->next = p->here->portals; p->here->portals = p;
			p->numpoints = 3 + rnd(4); p->points = m->brush.data_portalpoints + i * 6;
			k = rnd(3);
			for (n = 0;n < 3;n++) { p->mins[n] = 1e9; p->maxs[n] = -1e9; mins[n] = range(p->here->mins[n], p->here->maxs[n]); }
			for (j = 0;j < p->numpoints;j++)
				for (n = 0, v = p->points[j].position;n < 3;n++)
				{
					v[n] = n == k ? mins[n] : mins[n] + ((j + (n == (k + 1) % 3)) & 2 ? 1 : -1) * (float)(8 + rnd(120));
					p->mins[n] = min(p->mins[n], v[n]); p->maxs[n] = max(p->maxs[n], v[n]);
				}
			p->tracetime = CHANCE(30) ? host.realtime : host.realtime - rnd(3);
		}
	}
	m->brush.GetPVS = CHANCE(90) ? test_getpvs : NULL; m->brush.FatPVS = CHANCE(95) ? test_fatpvs : NULL; m->brush.PointInLeaf = CHANCE(97) ? test_pointinleaf : NULL;
	m->brushq1.lightdata = CHANCE(95) ? (unsigned char *)1 : NULL;
	m->brushq1.lightmapupdateflags = (void *)NEW(int, surfaces);
	m->brushq1.hulls[0].firstclipnode = CHANCE(80) || !m->brush.num_nodes ? 0 : rnd(m->brush.num_nodes);
	if (CHANCE(80)) makebih(m);
	return m;
}

static void anybits(unsigned char *bits, int bytes, int percent)
{
	int i, j;
	for (i = 0;i < bytes;i++) for (bits[i] = 0, j = 0;j < 8;j++) if (CHANCE(percent)) bits[i] |= 1 << j;
}

static void anyfrustum(mplane_t *planes, int n, const float *origin)
{
	int i, j;
	for (i = 0;i < n;i++)
	{
		float p[3];
		for (j = 0;j < 3;j++) p[j] = origin[j] + range(-400, 400);
		anyplane(planes + i, p);
		// most of them have the origin in front
		if (DotProduct(planes[i].normal, origin) < planes[i].dist && CHANCE(85)) { VectorNegate(planes[i].normal, planes[i].normal); planes[i].dist = -planes[i].dist; }
		PlaneClassify(planes + i);
	}
}

static void anyview(void)
{
	int i, bytes = (world->brush.num_leafs + 7 + 64) >> 3;
	static const int density[] = {5, 50, 95, 100};
	for (i = 0;i < 3;i++) r_refdef.view.origin[i] = range(-worldsize, worldsize);
	for (i = 0;i < 3;i++) r_refdef.view.forward[i] = range(-1, 1);
	r_refdef.view.numfrustumplanes = CHANCE(5) ? rnd(4) : 4 + rnd(3);
	anyfrustum(r_refdef.view.frustum, r_refdef.view.numfrustumplanes, r_refdef.view.origin);
	if (CHANCE(20)) for (i = 0;i < r_refdef.view.numfrustumplanes;i++) r_refdef.view.frustum[i].dist -= 10000; // sees everything
	r_refdef.view.cullface_back = GL_BACK - rnd(2);
	r_refdef.view.usecustompvs = CHANCE(15); r_refdef.view.usevieworiginculling = !CHANCE(15);
	anybits(pvs, bytes, density[rnd(COUNT(density))]); anybits(fatpvs, bytes, density[rnd(COUNT(density))]);
	viewleaf = CHANCE(5) ? NULL : world->brush.data_leafs + rnd(world->brush.num_leafs);
	set(&r_trippy, CHANCE(5)); set(&r_novis, CHANCE(40)); set(&r_lockpvs, CHANCE(5)); set(&r_lockvisibility, CHANCE(3)); set(&r_nearclip, CHANCE(50) ? 1 : range(0, 4));
	set(&r_useportalculling, rnd(3)); set(&r_usesurfaceculling, rnd(3)); set(&r_vis_trace, CHANCE(30)); set(&r_vis_trace_surfaces, CHANCE(20)); set(&r_vis_trace_samples, range(0, 4));
	set(&r_vis_trace_delay, range(0, 2)); set(&r_vis_trace_eyejitter, range(0, 9)); set(&r_vis_trace_enlarge, range(0, 2)); set(&r_vis_trace_expand, range(0, 2)); set(&r_vis_trace_pad, range(0, 9));
}

static void visibility(void)
{
	int stats[2] = {r_refdef.stats[r_stat_world_leafs], r_refdef.stats[r_stat_world_portals]};
	anyview();
	R_View_WorldVisibility(CHANCE(10));
	puts4("visi", hash(r_refdef.viewcache.world_leafvisible, world->brush.num_leafs), hash(r_refdef.viewcache.world_surfacevisible, world->num_surfaces), r_refdef.viewcache.world_novis, ptr(r_refdef.viewcache.world_pvsbits));
	puts4("vist", r_refdef.stats[r_stat_world_leafs], r_refdef.stats[r_stat_world_portals], 0, 0);
	counts[N_LEAFS] += r_refdef.stats[r_stat_world_leafs] - stats[0]; counts[N_PORTALS] += r_refdef.stats[r_stat_world_portals] - stats[1];
}

static int *leaflist, *litsurfaces, numlit;
static unsigned char *leafbits, *surfacebits, *shadowbits, *lightbits, *visitbits, *sides;
static float lightmins[3], lightmaxs[3];
static rtlight_t *rtlight;

static void lightinfo(void)
{
	float origin[3], radius = CHANCE(10) ? 3 * worldsize : range(16, worldsize);
	int i, n, numleafs = -1, numplanes = CHANCE(40) ? 0 : CHANCE(90) ? rnd(8) : MAXPLANES, maxnodes = r_svbsp.maxnodes;
	entity_render_t *ent = CHANCE(80) ? worldentity : otherentity;
	model_t *model = ent->model;
	for (i = 0;i < 3;i++) origin[i] = range(-worldsize, worldsize);
	if (CHANCE(1)) { origin[rnd(3)] = CHANCE(50) ? NAN : INFINITY; counts[N_NAN]++; }
	if (CHANCE(1)) radius = NAN;
	anyfrustum(frustum, numplanes, origin);
	r_shadow_compilingrtlight = CHANCE(40) ? rtlight : NULL;
	set(&r_shadow_sortsurfaces, CHANCE(80)); set(&r_shadow_frontsidecasting, CHANCE(85)); set(&r_shadow_usebihculling, rnd(3)); set(&developer_extra, CHANCE(20)); set(&r_trippy, CHANCE(3));
	set(&r_shadow_realtime_world_compileportalculling, CHANCE(20)); set(&r_shadow_realtime_dlight_portalculling, CHANCE(15) ? 1 + rnd(2) : 0);
	set(&r_shadow_realtime_world_compilesvbsp, !nulltextures && CHANCE(60)); set(&r_shadow_realtime_dlight_svbspculling, !nulltextures && CHANCE(30));
	if (nulltextures) set(&r_shadow_usebihculling, 0);
	if (CHANCE(3)) ent = &cl.entities[3].render, ent->model = NULL;
	if (CHANCE(20)) r_svbsp.maxnodes = 0;
	numlit = -1;
	R_Mod_GetLightInfo(ent, origin, radius, lightmins, lightmaxs, leaflist, leafbits, &numleafs, litsurfaces, surfacebits, &numlit, shadowbits, lightbits, visitbits, numplanes, frustum, CHANCE(10));
	puts4("info", numleafs, numlit, ptr(rsurface.entity), r_svbsp.maxnodes); putf("inmi", lightmins, 3); putf("inma", lightmaxs, 3);
	if (ent->model)
	{
		n = (model->brush.num_leafs + 7) >> 3; puts4("inle", hash(leaflist, max(numleafs, 0) * 4), hash(leafbits, n), hash(visitbits, n), 0);
		n = (model->num_surfaces + 7) >> 3; puts4("insu", hash(surfacebits, n), 0, 0, 0);
		for (i = 0;i < numlit;i++) put(TAG("lits", i), litsurfaces[i]);
		n = (model->surfmesh.num_triangles + 7) >> 3; puts4("intr", hash(shadowbits, n), hash(lightbits, n), 0, 0);
		for (i = 0;i < model->surfmesh.num_triangles;i++) { counts[N_LIT] += !!CHECKPVSBIT(lightbits, i); counts[N_SHADOW] += !!CHECKPVSBIT(shadowbits, i); }
		counts[N_LITSURFACES] += numlit;
		counts[N_BIH] += r_shadow_usebihculling.integer > 0 && (r_shadow_usebihculling.integer == 2 || model->brush.num_leafs == 1) && model->render_bih.leafs;
	}
	counts[N_RETRY] += r_svbsp.maxnodes > 4096 && r_svbsp.maxnodes > maxnodes;
	puts4("svbs", r_svbsp.numnodes, r_svbsp.ranoutofnodes, r_svbsp.stat_occluders_accepted, r_svbsp.stat_queries_fragments_accepted); put(TAG("svbn", 0), ptr(r_svbsp.nodes));
	r_svbsp.maxnodes = min(r_svbsp.maxnodes, 8192);
}

/// `n` surfaces, mostly in the order of their textures
static int anylist(int *list, const model_t *model, int n)
{
	int i, first = rnd(model->num_surfaces);
	for (i = 0;i < n;i++) { list[i] = CHANCE(90) ? (first + i) % model->num_surfaces : (int)rnd(model->num_surfaces); if (!model->data_surfaces[list[i]].texture) i--, first++; }
	return n;
}

static void anyrsurface(const entity_render_t *ent)
{
	int i;
	rsurface.entity = (entity_render_t *)ent; rsurface.modelsurfaces = ent->model->data_surfaces; rsurface.rtlight = rtlight;
	for (i = 0;i < 12;i++) rsurface.matrix.m[i / 4][i % 4] = range(-2, 2);
	for (i = 0;i < 3;i++) rsurface.localvieworigin[i] = range(-worldsize, worldsize);
	rsurface.texture = NULL; currenttexture = NULL;
}

static void shadowmap(void)
{
	entity_render_t *ent = CHANCE(70) ? worldentity : otherentity;
	model_t *model = ent->model;
	float mins[3], maxs[3];
	int i, n = CHANCE(3) ? 9000 + rnd(9000) : rnd(200);
	anyrsurface(ent); anylist(litsurfaces, model, n);
	for (i = 0;i < 3;i++) { float c = range(-worldsize, worldsize), r = CHANCE(40) ? worldsize * 3 : range(0, worldsize); mins[i] = c - r; maxs[i] = c + r; }
	for (i = 0;i < n;i++) sides[i] = CHANCE(70) ? 63 : rnd(64);
	R_Mod_DrawShadowMap(rnd(6), ent, vec3_origin, vec3_origin, 1, n, litsurfaces, CHANCE(70) ? sides : NULL, mins, maxs);
	puts4("shst", r_refdef.stats[r_stat_lights_dynamicshadowtriangles], r_refdef.stats[r_stat_lights_shadowtriangles], ptr(rsurface.texture), 0);
}

static void drawlight(void)
{
	entity_render_t *ent = CHANCE(70) ? worldentity : otherentity;
	int n = CHANCE(3) ? 9000 + rnd(9000) : rnd(200);
	anyrsurface(ent); anylist(litsurfaces, ent->model, n);
	anybits(r_refdef.viewcache.world_surfacevisible, world->num_surfaces, rnd(3) * 20);
	ent->flags = CHANCE(20) ? RENDER_WORLDOBJECT : 0; ent->transparent_offset = CHANCE(30) ? range(-9, 9) : 0;
	set(&r_transparent_sortsurfacesbynearest, rnd(2)); r_fb.water.renderingscene = CHANCE(20); r_shadow_usingdeferredprepass = CHANCE(15);
	R_Mod_DrawLight(ent, n, litsurfaces, lightbits);
	put(TAG("litx", 0), ptr(rsurface.texture));
}

static void water(void)
{
	entity_render_t *ent = CHANCE(60) ? worldentity : otherentity;
	if (nulltextures) return;
	ent->entitynumber = CHANCE(50) ? rnd(MAX_EDICTS) : MAX_EDICTS + rnd(100);
	anybits(r_refdef.viewcache.world_surfacevisible, world->num_surfaces, rnd(3) * 20);
	if (CHANCE(5)) ent = &cl.entities[3].render, ent->model = NULL;
	R_Mod_DrawAddWaterPlanes(ent);
	put(TAG("watx", 0), ptr(rsurface.entity));
}

static void lightmaps(void)
{
	int i, n = 1 + rnd(10);
	set(&vid_sRGB, CHANCE(20)); set(&vid_sRGB_fallback, CHANCE(80)); set(&r_q1bsp_lightmap_updates_combine, rnd(3));
	for (i = 0;i < 256;i++) r_refdef.scene.lightstylevalue[i] = CHANCE(20) ? rnd(65536) : CHANCE(20) ? 0 : rnd(600);
	for (i = 0;i < n;i++) { entity_render_t *ent = rnd(2) ? worldentity : otherentity; R_BuildLightMap(ent, ent->model->data_surfaces + rnd(ent->model->num_surfaces), rnd(3)); }
	puts4("lmst", r_refdef.stats[r_stat_lightmapupdatepixels], r_refdef.stats[r_stat_lightmapupdates], cl.buildlightmapmemorysize, 0);
}

static void stains(void)
{
	int i, k, n = 1 + rnd(6);
	for (k = 0;k < n;k++)
	{
		float origin[3], radius = CHANCE(5) ? range(0, 3) : range(4, 400);
		if (CHANCE(90)) { const msurface_t *s = world->data_surfaces + rnd(world->num_surfaces); for (i = 0;i < 3;i++) origin[i] = range(s->mins[i], s->maxs[i]); }
		else for (i = 0;i < 3;i++) origin[i] = range(-worldsize, worldsize);
#define COLOR (int)rnd(300) - 20
		{ int c[8] = {COLOR, COLOR, COLOR, COLOR, COLOR, COLOR, COLOR, COLOR}; R_Stain(origin, radius, c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]); }
	}
	put(TAG("rand", 0), rand());
	for (i = 0;i < world->num_surfaces;i++)
	{
		const msurface_lightmapinfo_t *l = world->data_surfaces[i].lightmapinfo;
		if (l->stainsamples) put(TAG("stai", i), hash(l->stainsamples, ((l->extents[0] >> 4) + 1) * ((l->extents[1] >> 4) + 1) * 3));
		counts[N_STAINED] += !!world->brushq1.lightmapupdateflags[i];
	}
}

/// takes the pointers to functions and the engine's memory, which are not the same on both sides, out of a model
static void putclusters(model_t *m)
{
	model_brush_t *b = &m->brush;
	if (b->data_leafclusters) put(TAG("clus", 0), hash(b->data_leafclusters, b->num_leafs * 4));
	if (b->data_clusterleafs_start) puts4("cl12", hash(b->data_clusterleafs_start, (b->num_pvsclusters + 1) * 4), hash(b->data_clusterleafs, b->data_clusterleafs_start[b->num_pvsclusters] * 4), 0, 0);
	b->data_leafclusters = b->data_clusterleafs_start = b->data_clusterleafs = NULL;
	b->GetPVS = NULL; b->FatPVS = NULL; b->PointInLeaf = NULL;
}

static void reset(uint64_t seed, unsigned char *memory, size_t size, int leafs, int surfaces, qbool lightmaps)
{
	int i, n;
	rng = seed * 0x9E3779B97F4A7C15ull | 1; rng2 = seed * 0xD6E8FEB86659FD93ull | 1; srand(seed);
	arena = memory; arena_max = size; arena_used = 64; log_used = 0; currenttexture = NULL;
	memset(counts, 0, sizeof(counts)); memset(&rsurface, 0, sizeof(rsurface)); memset(&r_refdef, 0, sizeof(r_refdef)); memset(&r_fb, 0, sizeof(r_fb)); memset(&r_svbsp, 0, sizeof(r_svbsp));
	cl.entities = NEW(entity_t, 4); cl.brushmodel_entities = NEW(int, 4); cl.num_brushmodel_entities = rnd(4);
	cl.buildlightmapmemorysize = 0; host.realtime = 100 + rnd(100); worldsize = CHANCE(20) ? 300 : 1000 + rnd(3000);
	numtextures = 1 + rnd(20); textures = NEW(texture_t, numtextures * 2);
	for (i = 0;i < numtextures;i++)
	{
		texture_t *t = textures + i;
		t->currentframe = CHANCE(70) ? t : t + numtextures;
		t->basematerialflags = kinds_flags(rnd(1000)); t->currentframe->currentmaterialflags = kinds_flags(rnd(1000)); t->currentframe->transparentsort = (dptransparentsortcategory_t)rnd(3);
	}
	nulltextures = CHANCE(10);
	world = makeworld(leafs, surfaces, lightmaps); otherworld = makeworld(1 + rnd(20), 1 + rnd(30), lightmaps);
	otherworld->name[0] = '*'; otherworld->normalmaxs[0] = range(-worldsize, worldsize);
	worldentity = NEW(entity_render_t, 1); otherentity = &cl.entities[1].render;
	worldentity->model = world; otherentity->model = otherworld;
	for (i = 0;i < 4;i++) { int k; cl.brushmodel_entities[i] = 1 + rnd(2); for (k = 0;k < 12;k++) cl.entities[i].render.inversematrix.m[k / 4][k % 4] = k % 5 ? CHANCE(80) ? 0 : range(-1, 1) : 1; }
	r_refdef.scene.worldmodel = world; r_refdef.scene.worldentity = worldentity;
	n = max(world->num_surfaces, otherworld->num_surfaces);
	r_refdef.viewcache.world_leafvisible = NEW(unsigned char, leafs); r_refdef.viewcache.world_surfacevisible = NEW(unsigned char, n + 8);
	pvs = NEW(unsigned char, leafs + 64); fatpvs = NEW(unsigned char, leafs + 64); r_refdef.viewcache.world_pvsbits = pvs;
	leaflist = NEW(int, leafs + 64); leafbits = NEW(unsigned char, leafs + 64); visitbits = NEW(unsigned char, leafs + 64);
	litsurfaces = NEW(int, max(n, 20000)); surfacebits = NEW(unsigned char, n); sides = NEW(unsigned char, 20000);
	n = max(world->surfmesh.num_triangles, otherworld->surfmesh.num_triangles); shadowbits = NEW(unsigned char, n + 8); lightbits = NEW(unsigned char, n + 8);
	frustum = NEW(mplane_t, MAXPLANES); rtlight = NEW(rtlight_t, 1);
}

/// one random scene; the log and the arena are what can be compared
void TEST_NAME(run)(uint64_t seed, unsigned char *memory, size_t size, uint64_t *log, size_t logsize, test_result_t *result)
{
	int i, n;
	fast = false;
	test_log = log; log_max = logsize;
	rng = seed * 77 | 1; rnd(1);
	i = CHANCE(10) ? 1 : 2 + rnd(CHANCE(85) ? 60 : 600); n = 1 + rnd(CHANCE(85) ? 100 : 2000);
	reset(seed, memory, size, i, n, true);
	for (i = 0, n = 6 + rnd(12);i < n;i++)
		switch (rnd(9))
		{
		case 0: case 1: put(TAG("VISI", 0), 0); visibility(); break;
		default: put(TAG("INFO", 0), 0); lightinfo(); break;
		case 5: put(TAG("SHAD", 0), 0); shadowmap(); break;
		case 6: put(TAG("LIGH", 0), 0); drawlight(); break;
		case 7: put(TAG("WATE", 0), 0); water(); break;
		case 8: put(TAG("LMAP", 0), 0); if (rnd(2)) lightmaps(); else stains(); break;
		}
	putclusters(world); putclusters(otherworld);
	if (cl.buildlightmapmemory) Mem_Free(cl.buildlightmapmemory);
	cl.buildlightmapmemory = NULL; r_svbsp.nodes = NULL;
	result->words = log_used; result->used = arena_used; memcpy(result->counts, counts, sizeof(counts));
}

/// `what`: see tests/surf_diff.rs
void TEST_NAME(bench)(int what, int loops, unsigned char *memory, size_t size)
{
	static qbool prepared;
	static size_t used;
	static int leafs, order[8192];
	static float origin[3];
	int i, n;
	fast = true;
	if (!prepared)
	{
		uint64_t seed = 12345;
		do { memset(memory, 0, arena_used); reset(seed++, memory, size, 3000, 8000, true); } while (nulltextures || worldsize < 2000 || !world->brush.data_portals || !world->render_bih.leafs || !world->brush.PointInLeaf || !world->brush.GetPVS || !world->brush.FatPVS || !world->brushq1.lightdata);
		for (i = 0;i < 8000;i++) order[i] = i;
		prepared = true; used = arena_used;
	}
	arena_used = used;
	// a view into a part of the world
	rng = 4711; do anyview(); while (r_refdef.view.numfrustumplanes < 5 || !viewleaf || viewleaf->clusterindex < 0);
	{ static const float normals[5][3] = {{0.7f, 0.7f, 0}, {0.7f, -0.7f, 0}, {0.6f, 0, 0.8f}, {0.6f, 0, -0.8f}, {1, 0, 0}}; VectorSet(r_refdef.view.origin, -worldsize * 0.5f, 0, 0); r_refdef.view.numfrustumplanes = 5;
	for (i = 0;i < 5;i++) { mplane_t *p = r_refdef.view.frustum + i; VectorCopy(normals[i], p->normal); p->dist = DotProduct(p->normal, r_refdef.view.origin); PlaneClassify(p); } }
	anybits(pvs, 400, 60); anybits(fatpvs, 400, 60);
	r_refdef.view.usecustompvs = false; r_refdef.view.usevieworiginculling = true;
	set(&r_trippy, 0); set(&r_novis, 0); set(&r_lockpvs, 0); set(&r_lockvisibility, 0); set(&r_vis_trace, 0); set(&r_vis_trace_surfaces, 0); set(&r_usesurfaceculling, 1); set(&r_useportalculling, what == 2 ? 2 : 1);
	set(&r_shadow_sortsurfaces, 1); set(&r_shadow_frontsidecasting, 1); set(&r_shadow_usebihculling, what == 5 ? 2 : 0); set(&developer_extra, 0); set(&r_shadow_realtime_dlight_portalculling, 0); set(&r_shadow_realtime_dlight_svbspculling, what == 4);
	set(&vid_sRGB, 0); r_shadow_compilingrtlight = NULL; r_fb.water.renderingscene = false; r_shadow_usingdeferredprepass = false;
	memset(r_refdef.viewcache.world_surfacevisible, 1, 8000);
	VectorSet(origin, 100, 50, 20);
	if (what >= 6 && what <= 7) anyrsurface(worldentity);
	for (i = 0;i < 256;i++) r_refdef.scene.lightstylevalue[i] = 200 + i;
	for (n = 0;n < loops;n++)
		switch (what)
		{
		case 0: case 1: case 2: R_View_WorldVisibility(what == 1); break;
		case 3: case 4: case 5: arena_used = used; R_Mod_GetLightInfo(worldentity, origin, what == 4 ? 500 : 1000, lightmins, lightmaxs, leaflist, leafbits, &leafs, litsurfaces, surfacebits, &numlit, shadowbits, lightbits, visitbits, 0, frustum, false); break;
		case 6: { float mins[3] = {-1500, -1500, -1500}, maxs[3] = {1500, 1500, 1500}; R_Mod_DrawShadowMap(0, worldentity, vec3_origin, vec3_origin, 1, 8000, order, NULL, mins, maxs); break; }
		case 7: R_Mod_DrawLight(worldentity, 8000, order, lightbits); break;
		case 8: for (i = 0;i < 1000;i++) R_BuildLightMap(worldentity, world->data_surfaces + i, 0); break;
		case 9: for (i = 0;i < 20;i++) { const msurface_t *s = world->data_surfaces + i * 100; R_Stain(s->mins, 200, 100, 90, 80, 60, 50, 40, 30, 20); } break;
		case 10: R_Mod_DrawAddWaterPlanes(worldentity); break;
		}
}
