// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Drivers for tests/prvm_diff.rs, behind progs_harness.c in the same two builds (see progs.rs): entities, console
// commands, and functions run by the interpreter of prvm_exec.c, which is the same C in both.

#undef PRVM_PrintStatement
#undef PRVM_EnterFunction
#undef PRVM_LeaveFunction

static struct { const char *name; xcommand_t function; } t_commands[64];
void Cmd_AddCommand(unsigned flags, const char *cmd_name, xcommand_t function, const char *description)
{
	int i;
	for (i = 0;t_commands[i].name;i++);
	t_commands[i].name = cmd_name;
	t_commands[i].function = function;
}
/// runs a console command
qbool P(command)(int argc, const char *const *argv, const char *args)
{
	int i;
	if (!t_commands[0].name)
		PRVM_Init();
	for (i = 0;t_commands[i].name && strcmp(t_commands[i].name, argv[0]);i++);
	if (!t_commands[i].name)
		abort();
	t_cmd.cvars = &t_cvarstate;
	t_cmd.null_string = "";
	t_cmd.argc = argc;
	memcpy(t_cmd.argv, argv, argc * sizeof(*argv));
	t_cmd.args = args;
	TRY(false);
	t_commands[i].function(&t_cmd);
	return true;
}

// ---- builtins ----
static void t_b_print(prvm_prog_t *prog)
{
	int i;
	Con_Printf("builtin %i:", prog->argc);
	for (i = 0;i < prog->argc * 3;i++)
		Con_Printf(" %x", PRVM_G_INT(OFS_PARM0 + i));
	Con_Printf("\n");
	PRVM_G_INT(OFS_RETURN) = prog->argc + 1;
}
static void t_b_trace(prvm_prog_t *prog) { PRVM_StackTrace(prog); }
static void t_b_spawn(prvm_prog_t *prog) { PRVM_G_INT(OFS_RETURN) = PRVM_NUM_FOR_EDICT(PRVM_ED_Alloc(prog)); }
static void t_b_error(prvm_prog_t *prog) { prog->error_cmd("the program's own error"); }
static void t_b_coverage(prvm_prog_t *prog)
{
	prog->numexplicitcoveragestatements = 7;
	PRVM_ExplicitCoverageEvent(prog, prog->xfunction, prog->xstatement);
}
static void t_b_state(prvm_prog_t *prog) { PRVM_PrintState(prog, (int)PRVM_G_FLOAT(OFS_PARM0)); }
static void t_b_trace_on(prvm_prog_t *prog) { prog->trace = !prog->trace; }
static void t_b_string(prvm_prog_t *prog) { char *p; PRVM_G_INT(OFS_RETURN) = PRVM_AllocString(prog, 5, &p); memcpy(p, "zone", 5); }
static void t_b_nothing(prvm_prog_t *prog) { }
static prvm_builtin_t t_builtins[] = {NULL, t_b_print, t_b_trace, t_b_spawn, t_b_error, t_b_coverage, t_b_state, t_b_trace_on, t_b_string, NULL, t_b_nothing};

void P(configure)(const t_config_t *c)
{
	t_config = *c;
	prvm_reuseedicts_neverinsameframe.integer = c->neverinsameframe;
	prvm_reuseedicts_startuptime.value = c->startuptime;
	developer.integer = c->developer;
	prvm_coverage.integer = c->coverage;
	prvm_statementprofiling.integer = c->statementprofiling;
	prvm_timeprofiling.integer = c->timeprofiling;
	prvm_traceqc.integer = c->traceqc;
	prvm_breakpointdump.integer = c->breakpointdump;
	prvm_errordump.integer = c->errordump;
	prvm_leaktest_ignore_classnames.string = c->ignore_classnames;
	prvm_language.string = "";
	sv_entfields_noescapes.string = "wad";
	sv.time = c->servertime;
}

