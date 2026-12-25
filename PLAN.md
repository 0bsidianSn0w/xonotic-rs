# Plan: re-implement the Xonotic client engine in Rust, piece by piece

## Goal

An engine that plays exactly like DarkPlaces on public XDF/DeFrag servers but is built for speed: higher fps,
much better 1% lows, lower input lag. Internally everything may work differently. Externally it must be
indistinguishable: same protocol, same physics to the bit, same script (QuakeC) behaviour, same picture.

## Starting point (measured 2026-12-17, xonotic-defrag fork, Ryzen 4650U iGPU, 1080p)

| Moving demo | Stock fps (worst second) | xonotic-defrag fps (worst second) | CPU-only (GALLIUM_NOOP) |
|---|---|---|---|
| xdwc2026-5 | 529 (444) | 815 (692) | ~1200 |
| kool_longgrass | 413 (371) | 854 (663) | ~1280 |
| nood-4_den | 661 (480) | 905 (622) | ~1480 |
| dfwc2019-3 | 401 (276) | 670 (528) | n/a, Mesa noop crashes |

Main thread CPU profile on moving demos: QuakeC interpreter `CLVM_ExecuteProgram` 42-47%, `VM_CL_R_AddEntities`
7-8%, memcpy ~6% (mostly saving locals on QC calls), `R_View_WorldVisibility` 5-7%, BIH traces 1-3%, mesh/text
drawing ~5%, rest spread thin. Mesa's GL thread is the second busiest thread. Real-GPU fps is about 2/3 of
CPU-only, so the GPU or the driver thread is a cap, which one is NOT known yet.

Already tried without gain (don't repeat): entity field stride padding; transparent huge pages (+4% one map,
-24% another); sending a packet on every strafe key change; reordering entity fields so the most-used ones
share cache lines by QC access counts (3% slower: the counts missed the fields the C engine reads for every
entity, think/nextthink/predraw/drawmask, and scattered them; grouping just those four is +8.4%, see below);
hashing Mod_Mesh_GetTexture's name lookup (no gain, twice: profile share 1.4% before, 1.8% after).

## Method: Ship of Theseus

No big-bang rewrite. Each step replaces one subsystem of the running engine with a Rust implementation
(a `staticlib` crate linked into `engine/`, called through a thin C shim), and must pass every gate before
the next step starts. At every point there is a working, faster engine. When the last C subsystem is gone,
the C shell goes too and the binary is pure Rust.

### Gates (all automated, all in tools/)

1. `tools/hash.sh <engine>`: Xonotic CI's 32-bot match, must print HASH OK (server VM, physics, collision).
2. CSQC equivalence: replay every demo in demos/ with the old and new engine and compare a per-frame hash of the
   client VM's globals and entity fields (needs a debug cvar, built in phase 1). Must be identical.
3. Pixel equality: screenshots at fixed demo frames, old vs new, ImageMagick `compare -metric AE` = 0
   (rendering changes: AE 0, or a documented, reviewed reason).
4. Live: `tools/net.sh` against the unmodified packaged server; joins, authenticated ID, records a demo,
   no prediction errors (compare predicted vs server origin, debug cvar from phase 1).
5. Performance: `tools/bench.sh` on all moving demos, CPU-only and real GPU, plus 1% lows and frame-time
   spikes from phase 0's tooling. A step that doesn't improve something measurable gets reverted.


