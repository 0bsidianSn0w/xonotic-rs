// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Compiled twice by difftest/glstate.rs, behind the engine's gl_backend.c and gl_textures.c: without XRS_RUST (T(x) is
// glstate_C_x) and with it (glstate_R_x). Both sides get the same random numbers, and everything they do ends up in
// the event logs of the harness, which are compared.

#define rnd glstate_rnd
#define NUMTEX 24
#define NUMBUFFERS 6
#define VERTS 64

static rtexturepool_t *pools[2];
static rtexture_t *tex[NUMTEX], *targets[4];
static r_meshbuffer_t *vertexbuffers[NUMBUFFERS], *indexbuffers[2], *streams[R_BUFFERDATA_COUNT];
static size_t streamused[R_BUFFERDATA_COUNT], streamsize = 4096;
static int fbos[3];
static qbool nostream;
static r_meshbuffer_t *deadstreams[16];
static int numdeadstreams;
static void (*modules[2][2])(void);
static int nummodules;
static const float *floats; // aligned data to draw
static unsigned short elements3s[VERTS * 3];
static int elements3i[VERTS * 3];

void R_RegisterModule(const char *name, void (*start)(void), void (*shutdown)(void), void (*newmap)(void), void (*devicelost)(void), void (*devicerestored)(void))
{
	modules[nummodules][0] = start;
	modules[nummodules++][1] = shutdown;
}

r_refdef_t r_refdef;
rtexture_t *r_texture_white;

// (in another file of the engine)
__attribute__((noinline)) r_meshbuffer_t *R_BufferData_Store(size_t size, const void *data, r_bufferdata_type_t type, int *offset)
{
	size_t pad = (size + 15) & ~(size_t)15;
	*offset = 0;
	if (nostream)
		return NULL;
	if (!streams[type] || streamused[type] + pad > streams[type]->size)
	{
		// sometimes a new buffer, which gets the name of the old one
		if (streams[type] && !rnd(2))
			R_Mesh_UpdateMeshBuffer(streams[type], NULL, streams[type]->size, false, 0);
		else
		{
			// (when the call that uses it is over, as the engine does)
			if (streams[type])
				deadstreams[numdeadstreams++] = streams[type];
			streams[type] = R_Mesh_CreateMeshBuffer(NULL, max(streamsize, pad), "stream", type == R_BUFFERDATA_INDEX16 || type == R_BUFFERDATA_INDEX32, false, true, type == R_BUFFERDATA_INDEX16);
		}
		streamused[type] = 0;
	}
	R_Mesh_UpdateMeshBuffer(streams[type], data, size, true, streamused[type]);
	*offset = (int)streamused[type];
	streamused[type] += pad;
	return streams[type];
}

static void freestreams(void)
{
	while (numdeadstreams)
		R_Mesh_DestroyMeshBuffer(deadstreams[--numdeadstreams]);
}

static void setcvar(cvar_t *v, int value)
{
	v->integer = value;
	v->value = value;
}

static int pick(const int *list, int n)
{
	return list[rnd(n)];
}
#define PICK(...) pick((const int[]){__VA_ARGS__}, sizeof((const int[]){__VA_ARGS__}) / sizeof(int))

static void setoptions(qbool wild)
{
	memset(&vid, 0, sizeof(vid));
	vid.renderpath = RENDERPATH_GL32;
	vid.mode.width = 1920;
	vid.mode.height = 1080;
	vid.allowalphatocoverage = true;
	vid.maxtexturesize_2d = PICK(16, 32, 64, 4096);
	vid.maxtexturesize_3d = 64;
	vid.maxtexturesize_cubemap = 64;
	vid.max_anisotropy = 8;
	vid.support.ext_texture_compression_s3tc = rnd(4) != 0;
	vid.support.ext_texture_filter_anisotropic = rnd(4) != 0;
	vid.support.ext_texture_srgb = rnd(2);
	vid.forcetextype = PICK(0, 0, TEXTYPE_BGRA, TEXTYPE_RGBA);
	setcvar(&gl_max_size, PICK(16, 32, 2048, 2048));
	setcvar(&gl_picmip, PICK(0, 0, 1, 2));
	setcvar(&gl_picmip_world, PICK(0, -1, 1));
	setcvar(&r_picmipworld, rnd(2));
	setcvar(&gl_picmip_sprites, PICK(0, -1, 1));
	setcvar(&r_picmipsprites, rnd(2));
	setcvar(&gl_picmip_other, PICK(0, -1, 1));
	setcvar(&r_lerpimages, rnd(2));
	setcvar(&gl_texture_anisotropy, PICK(1, 1, 4, 16));
	setcvar(&gl_texturecompression, rnd(3));
	setcvar(&gl_paranoid, wild ? rnd(2) : 0);
	nostream = false; // (the port doesn't warn about this in PrepareVertices)
	setcvar(&r_render, 1);
	setcvar(&v_flipped, wild && !rnd(4));
	setcvar(&r_texture_dds_load_alphamode, rnd(3));
	setcvar(&r_texture_dds_swdecode, rnd(3));
	setcvar(&gl_max_lightmapsize, 512);
	gl_filter_force = false;
	gl_filter_min = GL_LINEAR_MIPMAP_LINEAR;
	gl_filter_mag = GL_LINEAR;
}

static const unsigned char *pixels(void)
{
	// the second half is opaque
	return glstate_data + (rnd(2) ? GLSTATE_DATASIZE / 2 : 0) + rnd(1000) * 4;
}

static int randomflags(void)
{
	int flags = 0;
	if (rnd(2)) flags |= TEXF_ALPHA;
	if (rnd(2)) flags |= TEXF_CLAMP;
	if (!rnd(3)) flags |= PICK(TEXF_FORCENEAREST, TEXF_FORCELINEAR);
	if (!rnd(3)) flags |= TEXF_LOWPRECISION;
	if (!rnd(3)) flags |= PICK(TEXF_ISWORLD, TEXF_ISSPRITE);
	if (!rnd(6)) flags |= TEXF_PERSISTENT;
	return flags;
}

