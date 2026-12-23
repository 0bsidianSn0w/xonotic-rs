// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// The end of the reference that difftest/clents.rs puts together: makes the same random server, client and packets for
// the side with the original C (0) and the one with the Rust (1), runs both, and compares all that they leave.

static unsigned long long ents_rng;
static unsigned rnd(void) { ents_rng = ents_rng * 6364136223846793005ull + 1442695040888963407ull; return ents_rng >> 32; }
static int ri(int n) { return rnd() % (unsigned)n; }
static int one(int n) { return ri(n) == 0; }
static float rf(float a) { return ((int)(rnd() & 0xffffff) - 0x800000) * (a / 0x800000); }
// mostly the values of a game, some odd ones
static float rcoord(void) { switch (ri(24)) { case 0: return 0; case 1: return rf(1e10f); case 2: return rf(40000); case 3: return ri(2000) * 0.125f; case 4: return -0.0f; default: return rf(4096); } }
static float rangle(void) { switch (ri(10)) { case 0: return 0; case 1: return ri(9) * 45 - 180; case 2: return rf(1000); default: return rf(180); } }
static float rany(void) { union { unsigned u; float f; } v; if (ri(3)) return rcoord(); v.u = rnd(); return v.f; }

static char ents_failure[4096];
static int fail(const char *fmt, ...)
{
	va_list va; if (ents_failure[0]) return 1;
	va_start(va, fmt); vsnprintf(ents_failure, sizeof(ents_failure), fmt, va); va_end(va); return 1;
}
const char *ents_error_text(void) { return ents_failure; }

// 0 if equal; which NaN it is is up to the compiler
static int same(const char *what, int n, const void *a, const void *b, size_t size)
{
	const unsigned char *x = a, *y = b; size_t i; float f, g; unsigned u, v;
	if (!memcmp(a, b, size)) return 0;
	for (i = 0;i + 4 <= size;i += 4)
	{
		memcpy(&f, x + i, 4); memcpy(&g, y + i, 4); memcpy(&u, x + i, 4); memcpy(&v, y + i, 4);
		if (u != v && !(f != f && g != g)) return fail("%s %d: byte %zu of %zu: C %08x (%g), Rust %08x (%g)", what, n, i, size, u, f, v, g);
	}
	for (;i < size;i++) if (x[i] != y[i]) return fail("%s %d: byte %zu of %zu: C %02x, Rust %02x", what, n, i, size, x[i], y[i]);
	return 0;
}
#define SAME(what, n, a, b) same(what, n, &(a), &(b), sizeof(a))

static int same_states(const char *what, const entity_state_t *a, const entity_state_t *b, int n)
{
	int i;
	if (!memcmp(a, b, n * sizeof(*a))) return 0;
	for (i = 0;i < n;i++)
	{
		entity_state_t x = a[i], y = b[i];
		// each side has its own bones; their contents are compared where they are kept
		if ((x.skeletonobject.relativetransforms != NULL) != (y.skeletonobject.relativetransforms != NULL)) return fail("%s %d: skeleton", what, i);
		x.skeletonobject.relativetransforms = y.skeletonobject.relativetransforms = NULL;
		// padding, which copying field by field leaves alone
		memset(x.glowmod + 3, 0, offsetof(entity_state_t, framegroupblend) - offsetof(entity_state_t, glowmod) - 3);
		memset(y.glowmod + 3, 0, offsetof(entity_state_t, framegroupblend) - offsetof(entity_state_t, glowmod) - 3);
		if (same(what, i, &x, &y, sizeof(x))) return 1;
	}
	return 0;
}

static int same_log(const char *what)
{
	int s; size_t i;
	const char *t[2];
	for (s = 0;s < 2;s++)
	{
		char *r, *w;
		if (!ents_log[s].text) { ents_log[s].text = calloc(1, 16); ents_log[s].max = 16; }
		// the sign of a NaN
		for (r = w = ents_log[s].text;*r;) { if (r[0] == '-' && r[1] == 'n' && r[2] == 'a' && r[3] == 'n') r++; *w++ = *r++; }
		*w = 0; t[s] = ents_log[s].text;
	}
	if (strcmp(t[0], t[1]))
	{
		for (i = 0;t[0][i] == t[1][i];i++);
		i = i > 60 ? i - 60 : 0;
		return fail("%s: log: C \"%.200s\", Rust \"%.200s\"", what, t[0] + i, t[1] + i);
	}
	for (s = 0;s < 2;s++) { ents_log[s].len = 0; ents_log[s].text[0] = 0; }
	return 0;
}

static int same_message(const char *what, const sizebuf_t *a, const sizebuf_t *b)
{
	if (a->cursize != b->cursize || a->readcount != b->readcount || a->badread != b->badread || a->overflowed != b->overflowed)
		return fail("%s: message: C size %d read %d bad %d, Rust size %d read %d bad %d", what, a->cursize, a->readcount, a->badread, b->cursize, b->readcount, b->badread);
	return same(what, 0, a->data, b->data, a->cursize);
}

static int same_entity(const char *what, int n, const entity_t *a, const entity_t *b)
{
	entity_render_t x, y;
	if (!memcmp(a, b, sizeof(*a))) return 0;
	if (same_states(what, &a->state_baseline, &b->state_baseline, 3)) return 1;
	if (SAME(what, n, a->persistent, b->persistent)) return 1;
	x = a->render; y = b->render;
	// (points into the entities as they were when it was last updated: they may have moved since)
	if (!x.skeleton != !y.skeleton) return fail("%s %d: skeleton or none", what, n);
	if (!strcmp(what, "updated") && a->state_current.active && !a->state_current.tagentity && (x.skeleton == &a->state_current.skeletonobject) != (y.skeleton == &b->state_current.skeletonobject)) return fail("%s %d: render.skeleton", what, n);
	x.skeleton = y.skeleton = NULL;
	return same(what, n, &x, &y, sizeof(x)) && fail("%s %d render", what, n);
}

static int same_client(const char *what)
{
	client_state_t *a = &ents_cl[0], *b = &ents_cl[1];
	const char *x = (const char *)a, *y = (const char *)b;
	size_t at = 0, k; int i, s;
	// what differs stays different, mostly: all of the 2 MB of cl now and then, and what is in use every time
	static unsigned calls; int all = calls++ % 8 == 0;
	// what is a pointer to memory of each side
	static const size_t own[][2] = {
#define OWN(f) {offsetof(client_state_t, f), sizeof(((client_state_t *)0)->f)}
		OWN(scores), OWN(entitydatabase), OWN(entitydatabase4), OWN(entitydatabaseqw), OWN(entities), OWN(csqcrenderentities), OWN(entities_active), OWN(viewent), OWN(engineskeletonobjects), {sizeof(client_state_t), 0}};
	while (all)
	{
		size_t next = sizeof(client_state_t), len = 0;
		for (k = 0;k < sizeof(own) / sizeof(*own);k++) if (own[k][0] >= at && own[k][0] < next) { next = own[k][0]; len = own[k][1]; }
		if (same("cl from byte", at, x + at, y + at, next - at)) return fail("%s", what);
		if (next == sizeof(client_state_t)) break;
		at = next + len;
	}
	if (same_entity("viewent", 0, &a->viewent, &b->viewent)) return 1;
	if (ents_size(a->entities) != ents_size(b->entities)) return fail("%s: entities", what);
	for (i = 0;i < (all ? a->max_entities : min(a->num_entities, a->max_entities));i++) if (same_entity("entity", i, a->entities + i, b->entities + i)) return 1;
	if (same("active", 0, a->entities_active, b->entities_active, all ? MAX_EDICTS : a->max_entities)) return 1;
	if (a->num_entities != b->num_entities || a->max_entities != b->max_entities) return fail("%s: num_entities", what);
	if (!a->engineskeletonobjects != !b->engineskeletonobjects) return fail("%s: skeletons", what);
	if (a->engineskeletonobjects)
		for (i = 0;i < (all ? MAX_EDICTS : a->max_entities);i++)
		{
			skeleton_t *p = a->engineskeletonobjects + i, *q = b->engineskeletonobjects + i;
			if (p->model != q->model || ents_size(p->relativetransforms) != ents_size(q->relativetransforms)) return fail("%s: skeleton %d", what, i);
			if (p->relativetransforms && same("bones", i, p->relativetransforms, q->relativetransforms, ents_size(p->relativetransforms))) return 1;
		}
	if (a->entitydatabaseqw)
		for (i = 0;i < QW_UPDATE_BACKUP;i++)
		{
			entityframeqw_snapshot_t *p = a->entitydatabaseqw->snapshot + i, *q = b->entitydatabaseqw->snapshot + i;
			if (p->num_entities != q->num_entities || p->invalid != q->invalid || same_states("snapshot", p->entities, q->entities, QW_MAX_PACKET_ENTITIES)) return fail("%s: snapshot %d", what, i);
		}
	for (s = 0;s < 2;s++) if (ents_cl[s].entitydatabase4 && !ents_cl[!s].entitydatabase4) return fail("%s: database4", what);
	return 0;
}

