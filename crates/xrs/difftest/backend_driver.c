// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Compiled behind glstate_driver.c (twice, see there): what that leaves out of gl_backend.c and gl_textures.c, for
// tests/backend_diff.rs. Functions of OpenGL fail here at random.

#define NUMFBOS 6
#define NUMMADE 12

static int madefbos[NUMFBOS];
static r_meshbuffer_t *made[NUMMADE];
static qbool capturing;

static void logbuffer(const r_meshbuffer_t *b)
{
	int v[8];
	if (!b) { glstate_log("no buffer", 0); return; }
	Vector4Set(v, b->bufferobject, (int)b->size, b->isindexbuffer, b->isuniformbuffer);
	Vector4Set(v + 4, b->isdynamic, b->isindex16, b->mapped != NULL, b->devicebuffer != NULL);
	glstate_log("buffer record", glstate_hash(glstate_hash(1, v, sizeof(v)), b->name, sizeof(b->name)));
}

static const char *randomname(void)
{
	static char name[300];
	int i, n = rnd(3) ? rnd(20) : rnd(299);
	for (i = 0;i < n;i++) name[i] = 'a' + rnd(26);
	name[n] = 0;
	return name;
}

static void writevideoframe(int num, u8 *in)
{
	glstate_log("video frame", glstate_hash(num, in, cls.capturevideo.width * cls.capturevideo.height * 4));
}

static void startcapture(void)
{
	memset(&cls.capturevideo, 0, sizeof(cls.capturevideo));
	cls.capturevideo.width = PICK(1920, 64, 33);
	cls.capturevideo.height = cls.capturevideo.width == 1920 ? 1080 : PICK(48, 17);
	vid.mode.width = PICK(1920, 64);
	vid.mode.height = vid.mode.width == 1920 ? 1080 : 48;
	if (cls.capturevideo.width == 1920) cls.capturevideo.width = vid.mode.width, cls.capturevideo.height = vid.mode.height;
	if (cls.capturevideo.width * cls.capturevideo.height > 100000) cls.capturevideo.width = vid.mode.width = 64, cls.capturevideo.height = vid.mode.height = 48;
	cls.capturevideo.writeVideoFrame = writevideoframe;
	cls.capturevideo.framestepframe = 0;
	GL_CaptureVideo_BeginVideo();
	glstate_log("capture", cls.capturevideo.FBO * 1000 + cls.capturevideo.FBOtex);
	glstate_log("capture", glstate_hash(1, cls.capturevideo.PBOs, sizeof(cls.capturevideo.PBOs)));
	capturing = true;
}

static void stopcapture(void)
{
	if (!capturing) return;
	GL_CaptureVideo_EndVideo();
	vid.mode.width = 1920;
	vid.mode.height = 1080;
	capturing = false;
}

static rtexture_t *randomtarget(void)
{
	return rnd(3) ? targets[rnd(2)] : NULL;
}

static void compile(void)
{
	static const char *const parts[] = {"#version 150\n", "", "void main() {\n\n}\n", "x", "\n\n\n"};
	const char *list[3][4];
	int n[3], i, j;
	for (i = 0;i < 3;i++)
	{
		n[i] = rnd(5);
		for (j = 0;j < 4;j++) list[i][j] = parts[rnd(5)];
	}
	glstate_fail.create = rnd(4) ? 0 : rnd(4);
	glstate_fail.compile = rnd(3) == 0;
	glstate_log("program", GL_Backend_CompileProgram(n[0], list[0], n[1], list[1], n[2], list[2]));
	if (rnd(2)) GL_Backend_FreeProgram(rnd(100));
	glstate_fail.create = glstate_fail.compile = 0;
}