static rtexture_t *randomtexture(void)
{
	rtexturepool_t *pool = pools[rnd(2)];
	int flags = randomflags(), w = rnd(70) + 1, h = rnd(70) + 1;
	static int number;
	char name[32];
	dpsnprintf(name, sizeof(name), "tex%i", number++ % 100);
	if (rnd(2)) { w = 1 << rnd(7); h = 1 << rnd(7); }
	switch(rnd(14))
	{
	case 0: // font
		w = min(w, 16);h = min(h, 16);
		return R_LoadTexture2D(pool, name, w, h, pixels(), TEXTYPE_ALPHA, flags | (rnd(2) ? TEXF_ALLOWUPDATES : 0), 0, NULL);
	case 1:
	case 2:
		return R_LoadTexture2D(pool, name, w, h, pixels(), TEXTYPE_PALETTE, flags | (rnd(2) ? TEXF_MIPMAP : 0) | (rnd(2) ? TEXF_PICMIP : 0) | (rnd(4) ? 0 : TEXF_RGBMULTIPLYBYALPHA), rnd(4) - 1, glstate_palette[rnd(2)]);
	case 3: // lightmap or video
		w = min(w, 16);h = min(h, 16);
		return R_LoadTexture2D(pool, name, w, h, rnd(2) ? pixels() : NULL, PICK(TEXTYPE_BGRA, TEXTYPE_RGBA, TEXTYPE_SRGB_BGRA), flags | TEXF_ALLOWUPDATES, 0, NULL);
	case 4:
		return R_LoadTexture3D(pool, name, rnd(16) + 1, rnd(16) + 1, rnd(8) + 1, rnd(2) ? pixels() : NULL, PICK(TEXTYPE_RGBA, TEXTYPE_BGRA, TEXTYPE_COLORBUFFER16F), flags, 0, NULL);
	case 5:
		return R_LoadTextureCubeMap(pool, name, 1 << rnd(5), pixels(), PICK(TEXTYPE_RGBA, TEXTYPE_BGRA, TEXTYPE_SRGB_BGRA), flags | (rnd(2) ? TEXF_MIPMAP : 0), 0, NULL);
	case 6:
		return R_LoadTextureShadowMap2D(pool, name, w, h, PICK(TEXTYPE_SHADOWMAP16_COMP, TEXTYPE_SHADOWMAP24_COMP, TEXTYPE_SHADOWMAP16_RAW, TEXTYPE_SHADOWMAP24_RAW), rnd(2));
	case 7:
		return R_LoadTextureRenderBuffer(pool, name, w, h, PICK(TEXTYPE_DEPTHBUFFER16, TEXTYPE_DEPTHBUFFER24, TEXTYPE_DEPTHBUFFER24STENCIL8));
	case 8:
		return R_LoadTexture2D(pool, name, w, h, NULL, PICK(TEXTYPE_COLORBUFFER, TEXTYPE_COLORBUFFER16F, TEXTYPE_COLORBUFFER32F), flags | TEXF_RENDERTARGET, -1, NULL);
	case 9:
		return R_LoadTexture2D(pool, name, 0, h, pixels(), TEXTYPE_BGRA, flags, -1, NULL);
	default:
		flags |= (rnd(3) ? TEXF_MIPMAP : 0) | (rnd(2) ? TEXF_PICMIP : 0) | (rnd(3) ? 0 : TEXF_RGBMULTIPLYBYALPHA) | (rnd(2) ? TEXF_COMPRESS : 0);
		return R_LoadTexture2D(pool, name, w, h, pixels(), PICK(TEXTYPE_BGRA, TEXTYPE_BGRA, TEXTYPE_RGBA, TEXTYPE_SRGB_BGRA, TEXTYPE_SRGB_RGBA), flags, rnd(5) - 1, NULL);
	}
}

static void logtexture(rtexture_t *rt)
{
	gltexture_t *t = (gltexture_t *)rt;
	int v[20];
	if (!t) { glstate_log("no texture", 0); return; }
	{
		int w[20] = {t->texnum, t->renderbuffernum, t->dirty, t->glisdepthstencil, t->gltexturetypeenum, t->buffermodified, t->inputwidth, t->inputheight, t->inputdepth, t->inputdatasize, t->flags, t->miplevel, t->textype ? t->textype->textype : -1, t->texturetype, t->tilewidth, t->tileheight, t->tiledepth, t->sides, t->miplevels, t->bytesperpixel};
		memcpy(v, w, sizeof(v));
	}
	glstate_log("texture record", glstate_hash(1, v, sizeof(v)));
	if (t->textype)
	{
		textypeinfo_t i = *t->textype;
		glstate_log("texture type", glstate_hash(glstate_hash(1, i.name, strlen(i.name)), &i.textype, sizeof(i) - offsetof(textypeinfo_t, textype)));
	}
	if (t->bufferpixels)
		glstate_log("bufferpixels", glstate_hash(1, t->bufferpixels, t->tilewidth * t->tileheight * t->bytesperpixel));
	if (t->buffermodified)
		glstate_log("modified", glstate_hash(glstate_hash(1, t->modified_mins, 12), t->modified_maxs, 12));
}