static int same_database(const entityframe_database_t *a, const entityframe_database_t *b)
{
	if (!a && !b) return 0;
	if (!a || !b) return fail("database");
	if (same("database", 0, a, b, offsetof(entityframe_database_t, entitydata))) return 1;
	if (same_states("database", a->entitydata, b->entitydata, MAX_ENTITY_DATABASE)) return 1;
	if (same("deltaframe", 0, &a->deltaframe, &b->deltaframe, offsetof(entity_frame_t, entitydata)) || same_states("deltaframe", a->deltaframe.entitydata, b->deltaframe.entitydata, a->deltaframe.numentities)) return 1;
	return same("framedata", 0, &a->framedata, &b->framedata, offsetof(entity_frame_t, entitydata)) || same_states("framedata", a->framedata.entitydata, b->framedata.entitydata, a->framedata.numentities);
}

static int same_database4(const entityframe4_database_t *a, const entityframe4_database_t *b)
{
	int i;
	if (!a && !b) return 0;
	if (!a || !b) return fail("database4");
	if (a->referenceframenum != b->referenceframenum || a->maxreferenceentities != b->maxreferenceentities || a->currententitynumber != b->currententitynumber || a->latestframenumber != b->latestframenumber)
		return fail("database4: C %d %d %d %d, Rust %d %d %d %d", a->referenceframenum, a->maxreferenceentities, a->currententitynumber, a->latestframenumber, b->referenceframenum, b->maxreferenceentities, b->currententitynumber, b->latestframenumber);
	if ((a->currentcommit ? a->currentcommit - a->commit : -1) != (b->currentcommit ? b->currentcommit - b->commit : -1)) return fail("database4: currentcommit");
	if (same_states("reference", a->referenceentity, b->referenceentity, a->maxreferenceentities)) return 1;
	for (i = 0;i < MAX_ENTITY_HISTORY;i++)
	{
		const entity_database4_commit_t *p = a->commit + i, *q = b->commit + i;
		if (p->framenum != q->framenum || p->numentities != q->numentities || p->maxentities != q->maxentities) return fail("commit %d", i);
		if (same_states("commit", p->entity, q->entity, p->numentities)) return 1;
	}
	return 0;
}

static int same_database5(const entityframe5_database_t *a, const entityframe5_database_t *b)
{
	int i, n = a->maxedicts;
	if (n != b->maxedicts || a->latestframenum != b->latestframenum || a->viewentnum != b->viewentnum) return fail("database5: %d %d", n, b->maxedicts);
	if (same("deltabits", 0, a->deltabits, b->deltabits, n * 4) || same("priorities", 0, a->priorities, b->priorities, n) || same("updateframenum", 0, a->updateframenum, b->updateframenum, n * 4)) return 1;
	if (same("visiblebits", 0, a->visiblebits, b->visiblebits, (n + 7) / 8) || same_states("states5", a->states, b->states, n) || SAME("chaincounts", 0, a->prioritychaincounts, b->prioritychaincounts)) return 1;
	for (i = 0;i < ENTITYFRAME5_PRIORITYLEVELS;i++) if (same("chain", i, a->prioritychains[i], b->prioritychains[i], a->prioritychaincounts[i] * 2)) return 1;
	for (i = 0;i < ENTITYFRAME5_MAXPACKETLOGS;i++)
	{
		const entityframe5_packetlog_t *p = a->packetlog + i, *q = b->packetlog + i;
		if (p->packetnumber != q->packetnumber || p->numstates != q->numstates || same("packetlog", i, p->states, q->states, p->numstates * sizeof(p->states[0])) || SAME("packetlog stats", i, p->statsdeltabits, q->statsdeltabits)) return fail("packetlog %d", i);
	}
	return 0;
}

// both sides, each with its own state; Host_Error ends the side
#define BOTH(c, r) do { \
	unsigned seed_ = rnd(); int next_[2]; \
	srand(seed_); ents_side = 0; if (!setjmp(ents_jump)) { c; } next_[0] = rand(); \
	srand(seed_); ents_side = 1; if (!setjmp(ents_jump)) { r; } next_[1] = rand(); \
	ents_side = 0; if (next_[0] != next_[1]) fail("calls of rand()"); } while (0)

static void setcvar(cvar_t *c, float v) { c->value = v; c->integer = (int)v; }
static prvm_edict_t ents_edicts[MAX_EDICTS]; static int ents_fields[MAX_EDICTS][2]; static int ents_globals[2][64];
static unsigned char ents_msgdata[2][1 << 18], ents_netdata[2][1 << 18]; static sizebuf_t ents_net[2];
static int ents_sendsize; static edict_engineprivate_t ents_priv[512];

// SendEntity of a program: writes something, or changes its mind
static void ents_execute(struct prvm_prog_s *prog, func_t f, const char *error)
{
	int *g = prog->globals.ip, i, n; unsigned h = ents_hash(f, g[40]);
	ents_print("call %d %d %d %f %s", (int)f, g[40], g[OFS_PARM0], prog->globals.fp[OFS_PARM1], error);
	n = ents_sendsize ? h % ents_sendsize : 0;
	for (i = 0;i < n;i++) MSG_WriteByte(sv.writeentitiestoclient_msg, h >> (i & 3) * 8);
	if (!ents_quiet && h % 11 == 3) ents_error("QC\n");
	prog->globals.fp[OFS_RETURN] = h % 7 != 0;
}

static void ents_release(int s)
{
	int i; client_state_t *c = &ents_cl[s];
	if (c->engineskeletonobjects) for (i = 0;i < MAX_EDICTS;i++) ents_free(c->engineskeletonobjects[i].relativetransforms);
	ents_free(c->engineskeletonobjects); ents_free(c->entities); ents_free(c->entities_active); ents_free(c->scores); ents_free(c->csqcrenderentities);
	ents_free(c->entitydatabaseqw); ents_free(c->entitydatabase);
	if (c->entitydatabase4) C_EntityFrame4_FreeDatabase(c->entitydatabase4);
	ents_free(ents_svs[s].clients); ents_svs[s].clients = NULL;
	memset(c, 0, sizeof(*c));
}

