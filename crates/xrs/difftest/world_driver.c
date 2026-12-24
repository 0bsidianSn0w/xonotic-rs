// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// Behind world.c in both reference builds (difftest/world.rs): the bits of engine it needs, worlds with edicts, and
// dumps in which pointers are numbers that mean the same on both sides.

cvar_t sv_areagrid_mingridsize, developer_extra;
prvm_eval_t prvm_badvalue;
static char printed[4096];

static void print(const char *fmt, va_list args)
{
	size_t n = strlen(printed);
	__builtin_vsnprintf(printed + n, sizeof(printed) - n, fmt, args);
}
void Con_Printf(const char *fmt, ...) { va_list a; va_start(a, fmt); print(fmt, a); va_end(a); }
void Con_DPrintf(const char *fmt, ...) { va_list a; va_start(a, fmt); print(fmt, a); va_end(a); }
void Collision_Init(void) {}
size_t dp__strlcpy(char *dst, const char *src, size_t dsize, const char *func, unsigned line)
{
	size_t n = strlen(src);
	if (dsize)
	{
		size_t m = min(n, dsize - 1);
		memcpy(dst, src, m);
		dst[m] = 0;
	}
	return n;
}
unsigned int PRVM_EDICT_NUM_ERROR(prvm_prog_t *prog, unsigned int n, const char *filename, int fileline) { abort(); }

typedef struct test_s
{
	world_t world;
	prvm_prog_t prog;
	int limit;
}
test_t;

static void place(test_t *t)
{
	int i;
	for (i = 0;i < t->prog.max_edicts;i++)
	{
		t->prog.edicts[i].priv.required = (prvm_edict_private_t *)((unsigned char *)t->prog.edictprivate + i * sizeof(edict_engineprivate_t));
		t->prog.edicts[i].fields.fp = t->prog.edictsfields.fp + i;
	}
}

test_t *T(new)(int max, int limit)
{
	test_t *t = (test_t *)(calloc)(1, sizeof(*t));
	t->limit = limit;
	t->prog.max_edicts = t->prog.num_edicts = max;
	t->prog.edicts = (prvm_edict_t *)(calloc)(limit, sizeof(prvm_edict_t));
	t->prog.edictprivate = (calloc)(max, sizeof(edict_engineprivate_t));
	t->prog.edictsfields.fp = (prvm_vec_t *)(calloc)(limit, sizeof(prvm_vec_t));
	t->prog.fieldoffsets.solid = 0;
	place(t);
	return t;
}

void T(delete)(test_t *t)
{
	(free)(t->prog.edicts);
	(free)(t->prog.edictprivate);
	(free)(t->prog.edictsfields.fp);
	(free)(t);
}

/// PRVM_MEM_IncreaseEdicts; the caller links again
void T(grow)(test_t *t, int max)
{
	void *old = t->prog.edictprivate;
	World_UnlinkAll(&t->world);
	t->prog.edictprivate = (calloc)(max, sizeof(edict_engineprivate_t));
	memcpy(t->prog.edictprivate, old, t->prog.max_edicts * sizeof(edict_engineprivate_t));
	(free)(old);
	t->prog.max_edicts = t->prog.num_edicts = max;
	place(t);
}

void T(setsize)(test_t *t, const char *name, const float *mins, const float *maxs, float mingrid, int extra)
{
	sv_areagrid_mingridsize.value = mingrid;
	developer_extra.integer = extra;
	World_SetSize(&t->world, name, mins, maxs, &t->prog);
}

void T(setent)(test_t *t, int n, int isfree, float solid) { t->prog.edicts[n].free = isfree; t->prog.edicts[n].fields.fp[0] = solid; }
void T(setmarker)(test_t *t, int marker) { t->world.areagrid_marknumber = marker; }
void T(setnum)(test_t *t, int num) { t->prog.num_edicts = num; }
void T(noprog)(test_t *t) { t->world.prog = NULL; }
void T(unlink)(test_t *t, int n) { World_UnlinkEdict(t->prog.edicts + n); }
void T(unlinkall)(test_t *t) { World_UnlinkAll(&t->world); }
void T(printstats)(test_t *t) { World_PrintAreaStats(&t->world, "test"); }
void T(link)(test_t *t, int n, const float *mins, const float *maxs, int solidnot) { World_LinkEdict(&t->world, t->prog.edicts + n, mins, maxs, solidnot != 0); }
/// links it with the box it has, passing its own areamins
void T(relink)(test_t *t, int n)
{
	edict_engineprivate_t *p = t->prog.edicts[n].priv.server;
	World_LinkEdict(&t->world, t->prog.edicts + n, p->areamins, p->areamaxs, true);
}
/// an edict beyond max_edicts, with private data of its own
void T(linkinvalid)(test_t *t, const float *mins, const float *maxs)
{
	static edict_engineprivate_t p;
	prvm_edict_t *ent = t->prog.edicts + t->prog.max_edicts;
	memset(&p, 0, sizeof(p));
	if (t->prog.max_edicts >= t->limit)
		return;
	ent->priv.server = &p;
	ent->fields.fp = t->prog.edictsfields.fp + t->prog.max_edicts;
	World_LinkEdict(&t->world, ent, mins, maxs, true);
	if (p.areagrid[0].list.prev || memcmp(p.areamins, mins, sizeof(vec3_t)) || memcmp(p.areamaxs, maxs, sizeof(vec3_t)))
		Con_Printf("invalid edict was linked or has another box\n");
	// the message has addresses
	if (strstr(printed, "invalid edict 0x"))
		printed[0] = '!', printed[1] = 0;
}