static void start(void)
{
	int i;
	for (i = 0;i < 2;i++) modules[i][0]();
	for (i = 0;i < 2;i++) pools[i] = R_AllocTexturePool();
	r_texture_white = R_LoadTexture2D(pools[0], "white", 1, 1, glstate_data + GLSTATE_DATASIZE - 4, TEXTYPE_BGRA, TEXF_PERSISTENT, 0, NULL);
	for (i = 0;i < NUMTEX;i++) tex[i] = NULL;
	for (i = 0;i < R_BUFFERDATA_COUNT;i++) streams[i] = NULL;
	for (i = 0;i < NUMBUFFERS;i++) vertexbuffers[i] = R_Mesh_CreateMeshBuffer(floats, 4096, "vertices", false, false, false, false);
	indexbuffers[0] = R_Mesh_CreateMeshBuffer(elements3s, sizeof(elements3s), "elements", true, false, false, true);
	indexbuffers[1] = R_Mesh_CreateMeshBuffer(elements3i, sizeof(elements3i), "elements", true, false, false, false);
	targets[0] = R_LoadTexture2D(pools[0], "color", 64, 64, NULL, TEXTYPE_COLORBUFFER, TEXF_RENDERTARGET, -1, NULL);
	targets[1] = R_LoadTexture2D(pools[0], "bloom", 32, 32, NULL, TEXTYPE_COLORBUFFER16F, TEXF_RENDERTARGET, -1, NULL);
	targets[2] = R_LoadTextureRenderBuffer(pools[0], "depth", 64, 64, TEXTYPE_DEPTHBUFFER24STENCIL8);
	targets[3] = R_LoadTextureShadowMap2D(pools[0], "shadow", 64, 64, TEXTYPE_SHADOWMAP24_COMP, true);
	fbos[0] = R_Mesh_CreateFramebufferObject(targets[2], targets[0], NULL, NULL, NULL);
	fbos[1] = R_Mesh_CreateFramebufferObject(NULL, targets[1], targets[0], NULL, NULL);
	fbos[2] = R_Mesh_CreateFramebufferObject(targets[3], NULL, NULL, NULL, NULL);
}

static void stop(void)
{
	int i;
	for (i = 0;i < R_BUFFERDATA_COUNT;i++) streams[i] = NULL;
	numdeadstreams = 0;
	for (i = 1;i >= 0;i--) modules[i][1]();
}

static void init(uint64_t seed, int side)
{
	int i;
	glstate_enter(side, seed);
	memset(&r_refdef, 0, sizeof(r_refdef));
	floats = (const float *)(glstate_data + 4096);
	for (i = 0;i < VERTS * 3;i++) elements3i[i] = elements3s[i] = rnd(VERTS);
	nummodules = 0;
	nostream = false;
	streamsize = 4096;
	gl_backend_init();
	R_Textures_Init();
}

static void randomviewport(r_viewport_t *v)
{
	matrix4x4_t m;
	static const float angles[4] = {0, 90, 30, 200};
	float a = angles[rnd(4)] * (3.14159265f / 180);
	memset(&m, 0, sizeof(m));
	m.m[0][0] = cosf(a);m.m[0][1] = -sinf(a);m.m[1][0] = sinf(a);m.m[1][1] = cosf(a);m.m[2][2] = 1;m.m[3][3] = 1;
	m.m[0][3] = rnd(100);
	switch(rnd(3))
	{
	case 0: R_Viewport_InitOrtho(v, &m, 0, 0, PICK(640, 1920), PICK(480, 1080), 0, 0, 640, 480, -10, 100, NULL);break;
	case 1: R_Viewport_InitPerspective(v, &m, 0, 0, PICK(640, 1920), 1080, 1, 0.75f, 4, 4096, NULL);break;
	case 2: R_Viewport_InitPerspectiveInfinite(v, &m, 0, 0, 1920, 1080, 1, 0.75f, 4, NULL);break;
	}
}

static void vertexpointer(void)
{
	int which = rnd(3), unit = rnd(9), offset = rnd(4) * 64;
	const r_meshbuffer_t *buffer = rnd(4) ? vertexbuffers[rnd(NUMBUFFERS)] : NULL;
	int stride = PICK(12, 16, 32);
	const void *pointer = rnd(3) || which == 0 ? (const void *)(floats + offset) : NULL;
	if (which == 0)
		R_Mesh_VertexPointer(3, GL_FLOAT, stride, pointer, buffer, offset);
	else if (which == 1)
		R_Mesh_ColorPointer(4, PICK(GL_FLOAT, GL_UNSIGNED_BYTE), stride, pointer, buffer, offset);
	else if (unit < 8)
		R_Mesh_TexCoordPointer(unit, PICK(2, 3, 4), PICK(GL_FLOAT, GL_UNSIGNED_BYTE, GL_UNSIGNED_BYTE | 0x80000000), stride, pointer, buffer, offset);
}

static void draw(void)
{
	int first = rnd(4) ? 0 : rnd(8), num = rnd(4) ? VERTS : VERTS - 10, firsttriangle = rnd(8), triangles = rnd(VERTS - 8);
	switch(rnd(5))
	{
	case 0: R_Mesh_Draw(first, num, firsttriangle, triangles, elements3i, NULL, 0, elements3s, NULL, 0);break;
	case 1: R_Mesh_Draw(first, num, firsttriangle, triangles, elements3i, NULL, 0, NULL, NULL, 0);break;
	case 2: R_Mesh_Draw(first, num, firsttriangle, triangles, elements3i, indexbuffers[1], 0, elements3s, indexbuffers[0], 0);break;
	case 3: R_Mesh_Draw(first, num, firsttriangle, triangles, elements3i, indexbuffers[1], 0, NULL, NULL, 0);break;
	case 4: R_Mesh_Draw(first, num, 0, triangles, NULL, NULL, 0, NULL, NULL, 0);break;
	}
}