// a new game; `plain`: values of a game, no odd ones
static void ents_setup(unsigned long long seed, int protocol, int plain)
{
	int i, j, k, s;
	client_state_t *c = &ents_cl[0]; double t;
	ents_rng = seed * 0x9e3779b97f4a7c15ull + 12345; ents_failure[0] = 0; ents_quiet = 0;
	for (s = 0;s < 2;s++) { ents_release(s); ents_log[s].len = 0; if (ents_log[s].text) ents_log[s].text[0] = 0; }
	for (i = 0;i < 256;i++) for (j = 0;j < 3;j++) { ents_palette_rgb[i][j] = rnd(); ents_palette_rgb_pantscolormap[i & 15][j] = rnd(); ents_palette_rgb_shirtcolormap[i & 15][j] = rnd(); }
	for (i = 0;i < 16;i++)
	{
		model_t *m = ents_models + i;
		memset(m, 0, sizeof(*m));
		m->type = ri(3) ? mod_alias : ri(2) ? mod_sprite : mod_brushq3; m->numframes = plain ? 32 : ri(33); m->numskins = ri(5); m->effects = one(3) ? 1 << ri(31) : 0; m->num_bones = ri(3) ? ri(6) : ri(20);
		m->soundfromcenter = one(4); m->animscenes = one(8) ? NULL : ents_scenes[i];
		for (j = 0;j < 3;j++) { m->normalmins[j] = rf(100); m->normalmaxs[j] = rf(100); m->yawmins[j] = rf(100); m->yawmaxs[j] = rf(100); m->rotatedmins[j] = rf(100); m->rotatedmaxs[j] = rf(100); }
		for (j = 0;j < 32;j++) { animscene_t *a = ents_scenes[i] + j; a->firstframe = ri(500); a->framecount = one(3) ? 1 : ri(30) + (one(9) ? 0 : 1); a->loop = ri(2); a->framerate = one(5) ? 10 : rf(30) + 31; }
	}
	setcvar(&ents_developer_networkentities, plain ? 0 : one(2) ? 0 : ri(12)); setcvar(&ents_developer_extra, !plain && one(3));
	setcvar(&ents_r_lerpsprites, ri(2)); setcvar(&ents_r_lerpmodels, plain || ri(4)); setcvar(&ents_cl_nettimesyncboundmode, ri(3)); setcvar(&ents_cl_lerpexcess, ri(2) ? 0 : ri(10) * 0.1f); setcvar(&ents_cl_nolerp, !plain && one(8));
	setcvar(&ents_cl_itembobheight, ri(2) * 8); setcvar(&ents_cl_itembobspeed, ri(2) ? 0.5f : 1); setcvar(&ents_cl_lerpanim_maxdelta_server, 0.1f); setcvar(&ents_cl_lerpanim_maxdelta_framegroups, 0.1f + ri(3) * 0.2f);
	setcvar(&ents_r_fullbright, one(5)); setcvar(&ents_cl_noplayershadow, one(3)); setcvar(&ents_cl_deathnoviewmodel, ri(2)); setcvar(&ents_cl_rollangle, ri(3)); setcvar(&ents_cl_rollspeed, 200); setcvar(&ents_sv_sendentities_csqc_randomize_order, ri(3));
	ents_gamemode = plain ? GAME_XONOTIC : one(3) ? GAME_TENEBRAE : one(2) ? GAME_TRANSFUSION : one(2) ? GAME_NEXUIZ : GAME_NORMAL;
	Matrix4x4_CreateFromQuakeEntity(&viewmodelmatrix_nobob, rf(4000), rf(4000), rf(4000), rf(90), rf(180), 0, 0.3); Matrix4x4_CreateFromQuakeEntity(&viewmodelmatrix_withbob, rf(4000), rf(4000), rf(4000), rf(90), rf(180), rf(10), 0.3);
	ents_sendsize = ri(4) ? ri(60) : 0;

	// the client
	t = ri(100000) * 0.01 + 1;
	c->mtime[1] = t; c->mtime[0] = t + ri(10) * 0.01; c->time = t + rf(0.1f); c->oldtime = c->time - 0.01;
	c->maxclients = 1 + ri(16); c->num_entities = c->maxclients + 1; c->playerentity = 1 + ri(c->maxclients); c->viewentity = ri(5) ? c->playerentity : 1 + ri(40);
	c->max_entities = 256; c->intermission = one(4); c->movement_predicted = ri(2); c->fixangle[0] = one(3); c->fixangle[1] = one(3); c->qw_modelindex_player = ri(16); c->cmd.cursor_entitynumber = ri(40);
	for (i = 0;i < 3;i++)
	{
		c->movement_origin[i] = rf(4000); c->viewangles[i] = rf(180);
		for (j = 0;j < 2;j++) { c->mviewangles[j][i] = rf(180); c->mpunchangle[j][i] = rf(20); c->mpunchvector[j][i] = rf(20); c->mvelocity[j][i] = rf(900); c->mviewzoom[j] = rf(1); }
	}
	for (i = 1;i < 16;i++) c->model_precache[i] = one(12) ? NULL : ents_models + i;
	for (i = 0;i < MAX_CL_STATS;i++) c->stats[i] = one(3) ? 0 : ri(200) - 20;
	for (i = 1;i < 64;i++) c->csqc_server2csqcentitynumber[i] = one(3) ? ri(8) : 0;
	for (i = 0;i < QW_UPDATE_BACKUP;i++) c->qw_deltasequence[i] = -1;
	ents_cls[0].protocol = protocol; ents_cls[0].demoplayback = one(4); ents_cls[0].timedemo = !plain && one(8); ents_cls[0].qw_incoming_sequence = ri(1000); ents_cls[0].qw_outgoing_sequence = ents_cls[0].qw_incoming_sequence + ri(5);
	ents_cl[1] = ents_cl[0]; ents_cls[1] = ents_cls[0];
	{ // the parts in memory of their own
		scoreboard_t *scores = one(4) ? NULL : ents_alloc(sizeof(scoreboard_t) * c->maxclients);
		entity_render_t *cs = ents_alloc(sizeof(entity_render_t) * 8); entity_t *e = ents_alloc(sizeof(entity_t) * 256);
		if (scores) for (i = 0;i < c->maxclients;i++) scores[i].colors = ri(256);
		for (i = 1;i < 8;i++) { cs[i].entitynumber = ri(2) * i; cs[i].flags = rnd(); cs[i].model = one(3) ? NULL : ents_models + ri(16); Matrix4x4_CreateFromQuakeEntity(&cs[i].matrix, rf(4000), rf(4000), rf(4000), rf(90), rf(180), rf(180), 1); }
		for (i = 0;i < 256;i++)
		{
			e[i].state_baseline = defaultstate; e[i].state_baseline.number = i; e[i].state_baseline.origin[1] = ri(100); e[i].state_baseline.modelindex = ri(16); e[i].state_baseline.active = ACTIVE_NETWORK;
			e[i].state_previous = e[i].state_current = defaultstate; e[i].state_current.number = i;
		}
		for (s = 0;s < 2;s++)
		{
			ents_cl[s].scores = scores ? memcpy(ents_alloc(ents_size(scores)), scores, ents_size(scores)) : NULL;
			ents_cl[s].csqcrenderentities = memcpy(ents_alloc(ents_size(cs)), cs, ents_size(cs));
			ents_cl[s].entities = memcpy(ents_alloc(ents_size(e)), e, ents_size(e)); ents_cl[s].entities_active = ents_alloc(MAX_EDICTS); ents_cl[s].max_brushmodel_entities = MAX_EDICTS;
		}
		ents_free(scores); ents_free(cs); ents_free(e);
	}

	// the server
	k = 100 + ri(400);
	for (i = 0;i < 512;i++)
	{
		entity_state_t *b = &ents_priv[i].baseline;
		*b = defaultstate; b->modelindex = ri(16); b->frame = ri(3); b->skin = ri(3); b->colormap = ri(3); b->effects = ri(3); if (one(3)) b->origin[ri(3)] = 5; if (one(3)) b->angles[ri(3)] = 5;
	}
	for (i = 0;i < MAX_EDICTS;i++) { ents_edicts[i].fields.ip = (prvm_int_t *)ents_fields[i]; ents_edicts[i].priv.server = ents_priv + (i & 511); ents_fields[i][0] = 0; ents_fields[i][1] = ri(3); }
	for (s = 0;s < 2;s++)
	{
		prvm_prog_t *p = &ents_progs[s][PRVM_PROG_SERVER];
		p->edicts = ents_edicts; p->num_edicts = k; p->max_edicts = max(k, 512); p->fieldoffsets.SendEntity = 0; p->fieldoffsets.classname = 1; p->globaloffsets.self = 40; p->globals.ip = (prvm_int_t *)ents_globals[s]; p->ExecuteProgram = ents_execute;
		memset(ents_globals[s], 0, sizeof(ents_globals[s]));
		ents_sv[s].time = t; ents_sv[s].protocol = protocol; ents_svs[s].maxclients = c->maxclients;
		for (i = 0;i < 16;i++) ents_sv[s].models[i] = c->model_precache[i];
		ents_sv[s].writeentitiestoclient_clientnumber = 0; ents_sv[s].writeentitiestoclient_cliententitynumber = c->playerentity; ents_sv[s].writeentitiestoclient_msg = &ents_net[s];
		ents_svs[s].clients = ents_host_client[s] = ents_alloc(sizeof(client_t));
		memset(&ents_net[s], 0, sizeof(sizebuf_t)); ents_net[s].data = ents_netdata[s]; ents_net[s].maxsize = 65536;
		memset(&ents_message[s], 0, sizeof(sizebuf_t)); ents_message[s].data = ents_msgdata[s]; ents_message[s].maxsize = 65536;
	}
	for (i = 0;i < MAX_CL_STATS;i++) { j = one(3) ? rnd() : ri(300); ents_host_client[0]->stats[i] = ents_host_client[1]->stats[i] = j; }
}