// ---- entities ----
int P(alloc)(int which) { prvm_prog_t *prog = &prvm_prog_list[which]; TRY(-1); return PRVM_NUM_FOR_EDICT(PRVM_ED_Alloc(prog)); }
void P(free)(int which, int ent) { prvm_prog_t *prog = &prvm_prog_list[which]; TRY(); PRVM_ED_Free(prog, prog->edicts + ent); }
void P(clear)(int which, int ent) { prvm_prog_t *prog = &prvm_prog_list[which]; TRY(); PRVM_ED_ClearEdict(prog, prog->edicts + ent); }
qbool P(canalloc)(int which, int ent) { prvm_prog_t *prog = &prvm_prog_list[which]; return PRVM_ED_CanAlloc(prog, prog->edicts + ent); }
/// as SV_Physics does it
void P(shrink)(int which)
{
	prvm_prog_t *prog = &prvm_prog_list[which];
	// (the engine never frees the world)
	for (;prog->num_edicts > 1 && PRVM_ED_CanAlloc(prog, PRVM_EDICT_NUM(prog->num_edicts - 1));prog->num_edicts--);
}

// ---- running ----
static void t_stack(prvm_prog_t *prog)
{
	int i;
	Con_Printf("depth %i locals %i function %i statement %i\n", prog->depth, prog->localstack_used, prog->xfunction ? (int)(prog->xfunction - prog->functions) : -1, prog->xstatement);
	for (i = 0;i < prog->depth && i < 20;i++)
		Con_Printf("%i %i %g %g %g\n", prog->stack[i].s, prog->stack[i].f ? (int)(prog->stack[i].f - prog->functions) : -1, prog->stack[i].profile_acc, prog->stack[i].tprofile_acc, prog->stack[i].builtinsprofile_acc);
}
qbool P(execute_function)(int which, int f)
{
	prvm_prog_t *prog = &prvm_prog_list[which];
	if (setjmp(t_error))
	{
		t_stack(prog);
		return false;
	}
	prog->builtins = t_builtins;
	prog->numbuiltins = sizeof(t_builtins) / sizeof(t_builtins[0]);
	prog->ExecuteProgram(prog, f, "message");
	t_stack(prog);
	return true;
}
void P(crash)(void) { TRY(); PRVM_Crash(); }
/// the stack as before the first function
void P(restart)(int which) { PRVM_Init_Exec(&prvm_prog_list[which]); prvm_prog_list[which].xfunction = NULL; }
void P(shorttrace)(int which, char *buf, size_t size) { PRVM_ShortStackTrace(which < 0 ? NULL : &prvm_prog_list[which], buf, size); }
void P(globalstring)(int which, int ofs, qbool contents, char *buf, size_t size)
{
	if (contents) PRVM_GlobalString(&prvm_prog_list[which], ofs, buf, size);
	else PRVM_GlobalStringNoContents(&prvm_prog_list[which], ofs, buf, size);
}
/// files and searches left open, for the leak test
void P(leaks)(int which, unsigned bits)
{
	prvm_prog_t *prog = &prvm_prog_list[which];
	int i;
	for (i = 0;i < 4;i++)
	{
		prog->openfiles[i * 85] = bits >> i & 1 ? (qfile_t *)prog : NULL;
		prog->openfiles_origin[i * 85] = bits >> (i + 4) & 1 ? "file" : NULL;
		prog->opensearches[i * 42] = bits >> (i + 8) & 1 ? (fssearch_t *)prog : NULL;
		prog->opensearches_origin[i * 42] = bits >> (i + 12) & 1 ? "search" : NULL;
	}
}

void P(benchcalls)(int which, int f, int n) { TRY(); while (n-- > 0) prvm_prog_list[which].ExecuteProgram(&prvm_prog_list[which], f, ""); }
void P(benchedicts)(int which, int n)
{
	prvm_prog_t *prog = &prvm_prog_list[which];
	TRY();
	while (n-- > 0)
	{
		prvm_edict_t *e = PRVM_ED_Alloc(prog);
		host.realtime += 0.001;
		PRVM_ED_Free(prog, e);
	}
}