/// writes entity numbers behind the count, up to `room`; the rest stays as it was
int T(query)(test_t *t, const float *mins, const float *maxs, int maxlist, int *out, int room)
{
	static prvm_edict_t *list[4096];
	int i, n;
	for (i = 0;i < room;i++)
		list[i] = NULL;
	n = World_EntitiesInBox(&t->world, mins, maxs, maxlist, list);
	for (i = 0;i < room;i++)
		out[i] = list[i] ? (int)(list[i] - t->prog.edicts) : -1;
	return n;
}

/// a node as a number: -1 null, -2 outside, then the cells, then the edicts' links
static int node(test_t *t, llist_t *l)
{
	edict_engineprivate_t *p = (edict_engineprivate_t *)t->prog.edictprivate;
	ptrdiff_t n;
	int e;
	if (!l)
		return -1;
	if (l == &t->world.areagrid_outside.list)
		return -2;
	if ((void *)l >= (void *)t->world.areagrid && (void *)l < (void *)(t->world.areagrid + AREA_GRIDNODES))
		return (int)(((unsigned char *)l - (unsigned char *)t->world.areagrid) / sizeof(t->world.areagrid[0]));
	n = (unsigned char *)l - (unsigned char *)p;
	if (n < 0 || n >= (ptrdiff_t)(t->prog.max_edicts * sizeof(*p)))
		return -3;
	e = (int)(n / sizeof(*p));
	return AREA_GRIDNODES + e * ENTITYGRIDAREAS + (int)((link_t *)l - p[e].areagrid);
}

/// Everything of the entities and the world, with heads != 0 also the heads of the cells. Returns the number of ints.
int T(dump)(test_t *t, int heads, int *out)
{
	int i, j, *o = out;
	world_t *w = &t->world;
#define PUT(v) (memcpy(o, &(v), sizeof(v)), o += sizeof(v) / sizeof(int))
	PUT(w->filename); PUT(w->mins); PUT(w->maxs);
	PUT(w->areagrid_stats_calls); PUT(w->areagrid_stats_nodechecks); PUT(w->areagrid_stats_entitychecks);
	PUT(w->areagrid_bias); PUT(w->areagrid_scale); PUT(w->areagrid_mins); PUT(w->areagrid_maxs); PUT(w->areagrid_size); PUT(w->areagrid_marknumber);
	*o++ = w->areagrid_outside.entitynumber;
	*o++ = node(t, w->areagrid_outside.list.prev);
	*o++ = node(t, w->areagrid_outside.list.next);
	for (i = 0;i < t->prog.max_edicts;i++)
	{
		edict_engineprivate_t *p = t->prog.edicts[i].priv.server;
		PUT(p->areamins); PUT(p->areamaxs); PUT(p->areagridmarknumber);
		for (j = 0;j < ENTITYGRIDAREAS;j++)
		{
			*o++ = p->areagrid[j].entitynumber;
			*o++ = node(t, p->areagrid[j].list.prev);
			*o++ = node(t, p->areagrid[j].list.next);
		}
	}
	for (i = 0;heads && i < AREA_GRIDNODES;i++)
	{
		llist_t *l = (llist_t *)&w->areagrid[i];
		*o++ = node(t, l->prev);
		*o++ = node(t, l->next);
	}
	return (int)(o - out);
}

/// what was printed since the last call
const char *T(printed)(void)
{
	static char s[sizeof(printed)];
	memcpy(s, printed, sizeof(s));
	printed[0] = 0;
	return s;
}

/// `count` queries: 6 floats each
int T(benchquery)(test_t **t, int worlds, const float *boxes, int count)
{
	static prvm_edict_t *list[4096];
	int i, n = 0;
	for (i = 0;i < count;i++, boxes += 6)
		n += World_EntitiesInBox(&t[i % worlds]->world, boxes, boxes + 3, 4096, list);
	return n;
}

/// links entity after entity
void T(benchlink)(test_t **t, int worlds, const float *boxes, int count, int entities)
{
	int i;
	for (i = 0;i < count;i++, boxes += 6)
		World_LinkEdict(&t[i % worlds]->world, t[i % worlds]->prog.edicts + 1 + (i / worlds) % entities, boxes, boxes + 3, true);
}