// the entities of the server
#define WORLD 160
static entity_state_t ents_world[WORLD]; static const entity_state_t *ents_visible[WORLD]; static int ents_num, ents_numvisible;
static matrix4x4_t ents_bones[WORLD][24];

// the engine writes 16 bit angles to DP1-4 clients, which read 8 bits, except with low precision: only games in which all
// entities have that are read as they were written
static int ents_low;

static void ents_change(int i, int plain)
{
	entity_state_t *s = ents_world + i; int j, k;
	for (k = ri(plain ? 3 : 6);k >= 0;k--)
		switch (ri(20))
		{
		case 0: case 1: case 2: for (j = 0;j < 3;j++) if (ri(3)) s->origin[j] = plain ? rf(4096) : rcoord(); break;
		case 3: case 4: for (j = 0;j < 3;j++) if (ri(3)) s->angles[j] = plain ? rf(180) : rangle(); break;
		case 5: s->modelindex = ri(plain ? 16 : 20) ? ri(16) : rnd(); break;
		case 6: case 7: s->frame = ri(20) ? ri(40) : rnd(); break;
		case 8: s->effects = one(3) ? rnd() : one(2) ? 0 : 1 << ri(31); break;
		case 9: s->alpha = one(2) ? 255 : rnd(); s->scale = one(2) ? 16 : rnd(); break;
		case 10: s->colormap = rnd(); s->skin = one(2) ? ri(6) : rnd(); break;
		case 11: s->flags = one(2) ? 0 : rnd(); if (plain) s->flags &= ~(RENDER_COMPLEXANIMATION | RENDER_LOWPRECISION | RENDER_GLOWTRAIL); break;
		case 12: s->tagentity = one(2) ? 0 : one(8) ? rnd() % 700 : ents_world[ri(ents_num)].number; s->tagindex = ri(12); break;
		case 13: s->glowsize = one(2) ? 0 : rnd(); s->glowcolor = one(2) ? 254 : rnd(); break;
		case 14: for (j = 0;j < 4;j++) s->light[j] = one(3) ? 0 : rnd(); s->lightstyle = ri(40); s->lightpflags = one(2) ? 0 : rnd(); break;
		case 15: for (j = 0;j < 3;j++) { s->colormod[j] = one(2) ? 32 : rnd(); s->glowmod[j] = one(2) ? 32 : rnd(); } break;
		case 16: s->traileffectnum = one(2) ? 0 : ri(100); s->internaleffects = ri(4); break;
		case 17: s->active = ri(8) ? ACTIVE_NETWORK : ri(3); break;
		case 18:
			for (j = 0;j < 4;j++) { s->framegroupblend[j].frame = ri(32); s->framegroupblend[j].lerp = one(3) ? 0 : ri(256) / 255.0f; s->framegroupblend[j].start = ents_sv[0].time - rf(plain ? 1 : 70); }
			break;
		case 19:
			// its bones, for complex animation without framegroups
			s->skeletonobject.model = NULL; s->skeletonobject.relativetransforms = NULL;
			if (!plain && ri(2))
			{
				if (s->modelindex < 16 && ents_cl[0].model_precache[s->modelindex]) s->skeletonobject.model = ents_cl[0].model_precache[s->modelindex];
				if (!s->skeletonobject.model) break;
				s->skeletonobject.relativetransforms = ents_bones[i]; s->flags |= RENDER_COMPLEXANIMATION;
				for (j = 0;j < 24;j++) { float q[4], l; q[0] = rf(1); q[1] = rf(1); q[2] = rf(1); q[3] = rf(1); l = 1 / (sqrtf(q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]) + 1e-6f); Matrix4x4_FromOriginQuat(&ents_bones[i][j], rf(100), rf(100), rf(100), q[0] * l, q[1] * l, q[2] * l, q[3] * l); }
			}
			break;
		}
	if (ents_low) s->flags |= RENDER_LOWPRECISION;
	for (j = 0;j < 3;j++) s->netcenter[j] = s->origin[j] + 10;
	s->time = ents_sv[0].time;
}

static void ents_makeworld(int num, int maxnumber, int plain)
{
	int i, n = 0, k, p = ents_sv[0].protocol;
	ents_low = (p == PROTOCOL_DARKPLACES1 || p == PROTOCOL_DARKPLACES2 || p == PROTOCOL_DARKPLACES3 || p == PROTOCOL_DARKPLACES4) && (plain || ri(3));
	ents_num = num;
	for (i = 0;i < num;i++)
	{
		n += plain ? 1 : 1 + ri(max(1, 2 * (maxnumber - n) / (num - i) - 1)); n = min(n, maxnumber - (num - 1 - i));
		ents_world[i] = defaultstate; ents_world[i].number = n; ents_world[i].active = ACTIVE_NETWORK;
		for (k = 0;k < 6;k++) ents_change(i, plain);
	}
}

static void ents_step(int plain)
{
	int i;
	for (i = 0;i < ents_num;i++) if (one(plain ? 2 : 4)) ents_change(i, plain);
	if (!plain && one(6)) for (i = 0;i < 60;i++) ents_change(ri(ents_num), 0);
	ents_numvisible = 0;
	for (i = 0;i < ents_num;i++) if (plain || (one(30) ? 0 : ri(12))) ents_visible[ents_numvisible++] = ents_world + i;
	if (!plain && one(25)) ents_numvisible = 0;
}