static void stateop(int op)
{
	r_viewport_t v;
	int i;
	const float c[4] = {0, 1, 0.5f, 1};
	switch(op)
	{
	case 0: GL_BlendFunc(PICK(GL_ONE, GL_SRC_ALPHA, GL_ONE), PICK(GL_ZERO, GL_ZERO, GL_ONE, GL_ONE_MINUS_SRC_ALPHA));break;
	case 1: GL_DepthMask(rnd(2));break;
	case 2: GL_DepthTest(rnd(2));break;
	case 3: GL_DepthFunc(PICK(GL_LEQUAL, GL_EQUAL));break;
	case 4: GL_DepthRange(0, c[rnd(3)]);break;
	case 5: GL_PolygonOffset(c[rnd(3)], c[rnd(3)]);break;
	case 6: GL_CullFace(PICK(GL_NONE, GL_FRONT, GL_BACK));break;
	case 7: GL_AlphaToCoverage(rnd(2));break;
	case 8: GL_ColorMask(rnd(2), 1, 1, rnd(2));break;
	case 9: case 10: GL_Color(c[rnd(3)], c[rnd(3)], 1, 1);break;
	case 11: GL_ScissorTest(rnd(2));break;
	case 12: case 13: GL_Scissor(rnd(2) * 10, 0, PICK(100, 200), 100);break;
	case 14: case 15: randomviewport(&v);R_SetViewport(&v);break;
	case 16: GL_BlendEquationSubtract(rnd(2));break;
	case 17: GL_Clear(PICK(GL_COLOR_BUFFER_BIT, GL_DEPTH_BUFFER_BIT, GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT), rnd(2) ? c : NULL, 1, 0);break;
	case 18: case 19: case 20: case 21: case 22:
		i = rnd(NUMTEX);
		if (!tex[i] || !((gltexture_t *)tex[i])->renderbuffernum)
			R_Mesh_TexBind(rnd(10) ? rnd(4) : rnd(MAX_TEXTUREUNITS), rnd(20) ? tex[i] : r_texture_white);
		break;
	case 23: R_Mesh_ResetTextureState();break;
	case 24: case 25: case 26: case 27: vertexpointer();break;
	case 28: R_Mesh_PrepareVertices_Vertex3f(VERTS, floats, rnd(2) ? vertexbuffers[rnd(NUMBUFFERS)] : NULL, rnd(4) * 16);break;
	case 29: case 30: R_Mesh_PrepareVertices_Generic_Arrays(rnd(VERTS) + 1, floats, rnd(2) ? floats + 64 : NULL, rnd(2) ? floats + 128 : NULL);break;
	case 31: case 32: R_Mesh_PrepareVertices_Mesh_Arrays(rnd(VERTS) + 1, floats, rnd(2) ? floats + 64 : NULL, rnd(2) ? floats + 128 : NULL, rnd(2) ? floats + 192 : NULL, rnd(2) ? floats + 256 : NULL, rnd(2) ? floats + 320 : NULL, rnd(2) ? floats + 384 : NULL);break;
	case 33: case 34: case 35: case 36: case 37: draw();break;
	case 38:
		i = rnd(NUMBUFFERS);
		if (rnd(2)) R_Mesh_VertexPointer(3, GL_FLOAT, 12, floats, vertexbuffers[i], 0);
		R_Mesh_DestroyMeshBuffer(vertexbuffers[i]);
		vertexbuffers[i] = R_Mesh_CreateMeshBuffer(rnd(2) ? floats : NULL, 4096, "vertices", false, false, rnd(2), false);
		// the new one has the name of the old one, but GL has to be told about the array again
		if (rnd(2)) R_Mesh_VertexPointer(3, GL_FLOAT, 12, floats, vertexbuffers[i], 0);
		draw();
		break;
	case 39: R_Mesh_UpdateMeshBuffer(vertexbuffers[rnd(NUMBUFFERS)], floats, 64, true, rnd(10) * 64);break;
	case 40: R_Mesh_SetRenderTargets(rnd(2) ? 0 : fbos[rnd(3)]);break;
	case 41: R_Mesh_CopyToTexture(targets[0], 0, 0, rnd(10), 0, 10, 10);break;
	case 42: glstate_log("bound", R_Mesh_TexBound(rnd(4), PICK(GL_TEXTURE_2D, GL_TEXTURE_3D, GL_TEXTURE_CUBE_MAP)));break;
	case 43: R_Mesh_Finish();R_Mesh_Start();break;
	case 44: if (!gl_paranoid.integer) nostream = !rnd(4);break;
	case 45: GL_ActiveTexture(rnd(4));break;
	case 46: r_refdef.draw2dstage = rnd(2);setcvar(&r_render, rnd(4) != 0);break;
	}
}