static void backendop(int op)
{
	r_viewport_t v;
	int i = rnd(NUMMADE), size;
	const float c[4] = {rnd(3) * 0.5f, 0, rnd(20) ? -0.0f : 0.0f / 0.0f, 1};
	switch(op)
	{
	case 0: case 1:
		i = rnd(NUMFBOS);
		R_Mesh_DestroyFramebufferObject(madefbos[i]);
		glstate_fail.framebuffer = !rnd(5);
		madefbos[i] = R_Mesh_CreateFramebufferObject(rnd(3) ? targets[2 + rnd(2)] : NULL, randomtarget(), randomtarget(), randomtarget(), randomtarget());
		glstate_fail.framebuffer = 0;
		glstate_log("fbo", madefbos[i]);
		break;
	case 2: case 3: R_Mesh_SetRenderTargets(rnd(3) ? madefbos[rnd(NUMFBOS)] : 0);break;
	case 4: case 5: case 6:
		R_Mesh_DestroyMeshBuffer(made[i]);
		size = rnd(8) ? rnd(3000) : 0;
		made[i] = R_Mesh_CreateMeshBuffer(rnd(3) ? floats : NULL, size, randomname(), rnd(2), !rnd(3), rnd(2), rnd(2));
		logbuffer(made[i]);
		break;
	case 7: case 8:
		R_Mesh_DestroyMeshBuffer(made[i]);
		vid.support.arb_buffer_storage = rnd(8) != 0;
		glstate_fail.storage = rnd(4) ? 0 : rnd(3);
		glstate_fail.map = rnd(4) ? 0 : rnd(4);
		made[i] = R_Mesh_CreateStreamBuffer(rnd(3000) + 16, randomname(), rnd(2), !rnd(3), rnd(2));
		glstate_fail.storage = glstate_fail.map = 0;
		logbuffer(made[i]);
		if (made[i]) memcpy(made[i]->mapped, floats + rnd(100), 16);
		break;
	case 9: case 10:
		if (rnd(2) && made[i] && made[i]->size)
		{
			size = rnd((int)made[i]->size) + 1;
			R_Mesh_UpdateMeshBuffer(made[i], floats + rnd(100), size, true, rnd((int)made[i]->size - size + 1));
		}
		else if (!made[i] || !made[i]->mapped)
			R_Mesh_UpdateMeshBuffer(made[i], rnd(3) ? floats : NULL, rnd(3000), false, 0);
		logbuffer(made[i]);
		break;
	case 11: GL_Mesh_ListVBOs(rnd(2));break;
	case 12: GL_VBOStats_f(NULL);break;
	case 13: R_SetStencil(rnd(2), rnd(256), PICK(GL_KEEP, GL_ZERO), GL_KEEP, PICK(GL_INCR, GL_DECR), PICK(GL_ALWAYS, GL_EQUAL), (int)rnd(256) - 10, 255);break;
	case 14: case 15:
		vid.stencil = rnd(2);
		GL_Clear(rnd(8) << 8 | (rnd(2) ? GL_COLOR_BUFFER_BIT : 0), rnd(2) ? c : NULL, rnd(3) ? 1 : c[0], rnd(3) - 1);
		break;
	case 16:
	{
		unsigned char out[64 * 4 + 1];
		out[sizeof(out) - 1] = 77;
		GL_ReadPixelsBGRA(rnd(100), rnd(100), 8, rnd(9), out);
		if (out[sizeof(out) - 1] != 77) abort();
		glstate_log("pixels", glstate_hash(1, out, 4));
		break;
	}
	case 17: GL_Finish();break;
	case 18: case 19: case 20:
		setcvar(&gl_maxframelatency, (int)rnd(8) - 1);
		cls.state = rnd(20) ? ca_connected : ca_dedicated;
		glstate_fail.fence = !rnd(6);
		GL_FrameLatency_EndFrame();
		if (rnd(3)) GL_FrameLatency_Wait();
		if (!rnd(20)) GL_FrameLatency_Reset();
		break;
	case 21: if (!capturing) startcapture();else if (!rnd(6)) stopcapture();break;
	case 22: case 23:
		if (!capturing) break;
		glstate_fail.map = !rnd(5);
		i = rnd(8) ? 1 : 3;
		GL_CaptureVideo_VideoFrame(cls.capturevideo.framestepframe + i);
		cls.capturevideo.framestepframe += i;
		glstate_fail.map = 0;
		break;
	case 24: case 25: compile();break;
	case 26: setcvar(&v_flipped, rnd(2));randomviewport(&v);R_SetViewport(&v);R_GetViewport(&v);logviewport("viewport", &v);break;
	case 27: GL_SetMirrorState(rnd(2));glstate_log("mirrored", v_flipped_state);break;
	case 28: GL_DepthRange(c[rnd(4)], c[rnd(4)]);GL_PolygonOffset(c[rnd(4)], c[rnd(4)]);GL_Color(c[0], c[2], 1, c[1]);break;
	case 29: // not drawn, or something is wrong with it
		setcvar(&developer_extra, rnd(2));
		R_Mesh_Draw((int)rnd(100) - 50, (int)rnd(80) - 5, rnd(8), (int)rnd(8) - 3, rnd(4) ? elements3i : NULL, rnd(2) ? indexbuffers[1] : NULL, 0, rnd(2) ? elements3s : NULL, rnd(2) ? indexbuffers[0] : NULL, 0);
		setcvar(&developer_extra, 0);
		break;
	case 30: R_SetViewport(&gl_viewport);break;
	case 31: glstate_log("buffer name", made[i] ? glstate_hash(1, made[i]->name, 128) : 0);break;
	}
}

static void startbackend(void)
{
	int i;
	stopcapture();
	setoptions(true);
	setcvar(&developer, rnd(2));
	setcvar(&developer_extra, 0);
	setcvar(&gl_debug, rnd(5));
	vid.support.arb_debug_output = rnd(2);
	glstate_optional(rnd(4) != 0);
	glstate_fail.defaultfbo = rnd(3) ? 0 : 63;
	start();
	for (i = 0;i < NUMFBOS;i++) madefbos[i] = 0;
	for (i = 0;i < NUMMADE;i++) made[i] = NULL;
}

/// random calls of what gl_backend.c does besides drawing, between the ones that `state` tests
void T(backend)(uint64_t seed, int side, int ops)
{
	volatile int n;
	int i;
	init(seed, side);
	capturing = false;
	v_flipped_state = false;
	memset(&cls, 0, sizeof(cls));
	startbackend();
	for (n = 0;n < ops;n++)
	{
		i = rnd(80);
		glstate_op(200 + i);
		if (!setjmp(glstate_jmp))
		{
			if (i < 32) backendop(i);
			else if (i < 79) stateop(i - 32);
			else if (!rnd(6))
			{
				stopcapture();
				stop();
				GL_FrameLatency_Reset();
				glstate_newcontext();
				startbackend();
			}
		}
		freestreams();
		glstate_log("stats", glstate_hash(1, r_refdef.stats, sizeof(r_refdef.stats)));
	}
	stopcapture();
	GL_FrameLatency_Reset();
	glstate_logcontext();
	stop();
	glstate_optional(true);
	glstate_logcontext();
}

#ifdef XRS_RUST
/// the names of the functions in the order of xrs_glfns_t
const char *T(functions)(void)
{
#define X(name) #name " "
	return XRS_GLFUNCTIONS(X);
#undef X
}
#endif