// what the client does with it each frame
static int ents_frame(void)
{
	int k;
	double t = rf(0.05f) + (ents_cl[0].mtime[0] + ents_cl[0].mtime[1]) * 0.5; int interp = ri(5) != 0;
	ents_cl[0].oldtime = ents_cl[1].oldtime = ents_cl[0].time; ents_cl[0].time = ents_cl[1].time = t;
	r_refdef.scene.numlights = 0;
#define FRAME(S) ents_print("%a\n", S##_CL_LerpPoint()); S##_CL_LerpPlayer(rf_); \
	for (k = 1;k < cl.num_entities;k++) S##_CL_UpdateNetworkEntity(cl.entities + k, 32, interp); \
	for (k = 1;k < cl.num_entities;k++) { S##_CL_UpdateNetworkEntityTrail(cl.entities + k); r_refdef.scene.numlights = k & 1 ? 0 : MAX_DLIGHTS - 1; S##_CL_LinkNetworkEntity(cl.entities + k); } \
	S##_CL_UpdateViewModel()
	{ float rf_ = rf(1); BOTH(FRAME(C), FRAME(R)); }
	if (same_log("frame") || same_client("frame")) return 1;
	for (k = 1;k < ents_cl[0].num_entities;k++) if (same_entity("updated", k, ents_cl[0].entities + k, ents_cl[1].entities + k)) return 1;
	return 0;
}

static int ents_newmessage(int damage)
{
	int s, i, n = ents_net[0].cursize;
	memcpy(ents_msgdata[0], ents_netdata[0], n);
	if (damage) // truncated, bytes changed, or something else altogether
	{
		if (one(3)) n = ri(n + 1);
		else if (one(3)) { n = ri(400); for (i = 0;i < n;i++) ents_msgdata[0][i] = one(3) ? 0 : rnd(); }
		else for (i = ri(6);i >= 0 && n;i--) ents_msgdata[0][ri(n)] = one(3) ? 255 : rnd();
	}
	memcpy(ents_msgdata[1], ents_msgdata[0], n);
	for (s = 0;s < 2;s++)
	{
		ents_message[s].cursize = n; ents_message[s].readcount = 0; ents_message[s].badread = 0;
		ents_cl[s].mtime[1] = ents_cl[s].mtime[0]; ents_cl[s].mtime[0] = ents_sv[s].time;
	}
	return n;
}

#define FAILED (ents_failure[0] != 0)
#define NEXTTIME() do { double d_ = 0.01 + ri(12) * 0.01; ents_sv[0].time += d_; ents_sv[1].time += d_; } while (0)

// any entity number may come: growing to it in small steps is quadratic, and only done in the games with lower ones
static void ents_expandall(void) { BOTH(C_CL_ExpandEntities(MAX_EDICTS - 1), R_CL_ExpandEntities(MAX_EDICTS - 1)); }

// DP5 and up: frames, stats, losses and acks; what the server writes is what the client reads
int ents_test5(unsigned long long seed, int protocol, int steps)
{
	entityframe5_database_t *d[2] = {0, 0}; int step, s, ack;
	int damage = seed % 3 == 0;
	ents_setup(seed, protocol, 0);
	if (seed % 23 == 5) steps /= 6; // the highest numbers: slow to compare
	ents_makeworld(1 + ri(WORLD - 1), seed % 23 == 5 ? 32767 : seed % 7 == 5 ? 3000 : WORLD + ri(400), 0);
	for (s = 0;s < 2;s++) { ents_side = s; d[s] = C_EntityFrame5_AllocDatabase(NULL); ents_progs[s][PRVM_PROG_SERVER].max_edicts = max(512, (ents_world[ents_num - 1].number + 256) & ~255); }
	if (damage || seed % 23 == 5) ents_expandall();
	for (step = 0;step < steps && !FAILED;step++)
	{
		int maxsize = one(3) ? 60000 : one(6) ? ri(40) : 40 + ri(1400), stat = ri(MAX_CL_STATS), value = one(3) ? rnd() : ri(300), empty = ri(2), view = one(5) ? ri(ents_num) : ents_cl[0].playerentity, wrote[2]; unsigned move = rnd();
		NEXTTIME(); ents_step(0);
		for (s = 0;s < 2;s++) { ents_net[s].cursize = 0; ents_host_client[s]->stats[stat] = value; ents_host_client[s]->statsdeltabits[stat >> 3] |= 1 << (stat & 7); }
		wrote[0] = wrote[1] = -1;
		BOTH(wrote[0] = C_EntityFrame5_WriteFrame(&ents_net[0], maxsize, d[0], ents_numvisible, ents_visible, view, move, empty),
			wrote[1] = R_EntityFrame5_WriteFrame(&ents_net[1], maxsize, d[1], ents_numvisible, ents_visible, view, move, empty));
		if (wrote[0] != wrote[1]) fail("wrote %d %d", wrote[0], wrote[1]);
		if (same_log("write5") || same_message("write5", &ents_net[0], &ents_net[1]) || same_database5(d[0], d[1]) || SAME("stats", 0, ents_host_client[0]->statsdeltabits, ents_host_client[1]->statsdeltabits)) break;
		if (ri(6))
		{
			int at = 0, n = ents_newmessage(damage && one(3));
			// the stats before it
			while (at < n && (ents_msgdata[0][at] == svc_updatestat || ents_msgdata[0][at] == svc_updatestatubyte)) at += ents_msgdata[0][at] == svc_updatestat ? 6 : 3;
			ents_message[0].readcount = ents_message[1].readcount = min(at + 1, n);
			BOTH(C_EntityFrame5_CL_ReadFrame(), R_EntityFrame5_CL_ReadFrame());
			if (same_log("read5") || same_message("read5", &ents_message[0], &ents_message[1]) || same_client("read5")) break;
		}
		if (ri(3)) ents_frame();
		ack = d[0]->latestframenum - ri(one(6) ? 80 : 4);
		if (one(4)) BOTH(C_EntityFrame5_LostFrame(d[0], ack), R_EntityFrame5_LostFrame(d[1], ack));
		else if (ri(3)) BOTH(C_EntityFrame5_AckFrame(d[0], ack), R_EntityFrame5_AckFrame(d[1], ack));
		if (!FAILED && !same_log("ack5")) same_database5(d[0], d[1]) || SAME("stats", 0, ents_host_client[0]->statsdeltabits, ents_host_client[1]->statsdeltabits);
	}
	for (s = 0;s < 2;s++) { ents_side = s; C_EntityFrame5_FreeDatabase(d[s]); }
	return FAILED;
}

// DP4
int ents_test4(unsigned long long seed, int protocol, int steps)
{
	entityframe4_database_t *d[2]; int step, s, ack;
	int damage = seed % 3 == 0;
	ents_setup(seed, protocol, 0);
	if (seed % 23 == 5) steps /= 6; // the highest numbers: slow to compare
	ents_makeworld(1 + ri(WORLD - 1), seed % 23 == 5 ? 6000 : seed % 7 == 5 ? 3000 : WORLD + ri(400), 0);
	for (s = 0;s < 2;s++) { ents_side = s; d[s] = s ? R_EntityFrame4_AllocDatabase(NULL) : C_EntityFrame4_AllocDatabase(NULL); }
	if (damage || seed % 23 == 5) ents_expandall();
	for (step = 0;step < steps && !FAILED;step++)
	{
		int maxsize = one(3) ? 60000 : one(6) ? ri(40) : 40 + ri(1400), wrote[2];
		// a skipped update of a low precision origin is misread (by the C, too), and then there can be any number: from
		// there on every frame copies all entities
		if (ents_cl[0].num_entities > 8000 && one(4)) break;
		NEXTTIME(); ents_step(0);
		if (one(5)) { int e = 1 + ri(300); ents_fields[e][0] = ri(2); }
		ents_net[0].cursize = ents_net[1].cursize = 0; wrote[0] = wrote[1] = -1;
		BOTH(wrote[0] = C_EntityFrame4_WriteFrame(&ents_net[0], maxsize, d[0], ents_numvisible, ents_visible), wrote[1] = R_EntityFrame4_WriteFrame(&ents_net[1], maxsize, d[1], ents_numvisible, ents_visible));
		if (wrote[0] != wrote[1]) fail("wrote %d %d", wrote[0], wrote[1]);
		if (same_log("write4") || same_message("write4", &ents_net[0], &ents_net[1]) || same_database4(d[0], d[1])) break;
		if (wrote[0] == 1 && ri(6))
		{
			ents_newmessage(damage && one(3)); ents_message[0].readcount = ents_message[1].readcount = min(1, ents_message[0].cursize);
			BOTH(C_EntityFrame4_CL_ReadFrame(), R_EntityFrame4_CL_ReadFrame());
			if (same_log("read4") || same_message("read4", &ents_message[0], &ents_message[1]) || same_client("read4") || same_database4(ents_cl[0].entitydatabase4, ents_cl[1].entitydatabase4)) break;
		}
		if (one(3)) ents_frame();
		ack = one(10) ? -1 : d[0]->latestframenumber - (ri(3) ? 0 : ri(4));
		if (ri(3))
		{
			int mode = ri(2); int r[2] = {-1, -1};
			BOTH(r[0] = C_EntityFrame4_AckFrame(d[0], ack, mode), r[1] = R_EntityFrame4_AckFrame(d[1], ack, mode));
			if (r[0] != r[1]) fail("ack4 %d %d", r[0], r[1]);
		}
		if (!FAILED && !same_log("ack4")) same_database4(d[0], d[1]);
	}
	for (s = 0;s < 2;s++) { ents_side = s; C_EntityFrame4_FreeDatabase(d[s]); }
	return FAILED;
}

// DP1 to DP3
int ents_test1(unsigned long long seed, int protocol, int steps)
{
	entityframe_database_t *d[2]; int step, s, ack;
	int damage = seed % 3 == 0;
	ents_setup(seed, protocol, 0);
	if (seed % 23 == 5) steps /= 6; // the highest numbers: slow to compare
	ents_makeworld(1 + ri(WORLD - 1), seed % 23 == 5 ? 32767 : seed % 7 == 5 ? 3000 : WORLD + ri(400), 0);
	for (s = 0;s < 2;s++) { ents_side = s; d[s] = C_EntityFrame_AllocDatabase(NULL); }
	if (damage || seed % 23 == 5) ents_expandall();
	for (step = 0;step < steps && !FAILED;step++)
	{
		int view = ents_cl[0].playerentity;
		NEXTTIME(); ents_step(0);
		if (one(5)) { int e = 1 + ri(300); ents_fields[e][0] = ri(2); }
		if (one(40)) { int j = one(2) ? 1 : ri(100); d[0]->latestframenum += j; d[1]->latestframenum += j; }
		if (one(40)) { int j = 0x7ffffff0 / MAX_ENTITY_DATABASE * MAX_ENTITY_DATABASE; if (d[0]->numframes && d[0]->frames[0].firstentity < 100000) for (s = 0;s < 2;s++) for (ack = 0;ack < d[s]->numframes;ack++) { d[s]->frames[ack].firstentity += j - 20 * MAX_ENTITY_DATABASE; d[s]->frames[ack].endentity += j - 20 * MAX_ENTITY_DATABASE; } }
		ents_net[0].cursize = ents_net[1].cursize = 0;
		BOTH(C_EntityFrame_WriteFrame(&ents_net[0], 60000, d[0], ents_numvisible, ents_visible, view), R_EntityFrame_WriteFrame(&ents_net[1], 60000, d[1], ents_numvisible, ents_visible, view));
		if (same_log("write1") || same_message("write1", &ents_net[0], &ents_net[1]) || same_database(d[0], d[1])) break;
		if (ri(6))
		{
			ents_newmessage(damage && one(3)); ents_message[0].readcount = ents_message[1].readcount = min(1, ents_message[0].cursize);
			BOTH(C_EntityFrame_CL_ReadFrame(), R_EntityFrame_CL_ReadFrame());
			if (same_log("read1") || same_message("read1", &ents_message[0], &ents_message[1]) || same_client("read1") || same_database(ents_cl[0].entitydatabase, ents_cl[1].entitydatabase)) break;
			if (C_EntityFrame_MostRecentlyRecievedFrameNum(ents_cl[0].entitydatabase) != R_EntityFrame_MostRecentlyRecievedFrameNum(ents_cl[1].entitydatabase)) fail("recent");
		}
		if (one(3)) ents_frame();
		if (ri(3)) { ack = d[0]->latestframenum - ri(4); BOTH(C_EntityFrame_AckFrame(d[0], ack), R_EntityFrame_AckFrame(d[1], ack)); }
		if (!FAILED && !same_log("ack1")) same_database(d[0], d[1]);
	}
	for (s = 0;s < 2;s++) ents_free(d[s]);
	return FAILED;
}

// Quake, Nehahra and BJP
int ents_testnq(unsigned long long seed, int protocol, int steps)
{
	int step; int damage = seed % 3 == 0;
	ents_setup(seed, protocol, 0);
	if (seed % 23 == 5) steps /= 6; // the highest numbers: slow to compare
	ents_makeworld(1 + ri(WORLD - 1), seed % 23 == 5 ? 6000 : seed % 7 == 5 ? 3000 : WORLD + ri(400), 0);
	if (damage || seed % 23 == 5) ents_expandall();
	for (step = 0;step < steps && !FAILED;step++)
	{
		int maxsize = one(3) ? 60000 : 40 + ri(1400), wrote[2] = {-1, -1};
		NEXTTIME(); ents_step(0);
		if (one(5)) { int e = 1 + ri(300); ents_fields[e][0] = ri(2); }
		ents_net[0].cursize = ents_net[1].cursize = 0;
		BOTH(wrote[0] = C_EntityFrameQuake_WriteFrame(&ents_net[0], maxsize, ents_numvisible, ents_visible), wrote[1] = R_EntityFrameQuake_WriteFrame(&ents_net[1], maxsize, ents_numvisible, ents_visible));
		if (wrote[0] != wrote[1]) fail("wrote %d %d", wrote[0], wrote[1]);
		if (same_log("writenq") || same_message("writenq", &ents_net[0], &ents_net[1])) break;
		ents_newmessage(damage && one(3));
#define READNQ(S) while (cl_message.readcount < cl_message.cursize && !cl_message.badread) S##_EntityFrameQuake_ReadEntity(MSG_ReadByte(&cl_message) & 127); S##_EntityFrameQuake_ISeeDeadEntities()
		BOTH(READNQ(C), READNQ(R));
		if (same_log("readnq") || same_message("readnq", &ents_message[0], &ents_message[1]) || same_client("readnq")) break;
		if (one(3)) ents_frame();
	}
	return FAILED;
}

// QuakeWorld: there is no server for it, so the packets are made here
int ents_testqw(unsigned long long seed, int steps)
{
	int step, s, i, j; int damage = seed % 3 == 0;
	ents_setup(seed, PROTOCOL_QUAKEWORLD, 0);
	for (step = 0;step < steps && !FAILED;step++)
	{
		sizebuf_t *m = &ents_net[0];
		int delta = ri(4) != 0, from = 0, n = 0, count = one(10) ? 80 : ri(30), old = -1;
		NEXTTIME(); m->cursize = 0;
		for (s = 0;s < 2;s++)
		{
			ents_cls[s].qw_incoming_sequence++; ents_cls[s].qw_outgoing_sequence = ents_cls[0].qw_incoming_sequence + (one(12) ? 70 : 1);
			ents_cls[1].qw_outgoing_sequence = ents_cls[0].qw_outgoing_sequence;
		}
		if (ents_cl[0].qw_validsequence && ri(8)) old = ents_cl[0].qw_validsequence;
		for (s = 0;s < 2;s++) ents_cl[s].qw_deltasequence[ents_cls[0].qw_incoming_sequence & QW_UPDATE_MASK] = old;
		if (delta) from = one(12) ? rnd() : old;
		// players
		for (i = ri(4);i > 0;i--)
		{
			int flags = rnd() & 0xffff;
			MSG_WriteByte(m, one(20) ? 255 : one(2) ? ents_cl[0].playerentity - 1 : ri(32)); MSG_WriteShort(m, flags);
			for (j = 0;j < 7;j++) MSG_WriteByte(m, rnd());
			for (j = ri(40);j > 0;j--) MSG_WriteByte(m, rnd());
			ents_newmessage(damage && one(3)); ents_cl[0].mtime[1] = ents_cl[1].mtime[1] = ents_cl[0].mtime[0] - 0.05;
			BOTH(C_EntityStateQW_ReadPlayerUpdate(), R_EntityStateQW_ReadPlayerUpdate());
			if (same_log("player") || same_message("player", &ents_message[0], &ents_message[1])) return 1;
			m->cursize = 0;
		}
		if (delta) MSG_WriteByte(m, from);
		for (i = 0;i < count;i++)
		{
			int bits = one(6) ? QW_U_REMOVE : rnd() & 0xfe00 & ~QW_U_REMOVE, more = rnd() & 0xff;
			n += 1 + ri(one(8) ? 200 : 6); if (n > 511) break;
			MSG_WriteShort(m, n | bits);
			if (bits & QW_U_REMOVE) { if (one(2) && (bits & QW_U_MOREBITS)) MSG_WriteByte(m, more); continue; }
			if (bits & QW_U_MOREBITS) { MSG_WriteByte(m, more); bits |= more; }
#define QWFIELD(b, c, w) if (bits & (b)) MSG_Write##w(m, c)
			QWFIELD(QW_U_MODEL, ri(20), Byte); QWFIELD(QW_U_FRAME, ri(40), Byte); QWFIELD(QW_U_COLORMAP, rnd(), Byte); QWFIELD(QW_U_SKIN, rnd(), Byte); QWFIELD(QW_U_EFFECTS, rnd(), Byte);
			QWFIELD(QW_U_ORIGIN1, rnd(), Short); QWFIELD(QW_U_ANGLE1, rnd(), Byte); QWFIELD(QW_U_ORIGIN2, rnd(), Short); QWFIELD(QW_U_ANGLE2, rnd(), Byte); QWFIELD(QW_U_ORIGIN3, rnd(), Short); QWFIELD(QW_U_ANGLE3, rnd(), Byte);
		}
		MSG_WriteShort(m, 0);
		ents_newmessage(damage && one(3));
		BOTH(C_EntityFrameQW_CL_ReadFrame(delta), R_EntityFrameQW_CL_ReadFrame(delta));
		if (same_log("readqw") || same_message("readqw", &ents_message[0], &ents_message[1]) || same_client("readqw")) break;
		if (one(3)) ents_frame();
	}
	return FAILED;
}

// CSQC entities
int ents_testcsqc(unsigned long long seed, int steps)
{
	int step, s, i, n, frame = 1; unsigned short numbers[WORLD];
	ents_setup(seed, PROTOCOL_DARKPLACES7, 0);
	for (s = 0;s < 2;s++) { ents_host_client[s]->csqcentityframe_lastreset = -1; for (i = 0;i < NUM_CSQCENTITYDB_FRAMES;i++) ents_host_client[s]->csqcentityframehistory[i].framenum = -1; }
	for (i = 1;i < 600;i++) ents_fields[i][0] = one(3) ? 0 : ri(1000);
	for (step = 0;step < steps && !FAILED;step++)
	{
		int maxsize = one(3) ? 60000 : 40 + ri(1400), wrote[2] = {-1, -1}, edicts = ents_progs[0][PRVM_PROG_SERVER].num_edicts, start = one(6) ? ri(1500) : 0;
		for (i = 0;i < 10;i++) ents_fields[1 + ri(600)][0] = one(4) ? 0 : ri(1000);
		for (n = 0, i = ri(4);n < WORLD && (i += 1 + ri(8)) < edicts;n++) numbers[n] = i;
		if (n && !numbers[0]) numbers[0] = 1;
		for (i = ri(40);i > 0;i--) { int e = 1 + ri(edicts - 1), f = one(2) ? 1 << ri(24) : rnd() & 0xffffff; ents_host_client[0]->csqcentitysendflags[e] |= f; ents_host_client[1]->csqcentitysendflags[e] |= f; }
		if (one(10)) ents_progs[0][PRVM_PROG_SERVER].num_edicts = ents_progs[1][PRVM_PROG_SERVER].num_edicts = min(500, edicts + ri(50));
		ents_net[0].cursize = ents_net[1].cursize = start;
		BOTH(wrote[0] = C_EntityFrameCSQC_WriteFrame(&ents_net[0], maxsize, n, numbers, frame), wrote[1] = R_EntityFrameCSQC_WriteFrame(&ents_net[1], maxsize, n, numbers, frame));
		if (wrote[0] != wrote[1]) fail("wrote %d %d", wrote[0], wrote[1]);
		if (same_log("writecsqc") || same_message("writecsqc", &ents_net[0], &ents_net[1]) || SAME("globals", 0, ents_globals[0], ents_globals[1])) break;
		if (one(3)) { int lost = frame - ri(one(5) ? 300 : 6); BOTH(C_EntityFrameCSQC_LostFrame(&ents_svs[0].clients[0], lost), R_EntityFrameCSQC_LostFrame(&ents_svs[1].clients[0], lost)); }
		if (!same_log("lostcsqc")) SAME("client", 0, *ents_host_client[0], *ents_host_client[1]);
		frame += one(5) ? 1 + ri(4) : 1;
	}
	return FAILED;
}

// VM_FrameBlendFromFrameGroupBlend and CL_UpdateRenderEntity on their own, with whatever CSQC may give them
int ents_testblend(unsigned long long seed, int count)
{
	static entity_render_t e[2]; int i, k, s;
	ents_setup(seed, PROTOCOL_DARKPLACES7, 0);
	for (k = 0;k < count && !FAILED;k++)
	{
		memset(e, 0, sizeof(e));
		e[0].model = one(8) ? NULL : ents_models + ri(16);
		for (i = 0;i < MAX_FRAMEGROUPBLENDS;i++) { framegroupblend_t *f = e[0].framegroupblend + i; f->frame = ri(12) ? ri(33) : (int)rnd(); f->lerp = one(4) ? 0 : one(6) ? rf(3) : ri(5) * 0.25f; f->start = one(8) ? rany() : ents_cl[0].time - rf(20); }
		if (one(5)) for (i = 0;i < 12;i++) e[0].matrix.m[i / 4][i % 4] = rany();
		else Matrix4x4_CreateFromQuakeEntity(&e[0].matrix, rcoord(), rcoord(), rcoord(), one(2) ? 0 : rangle(), one(2) ? 0 : rangle(), one(2) ? 0 : rangle(), one(3) ? 1 : rf(4));
		for (i = 0;i < MAX_FRAMEBLENDS;i++) e[0].frameblend[i].subframe = ri(99);
		e[1] = e[0];
		setcvar(&ents_r_lerpsprites, ri(2)); setcvar(&ents_r_lerpmodels, ri(2));
		BOTH(C_CL_UpdateRenderEntity(&e[0]), R_CL_UpdateRenderEntity(&e[1]));
		if (same_log("blend") || SAME("render", k, e[0], e[1])) break;
		// times
		for (s = 0;s < 2;s++) { ents_cl[s].mtime[0] = 100 + (k & 3) * 0.02; ents_cl[s].mtime[1] = 100 + (k >> 2 & 3) * 0.02; ents_cl[s].time = 100 + (k >> 4 & 7) * 0.01; }
		{ float a = 0, b = 0, f = rf(1.5f); setcvar(&ents_cl_nettimesyncboundmode, ri(3)); BOTH(a = C_CL_LerpPoint(); C_CL_LerpPlayer(f), b = R_CL_LerpPoint(); R_CL_LerpPlayer(f)); if (SAME("lerp", k, a, b)) break; }
		if (ents_cl[0].time != ents_cl[1].time) fail("time");
		if (!(k & 63)) same_client("lerp");
	}
	return FAILED;
}

// seconds for `rounds` of a job on one side, without the copying; the same input every time
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec * 1e-9; }
double ents_bench(int side, int what, int rounds)
{
	static entityframe5_database_t *d5; static entityframe4_database_t *d4; double total = 0, t; int i, k;
	ents_setup(99, what == 2 || what == 3 ? PROTOCOL_DARKPLACES4 : what >= 6 ? PROTOCOL_QUAKE : PROTOCOL_DARKPLACES7, 1);
	ents_makeworld(WORLD, WORLD, 1); ents_quiet = 1; ents_sendsize = 8;
	setcvar(&ents_sv_sendentities_csqc_randomize_order, 1);
	ents_side = side; d5 = NULL; d4 = NULL;
	if (setjmp(ents_jump)) { ents_quiet = 0; return -1; }
	if (what <= 1) d5 = C_EntityFrame5_AllocDatabase(NULL);
	if (what == 2 || what == 3) d4 = C_EntityFrame4_AllocDatabase(NULL);
	for (k = 0;k < rounds;k++)
	{
		sizebuf_t *m = &ents_net[side]; unsigned short numbers[WORLD];
		ents_sv[side].time += 0.05; ents_sv[!side].time = ents_sv[side].time; ents_step(1); m->cursize = 0;
#define JOB(c, r) do { t = now(); if (side) { r; } else { c; } total += now() - t; } while (0)
		switch (what)
		{
		case 0: case 1:
			if (what == 0) JOB(C_EntityFrame5_WriteFrame(m, 60000, d5, ents_numvisible, ents_visible, 1, 7, 1); C_EntityFrame5_AckFrame(d5, k), R_EntityFrame5_WriteFrame(m, 60000, d5, ents_numvisible, ents_visible, 1, 7, 1); R_EntityFrame5_AckFrame(d5, k));
			else
			{
				C_EntityFrame5_WriteFrame(m, 60000, d5, ents_numvisible, ents_visible, 1, 7, 1); C_EntityFrame5_AckFrame(d5, k);
				memcpy(cl_message.data, m->data, m->cursize); cl_message.cursize = m->cursize; cl_message.badread = 0; cl_message.readcount = 1;
				JOB(C_EntityFrame5_CL_ReadFrame(), R_EntityFrame5_CL_ReadFrame());
			}
			break;
		case 2: case 3:
			if (what == 2) JOB(C_EntityFrame4_WriteFrame(m, 60000, d4, ents_numvisible, ents_visible); C_EntityFrame4_AckFrame(d4, k + 1, 1), R_EntityFrame4_WriteFrame(m, 60000, d4, ents_numvisible, ents_visible); R_EntityFrame4_AckFrame(d4, k + 1, 1));
			else
			{
				C_EntityFrame4_WriteFrame(m, 60000, d4, ents_numvisible, ents_visible); C_EntityFrame4_AckFrame(d4, k + 1, 1);
				memcpy(cl_message.data, m->data, m->cursize); cl_message.cursize = m->cursize; cl_message.badread = 0; cl_message.readcount = 1;
				JOB(C_EntityFrame4_CL_ReadFrame(), R_EntityFrame4_CL_ReadFrame());
			}
			break;
		case 4: // the per frame work of the client
			cl.num_entities = WORLD + 1; cl.mtime[1] = cl.mtime[0]; cl.mtime[0] = sv.time; cl.time = sv.time - 0.02;
			for (i = 0;i < WORLD;i++)
			{
				entity_t *e = cl.entities + ents_world[i].number;
				e->state_previous = e->state_current; e->state_current = ents_world[i]; e->state_current.effects &= 0xffff; e->state_current.active = ACTIVE_NETWORK; e->state_current.modelindex &= 15;
				VectorCopy(e->persistent.neworigin, e->persistent.oldorigin); VectorCopy(e->persistent.newangles, e->persistent.oldangles); VectorCopy(ents_world[i].origin, e->persistent.neworigin); VectorCopy(ents_world[i].angles, e->persistent.newangles);
				e->persistent.lerpstarttime = cl.mtime[1]; e->persistent.lerpdeltatime = 0.05f;
			}
			JOB(for (i = 1;i < cl.num_entities;i++) C_CL_UpdateNetworkEntity(cl.entities + i, 32, true), for (i = 1;i < cl.num_entities;i++) R_CL_UpdateNetworkEntity(cl.entities + i, 32, true));
			break;
		case 5: // CSQC
			for (i = 0;i < WORLD;i++) { numbers[i] = i + 1; ents_fields[i + 1][0] = 5 + (i + k) % 3; host_client->csqcentitysendflags[i + 1] |= (i * 7 + k) & 3; }
			ents_sendsize = 0;
			JOB(C_EntityFrameCSQC_WriteFrame(m, 60000, WORLD, numbers, k + 1), R_EntityFrameCSQC_WriteFrame(m, 60000, WORLD, numbers, k + 1));
			break;
		case 6: JOB(C_EntityFrameQuake_WriteFrame(m, 60000, ents_numvisible, ents_visible), R_EntityFrameQuake_WriteFrame(m, 60000, ents_numvisible, ents_visible)); break;
		case 7:
			C_EntityFrameQuake_WriteFrame(m, 60000, ents_numvisible, ents_visible);
			memcpy(cl_message.data, m->data, m->cursize); cl_message.cursize = m->cursize; cl_message.badread = 0; cl_message.readcount = 0;
			JOB(READNQ(C), READNQ(R));
			break;
		case 8: // trails and links
			cl.num_entities = WORLD + 1;
			for (i = 0;i < WORLD;i++)
			{
				entity_t *e = cl.entities + ents_world[i].number;
				e->state_current = ents_world[i]; e->state_current.active = ACTIVE_NETWORK; e->state_current.modelindex &= 15; e->state_current.lightpflags = 0;
				if (i % 8) { e->state_current.effects = 0; e->state_current.traileffectnum = 0; e->state_current.glowsize = 0; }
				C_CL_UpdateNetworkEntity(e, 32, true);
			}
			JOB(for (i = 1;i < cl.num_entities;i++) { C_CL_UpdateNetworkEntityTrail(cl.entities + i); r_refdef.scene.numlights = 0; C_CL_LinkNetworkEntity(cl.entities + i); }, for (i = 1;i < cl.num_entities;i++) { R_CL_UpdateNetworkEntityTrail(cl.entities + i); r_refdef.scene.numlights = 0; R_CL_LinkNetworkEntity(cl.entities + i); });
			break;
		}
	}
	if (d5) C_EntityFrame5_FreeDatabase(d5);
	if (d4) C_EntityFrame4_FreeDatabase(d4);
	ents_side = 0; ents_quiet = 0;
	return total;
}

// for the Rust, which calls it by its name
void *ents_getspace(sizebuf_t *buf, int length) { return SZ_GetSpace(buf, length); }