static void textureop(int op)
{
	static const char *const modes[] = {"GL_NEAREST", "GL_LINEAR", "GL_LINEAR_MIPMAP_NEAREST", "GL_LINEAR_MIPMAP_LINEAR", "nonsense"};
	int i = rnd(NUMTEX), x, y, w, h;
	gltexture_t *t = (gltexture_t *)tex[i];
	cmd_state_t cmd;
	switch(op)
	{
	case 0: case 1: case 2:
		if (t && rnd(4)) R_FreeTexture(tex[i]);
		else if (t)
		{
			qbool stays = (t->flags & TEXF_PERSISTENT) != 0;
			R_PurgeTexture(tex[i]);
			if (stays) break;
		}
		tex[i] = NULL;
		tex[i] = randomtexture();
		logtexture(tex[i]);
		break;
	case 3: case 4: case 5: case 6: case 7:
		if (!t || !t->texnum || t->bytesperpixel != 4 || t->glformat == GL_DEPTH_COMPONENT || t->sides != 1 || t->tiledepth != 1) break;
		if (t->bufferpixels)
		{
			w = rnd(t->tilewidth) + 1;h = rnd(t->tileheight) + 1;
			x = rnd(t->tilewidth - w + 1);y = rnd(t->tileheight - h + 1);
			if (!rnd(40)) x = PICK(-1, 100);
			R_UpdateTexture(tex[i], pixels(), x, y, 0, w, h, 1, rnd(3));
		}
		else
			R_UpdateTexture(tex[i], pixels(), 0, 0, 0, t->inputwidth, t->inputheight, 1, rnd(3));
		logtexture(tex[i]);
		break;
	case 8:
		if (!t || (t->flags & TEXF_MIPMAP) || t->sides != 1 || !t->texnum) break;
		R_ClearTexture(tex[i]);
		break;
	case 9: if (t) R_MarkDirtyTexture(tex[i]);break;
	case 10: glstate_log("texnum", R_GetTexture(tex[i]));break;
	case 11:
		memset(&cmd, 0, sizeof(cmd));
		cmd.argc = rnd(4) ? 2 : rnd(4) ? 3 : 1;
		cmd.argv[1] = modes[rnd(5)];
		cmd.argv[2] = "force";
		if (!rnd(4)) GL_TextureMode_f(&cmd);
		break;
	case 12:
		if (!rnd(4)) setcvar(&gl_texture_anisotropy, PICK(0, 1, 4, 16));
		R_Textures_Frame();
		break;
	case 13: setcvar(&gl_texturecompression, rnd(3));break;
	case 14:
		if (!t || !t->texnum || t->sides != 1 || t->tiledepth != 1) break;
		glstate_log("save", R_SaveTextureDDSFile(tex[i], "x.dds", rnd(2), rnd(2)));
		break;
	case 15: glstate_log("size", R_TextureWidth(tex[i]) * 1000 + R_TextureHeight(tex[i]));break;
	}
}

/// random calls of nearly everything
void T(state)(uint64_t seed, int side, int ops)
{
	volatile int n;
	int i;
	init(seed, side);
	setoptions(true);
	start();
	for (n = 0;n < ops;n++)
	{
		i = rnd(60);
		glstate_op(i);
		if (!setjmp(glstate_jmp))
		{
			if (i < 47) stateop(i);
			else if (i < 59 || rnd(20)) textureop(rnd(16));
			else
			{
				// vid_restart
				stop();
				glstate_newcontext();
				setoptions(true);
				start();
			}
		}
		freestreams();
		glstate_log("viewport", glstate_hash(1, &gl_viewport, sizeof(gl_viewport)));
	}
	glstate_op(100);
	for (i = 0;i < NUMTEX;i++) logtexture(tex[i]);
	for (i = 0;i < MAX_TEXTUREUNITS;i++) glstate_log("bound", R_Mesh_TexBound(i, GL_TEXTURE_2D));
	glstate_log("stats", glstate_hash(1, r_refdef.stats, sizeof(r_refdef.stats)));
	glstate_logcontext();
	stop();
	glstate_logcontext();
}

/// memory that is still allocated after everything was freed
int T(leaks)(uint64_t seed, int side)
{
	int i, before;
	init(seed, side);
	setoptions(false);
	start();
	before = glstate_live();
	for (i = 0;i < 200;i++)
	{
		rtexture_t *t = randomtexture();
		if (t) R_FreeTexture(t);
	}
	R_Textures_Frame();
	i = glstate_live() - before;
	stop();
	return i;
}

static float randomfloat(void)
{
	static const float list[] = {0, -0.0f, 1, -1, 0.5f, 1e-30f, 1e30f, 0.0f / 0.0f, 1.0f / 0.0f, 4096};
	if (!rnd(20)) return list[rnd(10)];
	return ((int)rnd(2000001) - 1000000) * (rnd(2) ? 1e-6f : 1e-3f);
}

static void logviewport(const char *what, const r_viewport_t *v)
{
	glstate_log(what, glstate_hash(glstate_hashf(glstate_hashf(1, (const float *)v, 48), &v->screentodepth[0], 2), &v->x, 28));
}

void T(viewports)(uint64_t seed, int side, int n)
{
	r_viewport_t v;
	matrix4x4_t m;
	float f[8], in[4], out[4], plane[4];
	int i, x, y, w, h;
	glstate_enter(side, seed);
	while (n--)
	{
		memset(&v, 0x5A, sizeof(v));
		for (i = 0;i < 16;i++) ((float *)&m)[i] = randomfloat();
		if (rnd(2))
		{
			// as cameras are
			float a = rnd(360) * 0.0174532925f, b = rnd(360) * 0.0174532925f;
			memset(&m, 0, sizeof(m));
			m.m[0][0] = cosf(a) * cosf(b);m.m[0][1] = -sinf(a);m.m[0][2] = cosf(a) * sinf(b);m.m[0][3] = randomfloat() * 1000;
			m.m[1][0] = sinf(a) * cosf(b);m.m[1][1] = cosf(a);m.m[1][2] = sinf(a) * sinf(b);m.m[1][3] = randomfloat() * 1000;
			m.m[2][0] = -sinf(b);m.m[2][2] = cosf(b);m.m[2][3] = randomfloat();
			m.m[3][3] = 1;
		}
		for (i = 0;i < 8;i++) f[i] = randomfloat();
		for (i = 0;i < 4;i++) in[i] = randomfloat(), plane[i] = randomfloat();
		x = (int)rnd(3000) - 500;y = (int)rnd(3000) - 500;w = rnd(2000);h = rnd(2000);
		setcvar(&v_flipped, rnd(2));
		for (i = 0;i < 6;i++)
		{
			const float *p = rnd(2) ? plane : NULL;
			glstate_op(i);
			switch(i)
			{
			case 0: R_Viewport_InitOrtho(&v, &m, x, y, w, h, f[0], f[1], f[2], f[3], f[4], f[5], p);break;
			case 1: R_Viewport_InitOrtho3D(&v, &m, x, y, w, h, f[0], f[1], f[4], f[5], p);break;
			case 2: R_Viewport_InitPerspective(&v, &m, x, y, w, h, f[0], f[1], f[4], f[5], p);break;
			case 3: R_Viewport_InitPerspectiveInfinite(&v, &m, x, y, w, h, f[0], f[1], f[4], p);break;
			case 4: R_Viewport_InitCubeSideView(&v, &m, rnd(6), w, f[4], f[5], p);break;
			case 5: R_Viewport_InitRectSideView(&v, &m, rnd(6), w, rnd(16), f[4], f[5], p, x, y);break;
			}
			logviewport("viewport", &v);
			R_Viewport_TransformToScreen(&v, in, out);
			glstate_log("transform", glstate_hashf(1, out, 4));
			memcpy(out, in, 16);
			R_Viewport_TransformToScreen(&v, out, out);
			glstate_log("transform in place", glstate_hashf(1, out, 4));
		}
	}
}