## Non-goals and hard rules
- No movement automation, no physics changes, no protocol changes, nothing that would differ on a server.
- No frame pipelining that adds input latency (it's how other engines gain fps, wrong trade for DeFrag).
- No -march=native, AVX, FMA or fast-math in anything that touches game logic.
- Don't touch ~/.xonotic or the installed package; tests stay in work/ and a loopback-only namespace.

## Estimates (from the profile, not measured)

| | Now | After phase 2 | After phase 4 | Full rewrite |
|---|---|---|---|---|
| CPU-only fps | ~1200 | ~1700-1800 | ~2000-2300 | ~2400-3000 |
| On screen | ~815 | ~900-1050 | ~950-1150 | about the same, GPU-capped |
| 1% lows | unknown | better | better | best (phase 3 + no C leftovers) |

## Progress log

### 2026-12-18: native QuakeC (crates/qcjit, engine/prvm_native.c)
Every QC function compiled to x86-64 by Cranelift at program load, cached on disk (userdir/qcache, keyed by
SHA-256 of the program), exact interpreter semantics. Gates: HASH OK, defrag/physics-test.sh OK.
- Server (progs.dat, 13477 functions, ~46 MB code, 6 s first compile then cached): about 1.6x faster QC.
- Client CPU-only xdwc2026-5, medians of 3: C-only 1084 fps, interpreter 1086, native 1098 (+1.3%).
  CSQC time is entity field loads missing the cache (2640 fields x 4 B = 10.5 KB per entity), not dispatch.
- Real GPU, same demo: main thread ~76% busy; Mesa's two driver threads ~21%; gallium in the main thread ~5%.

Gate 2 built: tools/compare.sh (prvm_statehash, deterministic clock in that mode), statediff.py names what
differs. Native vs interpreter: identical on every frame of all 5 demos (dfwc2019-3 only its first 1029
frames, Mesa noop crashes); a one-cvar change (cl_bob) differs from frame 0, so the check is sensitive.

Frame-time hitches: each demo has one 18-20 ms frame ~0.4 s in, from lazy font glyph rendering (FreeType),
JPEG decode and zlib inflate on first use. Inside the hitch: FreeType ~25%, JPEG ~12%, driver texture upload
~15%, rest spread out, so a glyph/image cache would shorten the frame but not remove it. Not done yet.

Tools added: ftime.so/ftime.sh (per-frame swap and GPU times), frames.py (1%/0.1% lows, spikes),
spikes.py, qchot.py, progs.py (progs.dat reader), ab.sh (alternating A/B with medians).

### 2026-12-18: defaults and marker
- `sys_sleepspin 1` by default (even input sampling under cl_maxfps). `gl_maxframelatency` stays 0: 3 cost
  14% fps uncapped on the real GPU (585 vs 679), each fence wait drains Mesa's GL thread. A cheaper latency
  bound (no GL-thread sync) is an open idea.
- "xonotic-rs" drawn small and dim in the main menu's bottom-left corner when not in a game. engineversion is
  untouched because it is sent as the HTTP download User-Agent.
- No cvar has become useless yet (the interpreter is still there for debugging), so no dummies so far.

### Next
1. Gate 3 (pixel compare): fixed-frame screenshots of demos under prvm_statehash timing, ImageMagick AE.
2. Main-thread costs outside QC on the real GPU: R_View_WorldVisibility, Mod_Mesh_IndexForVertex,
   R_DrawModelSurfaces, memcpy from builtins (~6%).
3. Hitches: cache rendered glyph maps and decoded images.
4. qcjit: code is ~46 MB for the server progs; most of it is not error paths, find out what (copy loops,
   bounds checks per field access).

### 2026-12-18: per-entity cache misses in VM_CL_R_AddEntities
3127 of 3152 CSQC edicts are live on xdwc2026-5 but only ~40 are drawn, 2 have predraw, 1 a pending think.
The per-frame loop still touched every entity: drawmask/predraw (fields 8-9) and think (43) in two lines of
the 10.5 KB record, plus a write to each entity's ~2 KB render struct. Fixes, both behaviour-identical:
- render entity markers cleared only where set (byte array): +1.9% CPU-only.
- prvm_fieldorder.c: think/nextthink swapped into the 16-byte block with drawmask/predraw (all field
  references renumbered consistently; refuses on ambiguous constants): +8.4% CPU-only (1118 -> 1212).
  Gate: prvm_statehash hashes the upstream layout, so layout off vs on must hash the same every frame.
- Also ordering all other fields by static read count was 6% slower (declaration order already groups
  fields used together). Prefetch distance 32 instead of 8: no change.
- Remaining native QC time is mostly entity field loads in HUD code missing the cache.
Tools: gltime.so/gltime.sh (main-thread time per GL function, timedemo frames only), pixels.sh (gate 3).

Real GPU findings (offscreen): fps is the same at 960x540 and 1920x1080, glthread on/off the same, and a fence
from 4 frames ago is not yet signalled, so the GPU/driver front end is the limit, not fill or the main thread.
glBufferSubData is 131 us/frame of main-thread time (22 calls of ~5.5 KB, 6 us each: driver staging, not copy).

### 2026-12-18: hitches from GPU buffer churn
On the real GPU the main thread is the limit (100% busy) but every function is ~1.6x slower per frame than
CPU-only: about 1.5% more instructions, 23% more cycles, i.e. memory stalls with the iGPU sharing the RAM.
tools/slowcall.so (LD_PRELOAD, logs blocking calls over a threshold with callers; XPRELOAD for ftime.sh)
found the 20-35 ms frames: DRM_IOCTL_GEM_CLOSE, 4-7 ms each, several in a row, from R_BufferData_Store
orphaning its buffer (Mesa freeing old storage), plus amdgpu GEM_CREATE up to 35 ms on the driver thread.
- r_bufferdata_persistent (GL_ARB_buffer_storage, fenced, never waits): pixels identical on all demos;
  real GPU xdwc 701 -> 753, kool 595 -> 663 fps; CPU only 1208 -> 1356; kool p99.9 24 -> 3.8 ms.
- Tried without gain: Mod_Mesh_GetTexture hash, entity fields in one fixed 2 MB-aligned MADV_HUGEPAGE
  reservation (THP is already "always" here), field order by static read count (-6%).
Remaining CPU hitches: glyph maps (FreeType) and JPEG decodes on first use of a HUD element.
- World visibility by PVS cluster lists, world surface list from the visible flags: CPU only 1314 -> 1454,
  real GPU 715 -> 753 fps (xdwc2026-5). tools/hotins.py: hottest instructions of a function (no debug info).
- Gates from now on: 3 demos (xdwc2026-5, kool_longgrass, nood-4_den), after every 2-3 changes (user's call).

### 2026-12-18: the Rust port starts (crates/xrs)
The engine links one Rust static library, crates/xrs (two Rust static libraries can't share one binary: each
carries its own std). It contains qcjit and the ports. `-DXRS_RUST` compiles out the C each port replaces; the C
stays as the pure-C fallback and as the reference: `cargo test -p xrs --features difftest` builds the original C
(renamed C_*, cut out of its file by build.rs when the file needs the whole engine) and compares outputs byte for
byte on random and degenerate inputs. Each test was checked to fail on a one-operation change to the port.
C types come from tools/bindgen.sh (crates/xrs/src/sys.rs, generated; layout asserts on both sides).
- bih.c: BIH_Build, BIH_GetTriangleListForBox. Identical trees, 400 leaf sets, 20000 box queries.
- collision.c: Collision_TraceLineBrushFloat, Collision_TraceLineTriangleFloat (the BIH line trace's leaf
  tests). Identical traces, 120000 brush and 400000 triangle traces. Float/double conversions kept exactly.

Port order (game logic first: it is the hardest to keep exact and it has the best gates; then by profile):
1. collision: the BIH trace walks (line, box, point), brush/brush and brush/triangle, Collision_ClipTo*,
   then the trace cache. Gates: hash.sh, physics-test.sh, compare.sh.
2. client-side prediction and the player physics it shares with the server (bit-exact, hash.sh).
3. world visibility and surface lists, mesh building, text layout (profile: ~10% together). Gate: pixels.
4. cvars and commands (a Rust registry the C looks up through), console, filesystem (pk3, zlib).
5. network: message parsing and building, entity frames (protocol identical; live test with tools/net.sh).
6. the QuakeC VM shell around qcjit (builtins, strings, entity storage), then sound and the renderer.
The bar for every port: identical output, and no measurable slowdown (it should be faster when it can be:
safe Rust without the C's aliasing and with simpler data structures, where that keeps the output identical).
- 2026-12-18, batch 1 (BIH line walk, point trace, brush/brush, brush/triangle, BIH box walk): HASH OK, physics
  OK, client state and pixels identical (xdwc2026-5). Speed, 8 alternating rounds CPU-only: ds1 1482, builtin
  table 1505, + BIH and line traces 1496, + all five 1491 fps: no change beyond noise (the 4-round run said -6%,
  noise).
- 2026-12-18, batch 2 (box brushes, entity box/point clips and trace extension, brush translate/transform, the
  Collision_ClipTo* front-ends and CombineTraces, Collision_NewBrushFromPlanes with the PolygonD_ helpers):
  HASH OK, physics OK, state SAME 2488 frames, pixels SAME 14 frames (xdwc2026-5, against batch 1). Speed, 6
  rounds CPU-only: ds1 1489, rs12 1514 fps (+1.7%, within noise). The brush builder keeps upstream's aliasing
  (triangle elements overwrite the edge directions): its test fails if that is "fixed".
- Batch 3: 1. the trace cache (Collision_Cache_*; exact, plus a lock: upstream shares it unguarded between the
  bounce grid's photon threads). Only the bounce grid uses it, which the gates leave off: checked with
  r_shadow_bouncegrid 1, static 0, realtime world/dlight on: pixels SAME on 4 frames, 140 vs 139 fps.
- Gates now after every 5 changes, pixels on one demo (user's call).
- Batch 3: 2. the client traces (CL_TracePoint/Line/Box, CL_GenericHitSuperContentsMask; 30000 traces against a
  random VM and scenes, call logs compared). Found and fixed on the way: the cache hash read the parameter
  struct's uninitialised tail padding (only ever caused extra misses). 3. dynamic meshes (Mod_Mesh_IndexForVertex,
  Mod_Mesh_AddTriangle; 400000 calls), float-to-unsigned conversion per CPU (x86 vs arm64).
- Batch 3: 4. world visibility (step 3 starts): the PVS leaf walk, surface frustum culling and cluster leaf
  table of R_View_WorldVisibility, first split in the C into functions that take the frustum, PVS and flag arrays
  as arguments (pixels SAME 14 frames against the C before the split), then ported (SSE frustum test on x86-64,
  R_CullFrustum's corner test elsewhere). 3000 random worlds x 6 frustums, planes placed exactly on box corners;
  5 of 5 mutations caught (sum order, < vs <=, skipped plane, cluster walk, table). Pixels SAME 14 frames.
- Batch 3: 5. UTF-8 strings (utf8lib.c: u8_analyze and every length, offset, decode and encode function, the
  UTF-8 COM_StringLengthNoColors; the dpsnprintf padding and the case tables stay C). Quirks kept: reads past
  maxlen inside a sequence, u8_wcstombs stepping back on a full buffer. 30000 random strings x every limit,
  utf8_enable 0 and 1; 6 of 6 mutations caught. Xonotic turns utf8_enable on (config_update.cfg).
- Batch 3 gate (rs17 = 1-4, against rs12 = batch 2): HASH OK, physics OK, state SAME 2488 frames, pixels SAME
  14 frames, speed CPU-only 6 rounds 1438 vs 1445 fps (noise).
- Batch 4: 1. Text width (gl_draw.c DrawQ_TextWidth_UntilWidth_TrackColors_Scale, text.rs): the loop behind
  every HUD, menu, console and CSQC text width; calls ft2.c for size, glyph maps and kerning as the C does.
  Test: random fonts and stub FreeType maps hashing every call, random strings and color codes, every length
  and cut width; 6 of 7 mutations caught, the 7th equivalent (after an old-style glyph prevch is 0).
  Engine: state SAME 2488 frames, pixels SAME; speed (machine busy, fps spread 30%): user instructions 56.35 vs
  56.33 G, cycles 36.54 vs 36.41 G (cyc.sh 5 rounds), neutral.
  Found: Mod_Mesh_GetTexture scans every texture of the UI mesh with strcmp for every glyph and pic; the list
  is never cleared (Mod_Mesh_Reset keeps it) and texture_t is KBs apart, so each step is a cache miss. Next:
  measure that, then DrawQ_String_Scale and an exact texture lookup (names are unique in that list).
- Batch 4: 2. Kerning mask (ft2.c, C): each size's kerning table is 256x256 float pairs = 512 KB, as big as a
  core's L2, read per glyph pair in text order; an 8 KB bit mask of the pairs that aren't +0.0 answers the rest
  with the same values. Font_GetKerningForMap 0.78% -> 0.42% of the main thread (profile.sh); cycles median
  -0.3% and -1.1% in two cyc.sh runs (ranges overlap); state and pixels SAME.
- Batch 4: 3. String drawing (gl_draw.c DrawQ_String_Scale's glyph loop, text.rs xrs_draw_string; the C keeps
  the sizes and snapping and hands over a record). Calls the Rust mesh functions directly; looks each picture's
  texture up once per string instead of per glyph (exact: a lookup that finds its texture changes nothing, and
  UI mesh textures are unique and never removed). Test: each implementation draws into its own UI mesh with the
  real Mod_Mesh_GetTexture/AddSurface, compared texture by texture, surface by surface, vertex by vertex;
  8 of 8 mutations caught. Engine: state and pixels SAME with r_textshadow 0 and 1. String drawing 0.88% ->
  0.44% of the main thread; instructions 56.37 -> 56.22 G, cycles median 31.49 -> 31.16 G (ranges overlap).
- Since the published benchmark (fb-xrs, a2f920d) to rs21 (batch 3 + batch 4 1-3), CPU-only demo, quiet machine,
  ab.sh 8 rounds: 1498 -> 1548 fps (+3.4%, ranges barely overlap). cyc.sh can't see this: it counts the whole
  run and loading dominates it (the timedemo is <2 s of ~38 s), so its numbers this batch mostly measured loading.
- Native QC vs interpreter (rs21, CPU-only demo, ab.sh 8): 1553 vs 1558 fps, no difference. Profiles: the
  interpreter loop with enter/leave is ~39% of the main thread, the generated code ~34%. Hottest native
  instructions are stores right after entity field loads (qchot.py): the load is
  prog->edicts[e].fields then the field, two dependent loads that miss over ~3000 entities, so QC here is
  memory-bound and compiling it can't win much. Array getters (gmqcc ##GET binary searches, up to 67 KB of code
  each) are ~7% of native samples.
- Batch 4: 4. qcjit cg5: checked field loads address prog->edictsfields + e*entityfields directly (as the
  interpreter's cached_edictsfields), one dependent load fewer. HASH OK, physics OK, state SAME vs the
  interpreter and vs rs21, but ab.sh 10 on a quiet machine: 1453.8 vs 1454.2 fps. No gain, so reverted: the
  edicts array (32 bytes per entity, ~100 KB) evidently stays cached; the miss is the field record itself.
  What would help is fewer field records touched per frame (prvm_fieldorder groups hot fields) or less QC run,
  not cheaper addressing.
- Batch 4: 5. Notify/chat drawing (console.c Con_DrawNotifyRect, C): it walked the whole console history
  backwards twice a frame to find the few recent lines. addtime never decreases along the buffer (set to cl.time
  after ConBuffer_FixTimes, which shifts all lines alike), so the walk now stops at the first line too old; same
  lines. State and pixels SAME; 1.08% of the main thread -> below the profile's list; ab.sh 10: 1564 -> 1579
  fps. The old cost grew with the history, so long sessions gain more than this demo.
- Batch 4 gate (rs23 = text width, kerning mask, string drawing, notify scan; the field-addressing change
  reverted; against rs18 = batch 3): HASH OK, physics OK, state SAME 2488 frames, pixels SAME 14 frames, speed
  CPU-only ab.sh 10: 1424 -> 1469 fps (+3.2%, ranges overlap; machine fairly quiet, load ~1.5).
- Tried and reverted after batch 4: a per-thread lookup cache in front of Cvar_FindVar (exact: only names with
  one matching chain entry, flags checked per use, generation bumped on every hash change). HASH OK, state and
  pixels SAME, but Cvar_FindVar only 0.52% -> 0.36% and fps +0.4% (noise): the CRC of the name and the miss on
  the cvar, which the caller reads anyway, remain. Not worth 60 lines in cvar.c.
- Vertex welding (xrs_mesh_index_for_vertex, 2.6%): 61 of its 136 samples are the first load from the vertex
  hash table, which the frame's entity data evicts. Within a surface there is at most one identical vertex, so
  the result doesn't depend on the table's size or hash: a smaller or better-placed table is allowed, but halving
  it only halves the footprint (a fraction of 1%), and a locality-keeping hash lengthens probe chains. Not done.
- Batch 5: 1. Word wrapping (common.c COM_Wordwrap, text.rs xrs_com_wordwrap; the commented-out old version
  stays in the C). Test: random words, spaces, newlines, NULs, cut lengths, widths from negative to huge, width
  callbacks that shorten words (to nothing too) or ignore the limit, every callback call logged; 7 of 7
  mutations caught. Engine: state and pixels SAME, ab.sh 8 1534 -> 1556 fps (noise).
  2. Known-string lookup (engine prvm_edict.c): PRVM_SetEngineString scanned all known strings for the address
  on every CSQC setmodel. A per-thread table remembers the index found; every store of an address into
  knownstrings drops that address's entry, and each use checks the index still holds it. HASH OK, physics OK,
  state and pixels SAME; PRVM_SetEngineString 0.58% -> below the list, ab.sh 10 1500 -> 1509 fps.
  Looked at and left: Mod_Mesh_Finalize (0.56%, 28 samples split between the bounds loop and the surface sort).
- Batch 6 (22 December 2026): seven ports made in parallel, each on its own branch with its own difftest file
  (crates/xrs/difftest/<name>.rs, tests/<name>_diff.rs) and planted-bug check. Lines of engine C replaced: 4.7%
  (6372 of 136.6k; counted as 3.6% at first, without the C behind early returns).
  anim (skeletal, MD3, MDL animation), image (pixel routines; TGA, PCX, WAL, LMP decoders), msg (network
  strings, vectors, angles; CRC; tokenisers), sndmix (mix loops, limiter, conversion), particles (simulation and
  vertices), meshbuild (curves.c, normals, tangents, element checks, mesh finalize), light (light grid, BSP lightmap,
  R_CompleteLightPoint) with skelbuild (skel_build for client and server).
  Difference from the C only where it read or wrote out of bounds; listed in the modules.
  Gate rs27 vs rs26: 65 difftests, HASH OK, physics OK, state SAME 2488 frames, pixels SAME 14 frames,
  ab.sh 8 1498 -> 1494 fps (noise). Loading time not measured. The build without XRS_RUST not re-checked.
  Known C bug kept for exactness: Image_Resample32Lerp leaves the bottom output rows unwritten when enlarging.
- Batch 7 (23 December 2026): six ports made in parallel, each with its own difftest file and planted-bug check.
  rsurf (surface vertex generation), fsys (pk3 directory, lookup, search), shadow (bounce grid, light shadow maps,
  light preparation), q3load (Q3 BSP lumps), netchan (packets, server list lookup), vmstr (QuakeC string builtins,
  infostrings, sprintf). Engine C replaced: 11.0% (tools/progress.py).
  Micro-benchmarks, C time / Rust time on a busy machine: file lookup 4.2, file search 4.9-6.3, bounce grid 1.65-2.05,
  shadow maps 2.4, Q3 map parsing 1.3-1.6, server lookup 4.3, sprintf 1.3-3.3, strreplace up to 34. Slower: the packet
  path (0.89-0.93, about 15 ns a packet).
  Fixed on the way: a crafted pk3 made the C loop forever; several string builtins could write out of bounds;
  u8_fromchar (ported earlier) treated negative characters as unsigned with utf8_enable 1.
  Test build script: `function()` could pick the Rust wrapper as the reference, so a test compared Rust with itself.
  It now always takes the original, and paths are read at run time (a copied target/ pointed at another worktree).
  Gate rs28d vs rs27: 105 difftests, HASH OK. State comparison incomplete: rs28d hit bench.sh's 300 s limit on a loaded
  machine after 2477 of 2488 frames, all SAME up to there. Pixels and maps not run with vmstr. Without vmstr (rs28c):
  HASH OK, state SAME 2488 frames, pixels SAME 14 frames, all 42 maps SAME.
- Batch 8 (23 December 2026): progs (loading QuakeC, edict and string garbage collection), q3shader (shader scripts),
  modload (alias and skeletal model loaders), material (GLSL uniforms and render setup), clents (entity updates),
  cmdcvar (console commands and settings).
  Micro-benchmarks, C time / Rust time: loading csprogs 1.85, garbage collection 2-4, shader scripts 3.1, models 1.3-2
  (IQM 5, PSK 13), entity updates mostly 1.04-1.3, finding a cvar 1.4-2.8. Slower: drawing the same entity again
  (0.96), two QuakeC string cases (0.87). In the game: no measurable fps change over batch 6 (BENCHMARKING.md).
  Gate rs30 (batches 7 and 8) vs rs27: HASH OK, state SAME 2488 frames, pixels SAME 14 frames, all 42 maps SAME. The
  full test suite runs on GitHub's runners for every pushed branch now (eight parts); the parts that read the
  installed game's files were run here: 3 test files, all passed. Engine C replaced: about 19%.
  GitHub found a test that failed only there: netchan_diff's stand-in for SV_ConnectClient left a client with a freed
  connection. Not a fault of the port; fixed.
  Model tests that sometimes took over 9 minutes: the test's scratch memory was cleared as a whole on every call
  after one huge model. Not a fault of the port; fixed, 15 s now.
- Batch 9 (24 December 2026): console (printing, notify, chat and console lines), draw2d (2D drawing, HUD text, player
  sorting), glstate (GL state, texture uploads, DDS), boxtrace (vectorised box sweeps), sndmain (sound channels, sound
  list, WAV and ogg loading).
  Micro-benchmarks, C time / Rust time on a busy machine: notify and chat 5.9-8.4, full-screen console 28-43, HUD text
  6-7.6, pictures by name 2.7-4.4, a frame of GL state 1.22, texture uploads 2.3-4, DXT 11-16, lightmap update 1.10,
  S_Update 5, starting a sound 2.8. No change: converting sound samples. Not measured in the game.
  Gate rs32 vs rs30: HASH OK, state SAME 2488 frames, pixels SAME 14 frames, all 42 maps SAME. 172 difftests on
  GitHub's runners, and the three files that read the installed game's data passed here. Not verified: sound by ear.
  Differences: broken WAV files are refused where the C reads out of bounds; the sign of NaN in 2D coordinates may differ.
  Engine C replaced: about 26% (tools/progress.py, with world and clparse, which are in the next batch).
- Batch 10 (24 December 2026): world (the area grid that finds nearby entities), clparse (server messages), font
  (TrueType fonts: sizes, maps, outline, kerning).
  Micro-benchmarks, C time / Rust time: player-sized searches 1.4-2.2, normal messages 1.1-1.4, loading a font 2.4,
  Latin text 1.3-1.6. Slower: Cyrillic text in one made-up font (0.86). Not measured in the game.
  Gate rs33 vs rs32: HASH OK, state SAME 2488 frames, pixels SAME 14 frames, all 42 maps SAME. Difftests on GitHub's
  runners. Review found that an empty file from the server would have disconnected the player; fixed before merging.
- Batch 11 (24 December 2026): clmain (the client's work per frame: moving entities, lights, trails, flashes) and
  bspload (the Quake, Half-Life, BSP2, Quake 2 and OBJ map loaders and their traces).
  Slower than the C by 4-18 ns per call: two visibility lookups (FatPVS, BoxTouchingPVS). Not measured in the game.
  Gate rs34 vs rs33: HASH OK, state SAME 2488 frames, pixels SAME 14 frames, all 42 maps SAME. Difftests on GitHub's
  runners. The loaders for other games' formats have only their difftest: Xonotic's maps don't use them.
- Batch 12 (24 December 2026): clinput (the client's input, movement commands and prediction replay), clvm (CSQC's own
  builtins; some thin ones stay C because Rust was slower) and keys (bindings, line editing, command history).
  clvm's entity functions take about 1/1.4 of the C's time in micro-benchmarks. Not measured in the game.
  Gate rs35 vs rs34: HASH OK, state SAME 2488 frames, pixels SAME 14 frames, all 42 maps SAME. Difftests on GitHub's
  runners. Not tried by hand: typing in the console and rebinding keys with a real keyboard.
- Batch 13 (24 December 2026): rmain (frame data, streaming, batch upload, entity matrices, decal loops of gl_rmain.c),
  svphys (all of the server's physics and monster movement) and particles (effectinfo.txt, spawning, built-in effects,
  the particle font).
  Micro-benchmarks: server frames take 0.96 of the C's time, effects 0.85, loading effectinfo.txt 0.29. Slower than the
  C: R_BufferData_Store and ClearCache by 6-10% on the last runner, and the particle simulation (from an earlier batch)
  on short lists, up to 1.4 times the time at 512 particles: to do. Not measured in the game.
  Gate rs36 vs rs35: HASH OK, state SAME 2488 frames, pixels SAME 14 frames, all 42 maps SAME. Difftests on GitHub's
  runners. Not tried: physics with ODE, Xonotic's own effectinfo.txt in the difftest.
- Batch 14 (25 December 2026): shadow2 (preparing lights, shadow maps, drawing lights, coronas, light files of
  r_shadow.c) and screen (view size and fov, sprites, sky, explosions, net graph, messages, loading screen, screenshot
  and video colors, status bars). Sky box sides that are off the screen are no longer drawn.
  Micro-benchmarks, C/Rust: shadow maps 2.55, lights 2.06, preparing them 1.09, coronas 1.13-1.31, video frames 3.6,
  screenshots 3.1, frame maths 1.45. Not measured in the game.
  Gate rs37 vs rs36: HASH OK, state SAME 2488 frames, pixels SAME 14 frames, all 42 maps SAME. Difftests on GitHub's
  runners. Not tried: real videos, stereo on a real display, the status bars of Quake and Nexuiz in a game.
- memcpy (6.5% of the main thread in CPU-only demo profiles) has no frame, so the profiler shows its caller's
  caller. tools/memcpyprof.so counts it per caller: level loading (zlib, libpng, edict reallocs) and per frame
  ~260 KB copied by the GL driver for vertex uploads plus ~120 KB by R_Stream_Store. Fewer dynamic vertex bytes
  per frame would help the GPU path too. Checked and dropped: with r_bufferdata_persistent (our default) the
  real driver gets one copy into mapped memory, R_Stream_Store's ~120 KB/frame (mostly the UI mesh: every
  array incl. tangents, normals and both index widths); the driver-side copies are GALLIUM_NOOP's and level
  loading. Uploading only the arrays a UI batch reads would need RSurf changes (the direct path binds the model
  buffers as they are) for a few % of the iGPU's bandwidth: not worth the risk to exactness now.
- Live profile (net.sh, rs14): engine prediction (CL_ClientMovement_Replay) is 0.02%: Xonotic predicts in its
  own CSQC, so porting the engine's player physics gains nothing now; step 3 goes first. Top engine C costs:
  VM_CL_R_AddEntities 3.8% (memory-bound), Mod_Mesh_IndexForVertex ~1.7% (ported), R_View_WorldVisibility 1%.
- Builds for Linux, macOS (arm64) and Windows (MSYS2) in CI, rolling "latest" pre-release; native QuakeC only
  on x86-64 Unix (elsewhere interpreted). BENCHMARKING.md: live play +28.5% over stock.
- Open: in demo playback on the real GPU, native QuakeC was level with or slower than the interpreter on most
  maps (1-2 runs each, BENCHMARKING.md). Measure properly (tools/fullbench.sh, c/noqc/xrs, 5 rounds) and find out
  why before claiming a QuakeC speed-up there.