static void put(unsigned char *p, unsigned int v)
{
	p[0] = v;p[1] = v >> 8;p[2] = v >> 16;p[3] = v >> 24;
}

/// a DDS file; if it is wild, only what the port can be sure to survive is known about it
static int makedds(unsigned char *f, qbool wild)
{
	static const char *const fourccs[] = {"DXT1", "DXT2", "DXT3", "DXT4", "DXT5"};
	int type = rnd(6), block = type == 0 ? 8 : 16, w = 1 << rnd(7), h = 1 << rnd(7), i, levels = 0, size = 0, declared, have;
	qbool complete = false;
	if (!rnd(4)) { w = rnd(90) + 1;h = rnd(90) + 1; }
	memset(f, 0, 128);
	memcpy(f, "DDS ", 4);
	put(f + 4, 124);
	put(f + 12, h);
	put(f + 16, w);
	put(f + 76, 32);
	put(f + 80, (type == 5 ? 0x40 : 4) | rnd(2));
	if (type == 5) put(f + 88, 32);
	else memcpy(f + 84, fourccs[type], 4);
	for (i = 0;i < 16;i++)
	{
		size += type == 5 ? w * h * 4 : (w + 3) / 4 * ((h + 3) / 4) * block;
		levels++;
		if ((complete = w == 1 && h == 1) || (i && !rnd(12))) break;
		w = max(1, w >> 1);h = max(1, h >> 1);
	}
	// the C needs the level that is left after skipping some, wherever the file says it ends
	have = complete ? levels : levels - 1;
	declared = rnd(3) ? have : rnd(have + 1);
	if (rnd(4))
	{
		put(f + 108, 0x401008);
		put(f + 28, declared);
	}
	// DXT blocks have to be told apart from those with 3 colors
	memcpy(f + 128, pixels(), size);
	if (type != 5 && rnd(2))
		for (i = 128;i + 8 <= 128 + size;i += 8)
			if (rnd(2)) { f[i] = f[i + 2];f[i + 1] = f[i + 3]; }
	if (rnd(4) == 0) for (i = 0;i < 32;i++) f[128 + size++] = i;
	if (wild)
	{
		switch(rnd(6))
		{
		case 0: put(f + 12, PICK(0, -1, 0x7fffffff, 0x10000, 65535, -65536));break;
		case 1: put(f + 16, PICK(0, -4, 0x7fffffff, 0x10000, 46341));break;
		case 2: put(f + 28, PICK(-1, 0x7fffffff, 40, 100));put(f + 108, 0x400000);break;
		case 3: size = rnd(size + 1);break;
		case 4: f[rnd(128)] = rnd(256);break;
		case 5: put(f + 12, rnd(200));put(f + 16, rnd(200));break;
		}
		if (!rnd(10)) return rnd(140);
	}
	return size + 128;
}

void T(dds)(uint64_t seed, int side, int n, int wild)
{
	unsigned char *f = (unsigned char *)malloc(1 << 20);
	init(seed, side);
	while (n--)
	{
		rtexture_t *t;
		qbool hasalpha = false;
		float avg[4] = {0, 0, 0, 0};
		int size = makedds(f, wild);
		glstate_op(size);
		if (rnd(3) == 0 || !pools[0])
		{
			if (pools[0]) { stop();glstate_newcontext(); }
			setoptions(false);
			start();
		}
		glstate_setfile(f, size);
		if (!rnd(3)) R_Mesh_TexBind(0, r_texture_white);
		t = R_LoadTextureDDSFile(pools[0], "x.dds", rnd(2), randomflags() | (rnd(2) ? TEXF_MIPMAP : 0) | (rnd(4) ? 0 : TEXF_RGBMULTIPLYBYALPHA) | (rnd(4) ? 0 : TEXF_COMPRESS), rnd(2) ? &hasalpha : NULL, rnd(2) ? avg : NULL, rnd(4) ? 0 : rnd(4), rnd(2));
		logtexture(t);
		glstate_log("alpha", hasalpha);
		glstate_log("average", glstate_hashf(1, avg, 4));
		glstate_logcontext();
		if (t && rnd(2))
			glstate_log("save", R_SaveTextureDDSFile(t, "x.dds", rnd(2), rnd(2)));
		if (t) R_FreeTexture(t);
	}
	stop();
	pools[0] = NULL;
	free(f);
}

/// sizes and updates that made the C misbehave
int T(hostile)(uint64_t seed, int side)
{
	static const int sizes[][3] = {{-1, -1, 1}, {0x10000, 0x10000, 1}, {-5, 5, 1}, {0x7fffffff, 2, 1}, {0x8000, 0x8000, 1}, {3, 0, 1}};
	volatile int i, refused = 0;
	rtexture_t *t;
	init(seed, side);
	setoptions(false);
	setcvar(&gl_picmip, 1);
	start();
	for (i = 0;i < 6;i++)
		refused += R_LoadTexture2D(pools[0], "x", sizes[i][0], sizes[i][1], glstate_data, TEXTYPE_BGRA, TEXF_MIPMAP, 0, NULL) == NULL;
	// no pixels for all levels and sides
	refused += R_LoadTexture2D(pools[0], "x", 16, 16, NULL, TEXTYPE_BGRA, TEXF_MIPMAP, 0, NULL) != NULL;
	refused += R_LoadTextureCubeMap(pools[0], "x", 16, NULL, TEXTYPE_BGRA, TEXF_MIPMAP, 0, NULL) != NULL;
	t = R_LoadTexture2D(pools[0], "x", 16, 16, glstate_data, TEXTYPE_BGRA, TEXF_ALLOWUPDATES, 0, NULL);
	for (i = 0;i < 4;i++)
		if (!setjmp(glstate_jmp))
			R_UpdateTexture(t, glstate_data, PICK(0, 4), i == 0 ? -1 : 0, 0, i == 1 ? -8 : 8, i == 2 ? -8 : i == 3 ? 17 : 8, 1, 1);
		else
			refused++;
	// one byte pixels with work to do on them
	{
		unsigned char *exact = (unsigned char *)malloc(64 * 64);
		memset(exact, 1, 64 * 64);
		R_LoadTexture2D(pools[0], "x", 64, 64, exact, TEXTYPE_ALPHA, TEXF_MIPMAP | TEXF_PICMIP | TEXF_RGBMULTIPLYBYALPHA, 1, NULL);
		free(exact);
	}
	stop();
	return refused;
}

// ---- a frame like the game's ----

static rtexture_t *material[40][6], *font, *lightmap;
static r_viewport_t view3d, view2d;

static void startframes(void)
{
	int i, j;
	matrix4x4_t m;
	memset(&m, 0, sizeof(m));
	m.m[0][0] = m.m[1][1] = m.m[2][2] = m.m[3][3] = 1;
	setoptions(false);
	vid.maxtexturesize_2d = 4096;
	vid.forcetextype = 0;
	setcvar(&gl_max_size, 2048);
	setcvar(&gl_picmip, 0);
	streamsize = 1 << 22;
	start();
	for (i = 0;i < 40;i++)
		for (j = 0;j < 6;j++)
			material[i][j] = R_LoadTexture2D(pools[0], "material", 16, 16, glstate_data + i * 64, TEXTYPE_BGRA, TEXF_MIPMAP, 0, NULL);
	font = R_LoadTexture2D(pools[0], "font", 16, 16, glstate_data, TEXTYPE_BGRA, TEXF_ALPHA, 0, NULL);
	lightmap = R_LoadTexture2D(pools[0], "lightmap", 128, 128, NULL, TEXTYPE_BGRA, TEXF_ALLOWUPDATES, 0, NULL);
	R_Viewport_InitPerspective(&view3d, &m, 0, 0, 1920, 1080, 1, 0.5625f, 1, 32768, NULL);
	R_Viewport_InitOrtho(&view2d, &m, 0, 0, 1920, 1080, 0, 0, 1920, 1080, -10, 100, NULL);
}

static void surface(const r_meshbuffer_t *vb, int offset)
{
	R_Mesh_VertexPointer(3, GL_FLOAT, 12, floats, vb, offset);
	R_Mesh_ColorPointer(4, GL_FLOAT, 16, NULL, NULL, 0);
	R_Mesh_TexCoordPointer(0, 2, GL_FLOAT, 8, floats + 64, vb, offset + 256);
	R_Mesh_TexCoordPointer(1, 3, GL_FLOAT, 12, floats + 128, vb, offset + 512);
	R_Mesh_TexCoordPointer(2, 3, GL_FLOAT, 12, floats + 192, vb, offset + 768);
	R_Mesh_TexCoordPointer(3, 3, GL_FLOAT, 12, floats + 256, vb, offset + 1024);
	R_Mesh_TexCoordPointer(4, 2, GL_FLOAT, 8, floats + 320, vb, offset + 1280);
	R_Mesh_TexCoordPointer(5, 4, GL_UNSIGNED_BYTE | 0x80000000, 4, NULL, NULL, 0);
	R_Mesh_TexCoordPointer(6, 4, GL_UNSIGNED_BYTE, 4, NULL, NULL, 0);
}

static void setmaterial(int i, int src, int dst)
{
	int j;
	GL_DepthRange(0, 1);
	GL_PolygonOffset(0, 0);
	GL_CullFace(GL_FRONT);
	GL_DepthTest(true);
	GL_BlendFunc(src, dst);
	GL_DepthMask(src == GL_ONE && dst == GL_ZERO);
	GL_AlphaToCoverage(false);
	GL_Color(1, 1, 1, 1);
	for (j = 0;j < 6;j++)
		R_Mesh_TexBind(j, material[i][j]);
	R_Mesh_TexBind(6, lightmap);
	R_Mesh_TexBind(7, r_texture_white);
}

static void frame(void)
{
	int i;
	R_Mesh_Start();
	R_UpdateTexture(lightmap, glstate_data, 0, 16, 0, 128, 16, 1, 1);
	R_Mesh_SetRenderTargets(fbos[0]);
	R_SetViewport(&view3d);
	GL_Scissor(0, 0, 1920, 1080);
	GL_ScissorTest(true);
	GL_Clear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT, NULL, 1, 0);
	// world
	for (i = 0;i < 600;i++)
	{
		setmaterial(i / 15, GL_ONE, GL_ZERO);
		surface(vertexbuffers[0], 0);
		R_Mesh_Draw(0, 64, i % 40, 2, elements3i, indexbuffers[1], 0, elements3s, indexbuffers[0], 0);
	}
	// entities, some made on the CPU
	for (i = 0;i < 200;i++)
	{
		setmaterial(i % 40, i % 5 ? GL_ONE : GL_SRC_ALPHA, i % 5 ? GL_ZERO : GL_ONE_MINUS_SRC_ALPHA);
		if (i % 4)
			surface(vertexbuffers[1 + i % 5], i % 8 * 256);
		else
			R_Mesh_PrepareVertices_Mesh_Arrays(64, floats, floats + 64, floats + 128, floats + 192, i % 8 ? floats + 256 : NULL, floats + 320, NULL);
		R_Mesh_Draw(0, 64, 0, 20, elements3i, NULL, 0, elements3s, NULL, 0);
	}
	// lights: a scissor and the surfaces inside
	for (i = 0;i < 150;i++)
	{
		if (i % 5 == 0)
		{
			R_SetViewport(&view3d);
			GL_Scissor(i, i, 200, 200);
		}
		setmaterial(i % 40, GL_SRC_ALPHA, GL_ONE);
		surface(vertexbuffers[0], 0);
		R_Mesh_Draw(0, 64, i % 40, 2, elements3i, indexbuffers[1], 0, elements3s, indexbuffers[0], 0);
	}
	// post processing and HUD
	R_Mesh_SetRenderTargets(0);
	R_SetViewport(&view2d);
	GL_Scissor(0, 0, 1920, 1080);
	GL_DepthTest(false);
	for (i = 0;i < 300;i++)
	{
		R_SetViewport(&view2d);
		if (i % 50 == 0) GL_BlendFunc(GL_ONE, GL_ZERO);
		else GL_BlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
		GL_Color(1, 1, i % 10 * 0.1f, 1);
		R_Mesh_TexBind(0, i % 3 ? font : material[i % 40][0]);
		R_Mesh_PrepareVertices_Generic_Arrays(4, floats, floats + 64, floats + 128);
		R_Mesh_Draw(0, 4, 0, 2, quadelement3i, NULL, 0, quadelement3s, NULL, 0);
	}
	R_Mesh_Finish();
	freestreams();
	R_Textures_Frame();
}

void T(frames)(uint64_t seed, int side, int n)
{
	init(seed, side);
	startframes();
	while (n--) frame();
	glstate_logcontext();
	stop();
}

/// a thing to measure, many times; returns something so that nothing is left out
void T(benchstart)(int side) { init(1, side);startframes(); }
void T(benchstop)(void) { stop(); }
void T(bench)(int what, int n)
{
	static unsigned char file[1 << 19];
	r_viewport_t v;
	rtexture_t *t;
	int i;
	switch(what)
	{
	case 0: while (n--) frame();break;
	case 1: // the setters alone, nothing changes
		while (n--) for (i = 0;i < 100;i++) { setmaterial(1, GL_ONE, GL_ZERO);surface(vertexbuffers[0], 0); }
		break;
	case 2:
		while (n--) for (i = 0;i < 100;i++) R_Mesh_PrepareVertices_Generic_Arrays(4, floats, floats + 64, floats + 128);
		break;
	case 3:
		while (n--) for (i = 0;i < 100;i++) R_Viewport_InitPerspective(&v, &view3d.cameramatrix, 0, 0, 1920, 1080, 1, 0.5625f, 1, 32768, NULL);
		break;
	case 4: // texture with mipmaps
	case 5: // opaque texture said to have alpha, premultiplied
	case 6: // palette
		while (n--)
		{
			const unsigned char *data = glstate_data + GLSTATE_DATASIZE / 2;
			if (what == 6) t = R_LoadTexture2D(pools[0], "x", 256, 256, glstate_data, TEXTYPE_PALETTE, TEXF_ALPHA, 0, glstate_palette[1]);
			else t = R_LoadTexture2D(pools[0], "x", 256, 256, data, TEXTYPE_BGRA, what == 4 ? TEXF_MIPMAP : TEXF_ALPHA | TEXF_RGBMULTIPLYBYALPHA, 0, NULL);
			R_FreeTexture(t);
		}
		break;
	case 7: // DXT5 with everything that looks at its blocks
	case 8: // DXT1 that may have transparent texels
		memset(file, 0, 128);
		memcpy(file, "DDS ", 4);
		put(file + 4, 124);put(file + 12, 512);put(file + 16, 512);put(file + 76, 32);put(file + 80, 5);
		memcpy(file + 84, what == 7 ? "DXT5" : "DXT1", 4);
		for (i = 128;i < (int)sizeof(file);i++) file[i] = glstate_data[GLSTATE_DATASIZE / 2 + 1 - i % 2 + (i & ~7)];
		for (i = 128;i < (int)sizeof(file);i += 8) file[i + 1] = 200, file[i + 3] = 100;
		glstate_setfile(file, 128 + (what == 7 ? 512 * 512 : 512 * 256));
		setcvar(&r_texture_dds_load_alphamode, 1);
		vid.support.ext_texture_compression_s3tc = true;
		setcvar(&r_texture_dds_swdecode, 0);
		vid.support.ext_texture_srgb = false;
		while (n--)
		{
			float avg[4];
			t = R_LoadTextureDDSFile(pools[0], "x", true, TEXF_ALPHA, NULL, avg, 0, false);
			R_FreeTexture(t);
		}
		break;
	case 9: // lightmap update
		while (n--)
		{
			R_UpdateTexture(lightmap, glstate_data, 0, 16, 0, 64, 16, 1, 1);
			R_GetTexture(lightmap);
		}
		break;
	case 10: // index check
		setcvar(&gl_paranoid, 1);
		while (n--) R_Mesh_Draw(0, 128 * 4, 0, 256, quadelement3i, indexbuffers[1], 0, quadelement3s, indexbuffers[0], 0);
		setcvar(&gl_paranoid, 0);
		break;
	}
}
