# Blend track: the council's first experiment

2026-12-03. Test code only, on a probe branch. No PR, nothing posted upstream, no /claim.

- **Main:** tangency-labs/solidcraft `5ee042f6b52d454c8796310e94f9d54b8c780701` (Merge #23837), fetched 2026-12-03.
- **Probe branch:** `dudedagger42/solidcraft` `probe/blend-exp`. Final commit `35d7f774e287e93c8364cd4d934a99192912cec6`.
  The probe is the module `probe` at the end of `solidcore/crates/solidcore-ops/tests/tangent_rollover.rs`
  (an existing area file; it compiles into the `ops` test binary).
- **Cross-check:** the same probe on main as of 2026-12-02 23:30Z, `2b3349e51eb` (the main that member C's
  0.54.0 CLI was built from), branch `probe/blend-exp-1202`, commit `1fdd9dda`. Items 1 and 3 give the same
  outcomes there as on 5ee042f, case for case at ops and kernel.
- **Run:** `cargo test --profile goldens -p solidcore-ops --test ops -- --ignored probe_ --nocapture --test-threads 6`
  (the tests are `#[ignore]` and assert nothing; each run prints one `PROBE|...` line).
  Compile 217 s cold; items 1-3 run in about 2 min; the census in 463 s (one G2 stand-in takes 190-224 s).
- **Logs:** `runs/probe-148bd8a5-items123.log` (items 2 and 3), `runs/probe-35d7f774.log` (items 1 and 4,
  after the pick fixes), `runs/probe-1202-2b3349e5.log` (items 1 and 3 on 12-02 main).

Two levels throughout:
- **kernel** = the fillet session alone: `FilletSession::new`, prepare (as ops prepares it), `create_corners`,
  chamfer corners bevelled, `do_filleting`, `stitch_and_orient`. No ops pre-edit, retry, run-out, turn or
  size search. Failures keep the session's `ErrorInfo` (code, `NoRoomReason`) and the `SolidError`.
- **ops** = `solidcore_ops::blend` (or `chamfer_sides`, `fillet_variable_from`): what the app calls
  (`blend_with`, default options), with the typed `Error`.

Picks go through `pick::edges` and then `tangent_chain` (2 degrees), as the app's `tangent_chain: true`.
A split is `split::split_faces` with a plane tool. A built body counts as "same" when it is valid
(`check(All)`) and its volume is within max(1e-3, 1e-7 V) mm³ of the unsplit body's.

Failure sorting:
- **no path** = a refusal: a `NoRoomReason` in the session's error info, or `FilletRefused` /
  `BlendRefused` / `Unsupported`; at ops `TooLarge`, `NoRoom`, `CornerUnsupported` and the like.
- **solve failed** = a step failed with no refusal reason: at ops `BlendFailed` (status 1001).

---------------------------------------------------------------------------------------------------

## Verdict

**Build the class.** Criterion 1 holds; criteria 2 and 3 do not.

| criterion (council report §4) | measured | holds? |
|---|---|---|
| hit rate rises with axes: build the class | ops 0 % → 43 % → 73 % → 100 % for 0/1/2/3 axes; kernel 0 % → 40 % → 79 % → 100 % | **yes** |
| flat rate under 10 %: lead with R2 | 30 of 46 judged ops cells are hits; kind alone (plane, open end) is 0 of 8 | no |
| high rate on the simplest cell, with solver failures: fix `recovery.rs` first | simplest cell (round, open end, plane) is 0 of 2 at both levels. No slanted-split failure in item 1 is a solver failure. | no |

Item 1 settles the A-versus-C question for the slanted split. Partway rollover onto the same surface is
**present for planes and missing for cylinders**. It is not present-but-buggy:
- On planes, every slanted row builds the same body at kernel and at ops: box, two box edges, L floor,
  L wall; round and chamfer; 8 of 8.
- On cylinders, every slanted row is refused by the kernel with `RailLeavesFace`, a refusal reason given
  before any crossing is solved. The named size is the distance to the split (2.24 on the rim, 2.49 at the
  boss foot). That is 4 of 4, at both levels.
- None of the item-1 solver failures is at a crossing. All 12 are in the corner step (`fillet_corner`),
  where a split vertex lies inside a band at an end or a corner.

Two further findings:
- **The app adds failures that ops does not have on the same main.** C's box slanted split is refused at app
  level ("largest radius that fits is 1.99", still so on the 12-02 CLI). Kernel and ops build it the same as
  unsplit, on 5ee042f and on 2b3349e5. The refusal text is ops' own `TooLarge`/`RailLeavesFace`. So it is ops
  refusing the body that the app's own split makes (`crates/kernel/src/splitface.rs` through `crates/smlib`),
  not the body ops' `split_faces` makes. Two split implementations give two answers. This is itself a
  split-invariance failure, at the representation level. It is not traced further.
- **The kernel session alone builds wrong bodies that only ops' contract stops.** Item 2 has 4 such cells
  at kernel level: plane corner chamfer at 2 sizes, plane join G2 and plane corner G2. One of them has
  volume 0, and two pass `check(All)`. Ops refuses the same input (`NotSolid` or `TooLarge 2.00`).

---------------------------------------------------------------------------------------------------

## 1. Split-invariance suite at kernel and ops level

Member C's split rows (seam/pole rows left out), round and chamfer, 62 split recipes × 2 kinds = 124 runs per level,
plus 14 unsplit references. All 124 run at both levels. The first run had 14 `setup` misses per level:
picks on a cylinder's seam vertex, and a second chord aimed at the wrong piece. They were fixed and
rerun (commit 35d7f774); the recipes below are the fixed ones.

| level | same | no path | solve failed | wrong body | judged |
|---|---|---|---|---|---|
| kernel | 96 | 16 | 12 | 0 | 124 |
| ops | 99 | 17 | 8 | 0 | 124 |
| app (C, 0.54.0 CLI 12-02, for comparison) | 130 of 162 incl. seam rows | 15 refusals with a size | 11 × 1001 | **6** | 162 |

Every row that is not "same" at some level (both kinds unless marked):

| family | split | kernel | ops | app (C) |
|---|---|---|---|---|
| box-convex r/c 4 | 2 strips in band (y 1, 2.5) | solve failed: corner step | solve failed: Corner Edge Computation Failure | 1001 Corner Edge |
| box-convex | 3 strips in band (y 1, 2, 3) | solve failed: corner step | solve failed: Corner Edge Computation Failure | 1001 Corner Edge |
| box-convex | slanted, crosses rail partway | **same** | **same** | refused 1.99 / 2 |
| box-two-edges r/c 6 | slanted through both bands | **same** | **same** | refused 1.99 / 2 |
| L-concave r/c 4 | 2 strips in floor (y 19, 17.5) | no path: `ConcaveOverflow` | no path: TooLarge 2.49 `RailLeavesFace` | **built wrong** (valid) |
| L-concave | 2 strips in wall (z 11, 12.5) | no path: `ConcaveOverflow` | no path: TooLarge 2.49 `RailLeavesFace` | **built wrong** |
| L-concave | 3 strips in floor (y 19, 18, 17) | no path: `ConcaveOverflow` | no path: TooLarge 1.99 `RailLeavesFace` | **built wrong** |
| L-concave | slanted floor / slanted wall, cross rail | same | same | (new rows) |
| boss-foot r/c 3 | 2 / 3 strips in cylinder wall | no path: `ConcaveOverflow` | no path: TooLarge 0.99 `RailLeavesFace` | refused 0.99 / 1 |
| boss-foot | slanted cylinder wall, crosses rail | no path: **`RailLeavesFace`** | no path: TooLarge 2.49 `RailLeavesFace` | refused 2.49 / 2.589 |
| cyl-rim r/c 3 | slanted side wall, crosses rail | no path: **`RailLeavesFace`** | no path: TooLarge 2.24 `RailLeavesFace` | refused 2.24 / 2.25 |
| cyl-rim | top split at x = 5, both pieces picked / one picked | solve failed: corner step | round **same** (ops repairs); chamfer solve failed: Corner Edge | chamfer 1001 Unable to Trim Rail Curve |
| cyl-rim | two chords in the band (x 13, 14) | no path: `JoinRailMissesSideEdge` | round same; chamfer TooLarge 0.99 | (not run by C) |
| corner3 r/c 4 | strip in band on top (y 2) / on front (z 18) | solve failed: corner step | round TooLarge 2.00 (no reason); chamfer solve failed: Unable to Compute Geometry | round refused 2; chamfer 1001 |

Sorting the 28 kernel failures (14 recipes × 2 kinds):

| sort | kernel runs | where | what it is |
|---|---|---|---|
| no path, `ConcaveOverflow` | 10 | 2-3 strips in a concave band (L, boss) | the support beyond the face is one face; a second strip has no continuation |
| no path, `RailLeavesFace` | 4 | slanted split on a **cylinder** | partway onto the same surface: not attempted on a cylinder |
| no path, `JoinRailMissesSideEdge` | 2 | two chords of the rim's top inside the band | a Join treats a split vertex as a real vertex |
| solve failed, corner step | 12 | 2-3 strips on convex box (4), strip at a 3-edge corner (4), rim split across (4) | corner dispatch sees a split vertex inside a band |
| solve failed at a crossing | **0** | | |

Answer to A versus C: on a plane, the partway path exists and is right in every case run. On a cylinder it
does not exist (a typed refusal, no solve). Where the solver does fail, it fails in corner construction
next to a split vertex, which is phase 3 of the plan (ends and corner dispatch from events). It is not
`recovery.rs`. The session records `roll_overs().len() == 0` in every built slanted case: the plane
cases build without the rollover machinery at all.

What ops adds over the kernel: it turns 4 corner solve failures into a build (cyl-rim round ×2,
two chords round) or a sized refusal (corner3 round, TooLarge 2.00 with no reason). It never turns a
kernel refusal into a build in item 1.

## 2. The slanted split across the other axes

Cells: {round, G2, equal chamfer, two-distance chamfer, variable} × {open end, Join, corner} ×
{plane, cylinder}, two sizes each, unsplit then split. Kernel level runs round, G2 and equal chamfer.
Two-distance and variable go through ops only, and a variable law on two or three non-tangent edges has
no ops entry (`n/a`, 8 cells per size pair).

A hit is a split run whose outcome differs from its own unsplit run. That means a refusal, a solve failure,
`NotSolid`, or a wrong or invalid body. A cell is excluded when its unsplit run already fails (G2 on the
cylinder at most sizes, and plane Join G2 at 2.5) or when it is `n/a`.

**Hit rate by number of axes added to (round, open end, plane):**

| axes | ops hits | ops rate | kernel hits | kernel rate |
|---|---|---|---|---|
| 0 | 0 / 2 | 0 % | 0 / 2 | 0 % |
| 1 | 6 / 14 | 43 % | 4 / 10 | 40 % |
| 2 | 16 / 22 | 73 % | 11 / 14 | 79 % |
| 3 | 8 / 8 | 100 % | 4 / 4 | 100 % |

Excluded (unsplit fails, or n/a): ops 14, kernel 6.

**Which axis carries the hits** (ops, both sizes):

| one axis added | hits |
|---|---|
| section kind only (G2, chamfer, two-distance, variable; plane, open end) | 0 / 8 |
| end only (Join or corner; round, plane) | 4 / 4 |
| surface only (cylinder; round, open end) | 2 / 2 |

So the kind does not matter alone. It matters only in combination: plane Join builds for chamfer and
two-distance, but fails for round (solve) and G2 (`NotSolid`); plane corner fails for every kind. The
end condition and the cylinder each fail on their own. The rate rises with every axis.

Per cell (big size / small size: plane 4 / 2.5, cylinder 3 / 2):

| cell | kernel | ops |
|---|---|---|
| plane open round / g2 / chamfer | same / same | same / same |
| plane open chamfer2 / variable | not run | same / same |
| plane join round | solve failed: corner step ×2 | solve failed: Edge Computation Failure After Rollover Adjustment ×2 |
| plane join g2 | **built wrong (volume 0)** / unsplit fails | NotSolid / unsplit fails |
| plane join chamfer / chamfer2 | same | same |
| plane corner round | same ×2 | TooLarge 2.00 (no reason) ×2 |
| plane corner g2 | built wrong (-0.046 mm³) / same | TooLarge 2.00 ×2 |
| plane corner chamfer | **built wrong (volume 0) ×2** | NotSolid ×2 |
| plane corner chamfer2 | not run | NotSolid ×2 |
| cyl open round / chamfer / chamfer2 / variable | solve failed: corner step | solve failed: Corner Edge Computation Failure ×2 each |
| cyl open g2 | unsplit fails / solve failed | unsplit fails / solve failed |
| cyl join round / chamfer / chamfer2 | solve failed: corner step | solve failed: Edge Computation Failure After Rollover Adjustment |
| cyl corner round | no path: `OverflowWithRollover` ×2 | **same ×2** (ops repairs) |
| cyl corner chamfer | no path: `BandsOverlap` ×2 | TooLarge 0.33 / 0.50 `BandsOverlap` |
| cyl corner chamfer2 | not run | NoRoom ×2 |
| cyl join / corner g2 | unsplit fails | unsplit fails |

Caveat on the cylinder cells. A plane through a cylinder side runs the whole height, so the slanted curve
also meets the end faces. It meets them at 60.4° and 75.6°, inside the band (rails at 63-73°). Those
cells therefore cross the rail partway **and** put a split vertex inside the band at the End. The solve
failures there are in the corner step at that End. Item 1's cylinder rows have no such End vertex (the
split curve is closed round the wall), and there the outcome is a clean `RailLeavesFace` refusal. Both
are composition failures; neither is a crossing solve.

## 3. The wrong L-block two-strip body: the app's `or_carried_on`

| run (round 4 / chamfer 4) | kernel session | ops `blend` | ops, no chain walk | app (C, CLI 12-02) |
|---|---|---|---|---|
| unsplit | 20137.345175 = closed form | same | same | same |
| one strip, y = 19 | closed form | closed form | closed form | (C: same) |
| one strip, y = 17.5 | closed form | closed form | closed form | |
| **two strips, y = 19 and 17.5** | **refused: `ConcaveOverflow`** | **refused: TooLarge 2.49 `RailLeavesFace`** | refused: TooLarge 2.49 | **built 20087.470119, valid, closed (wrong)** |

Closed forms: round 20000 + 40 r² (1 − π/4) = 20137.345175; chamfer 20000 + 40 d²/2 = 20320.
The chamfer behaves the same way: refused at kernel and ops; the app built 20140.0.

Both levels refuse on 5ee042f and on 2b3349e5 (the CLI's main). So the valid-but-wrong body is made
**above ops**. The only app path that builds after ops refuses a single pick with `TooLarge`, `Failed` or
`Wrapper` is `or_carried_on` → `concave_overflow_round` (`crates/kernel/src/blend.rs:269`). It carries the
flat face on and builds the concave round by booleans; with two strips it carries only the first one.
- Not ops: ops refuses at both chain settings, and none of its run-outs or turns fire.
- Not the kernel's cliff trim: the kernel refuses the cliff overflow (`ConcaveOverflow`) and builds
  nothing.

## 4. Reason census of the "operation failed" issues

45 open issues in `fillet-chamfer-issues.txt` are titled "operation failed". 15 have no geometry in their
text or are app/sketch reports (#9267, #4795, #7006, #12960, #13212, #2379, #5141, #6233, #11429, #17221,
#19788, #13339, #14549, #15276, #13406, the last folded into #15133). Stand-ins were built for the other 30 issues,
30 runs (#17224 at two radii; #2375 and #12376 share one). Every stand-in is synthetic, built from the issue text; no reporter file was opened.

| outcome | stand-ins |
|---|---|
| builds on main at both levels (does not reproduce) | 22: #3064 #4429 #7662 #10805 #11995 #15082 #12979 #14073 #15072 #18506 #5535 #5061 #12906 #12925 #16404 #16948 #4047 #4989 #3982 #7859 #15133 #2708 |
| … of those, builds but slowly | #2708 G2 r3 on a rounded-rectangle outline: 224 s kernel, 190 s ops |
| fails: **boundary reason** | 2: #3462 `RoundIntoMaterial` (ops TooLarge 0.79 `RunsIntoMaterial`); #17390 chord 5 on a 4 mm wall, `BandsOverlap` (ops NoRoom) |
| fails: **corner, no local-geometry reason** | 2: #12030 three overlapping cylinders' top arcs, solve failed in the corner step (ops 1001 Unable to Compute Geometry); #15388 boxes joined with 1 mm overlap across a round, corner `SmBlendCorner` NoRoom with no reason (ops TooLarge 0.92, no reason) |
| fails: **local-geometry reason** | **0** |
| could not run | 4: #17224 r2 and r6 (the stand-in's sphere minus cylinder boolean fails, status 1001); #15407 (a pick misses after the hole cuts); #2375/#12376 variable on a D-shaped arc (the seam split makes it a chain, which has no variable ops entry here) |

Counting the reproduced failures: boundary 2, corner/composition 2, local geometry 0, speed 1.
The census cannot size the 37 unknowns well. 22 of 26 runnable stand-ins build on today's main: the
reports are from 0.15-0.40, there have been over 120 blend merges since 11-08 alone (council §2.2), and stand-ins drawn from a
sentence miss the trigger. What it does say is that the reproduced remainder is boundary/composition, not
local geometry. Nothing found here moves the unknowns toward R2.

---------------------------------------------------------------------------------------------------

## Recipes (seed for the rebuild's suite)

All of these are in `probe::split_suite()`, `probe::grid()`, `probe_item3_lblock` and `probe::standins()`.
Units are mm. A box is `make_box(origin, size)`, a cylinder `make_cylinder(base, r, h)` about +Z. Splits
are `(face point, plane origin, plane normal)`. Picks are edge points, tangent-chained. Each family's
unsplit run is its reference: the same blend, the same refusal, the same size.

Bodies:
- `box` = box(0, [40, 30, 20]); `cyl` = cylinder(0, 15, 20)
- `L` = box(0, [40, 30, 10]) ∪ box([0, 20, 10], [40, 10, 20])
- `boss` = box(0, [60, 60, 10]) ∪ cylinder([30, 30, 10], 10, 15)
- `chain` = `box` with its edge at [0, 0, 10] rounded r5
- `flatcyl` = cylinder(0, 15, 40) ∩ box([-20, -20, -1], [28, 40, 42]) (flat at x = 8; edges at y = ±√161)

Item 1 families (round and chamfer each; size; pick):
- box-convex, 4, [20, 0, 20]; top face point [20, 15, 20]. Splits: y = 8; y = 8 and 12; y = 2; y = 2 and front z = 18.5;
  y = 1 and 2.5; y = 1, 2, 3; y = 2 and 8; y = 4 / 4.001 / 3.999; slanted origin [0, 2, 0] normal [-0.1, 1, 0];
  origin [10, 0, 0] normal [1, -1, 0] (picks [5, 0, 20], [25, 0, 20]); x = 15 (picks [7, 0, 20], [30, 0, 20], or [30, 0, 20] alone);
  x = 39.7 (picks [20, 0, 20], [39.85, 0, 20]); y = 2 and x = 15.
- cyl-rim, 3, [0, 15, 20]; side face point [0, 15, 10]. Splits: z = 12; z = 12 and 8; z = 18.5; z = 19 and 18; z = 19, 18.2, 17.5; z = 17;
  slanted origin [0, 0, 17] normal [-0.05, 0, 1]; top x = 5, x = 13.5, x = ±13.5, x = 13 then x = 14 (face point [13.8, 0, 20]).
  The second pick is at 10° on the rim, [14.772, 2.605, 20], off the seam.
- L-concave, 4, [20, 20, 10]; floor [20, 10, 10], wall [20, 20, 20]. Splits: y = 10; y = 18; z = 12; y = 18 and z = 12; y = 19 and 17.5;
  z = 11 and 12.5; y = 19, 18, 17; y = 18 and 10; y = 16; slanted floor origin [0, 18, 0] normal [0.1, 1, 0];
  slanted wall origin [20, 0, 14] normal [0.1, 0, 1]; x = 15 (picks [7, 20, 10], [30, 20, 10]).
- boss-foot, 3, [30, 40, 10]; wall [30, 40, 20], plate [5, 5, 10]. Splits: z = 18; z = 11.5; z = 11 and 12; z = 11, 11.8, 12.5;
  z = 11.5 and 18; slanted origin [30, 30, 13] normal [0.05, 0, 1]; plate y = 30 (picks [30, 40, 10], [30, 20, 10] or one);
  plate x = 41.5; x = 41.5 and y = 41.5 (foot picks off the seam at 10° and 45°).
- corner3, 4, picks [20, 0, 20], [0, 15, 20], [0, 0, 10] (+ the split piece): top y = 20 / 6 / 4.5 / 2; front z = 18.
- chain-short-piece, 3, [20, 0, 20] on `chain`; front face [20, 0, 10] split at x = 25 / 6 / 5.1 / 5.01.
- box-two-edges, 6, picks [20, 0, 20], [20, 30, 20]: top y = 15; y = 3; slanted origin [0, 2, 0] normal [-0.65, 1, 0].

Item 2 grid:
- plane cells on `box`: split top [20, 15, 20] by origin [0, 2, 0], normal [-0.1, 1, 0] (rail y = 4 crossed at x = 20).
  Open [20, 0, 20]; Join + [40, 0, 10]; corner + [40, 15, 20]. Sizes 4 and 2.5.
- cylinder cells on `flatcyl`: split the curved face [-15, 0, 20] by the plane through (15 cos 68°, 15 sin 68°, 20) with normal
  (−sin 68°, cos 68°, 0.1). Open [8, √161, 20]; Join + [8, 0, 40]; corner + [0, 15, 40]. Sizes 3 and 2.
- Two-distance: second distance 0.625 × size, first along the face most facing [0.1, −0.2, 1] (plane) or [−0.3, 1, 0.1] (cylinder).
  Variable: linear law 0.75 → 1.25 × size from [0, 0, 20] (plane) or [8, √161, 0] (cylinder).

Item 3: `L` with floor splits y = 19 and 17.5, round 4 / chamfer 4 at [20, 20, 10]; expected closed form above.

Item 4 stand-ins: `probe::standins()`, one function per issue (`s3064` … `s15407`), each with its pick, kind and size.

Fixes to the recipes before they become suite cases:
- Pick off seam vertices. The cylinder seam at angle 0 makes a pick ambiguous; this cost a rerun.
- Bound each case in time (#2708 G2 takes over 3 minutes).
- Replace #17224's stand-in, whose boolean fails before any blend.
- The cylinder grid split should end outside the band (a closed ellipse, as in item 1's rim row), so a
  cylinder cell tests one crossing and not a crossing plus an End vertex.

## Not done or open

- The app's split versus ops' `split_faces` on the box slanted case (finding above) is not traced.
- The variable × {Join, corner} cells have no ops entry. A kernel-level law on non-chain edges was not driven.
- Kernel level does not run two-distance chamfer or variable.
- The census is 30 runs of 29 synthetic stand-ins; it bounds nothing about the unknowns beyond "what
  reproduces is not local geometry".
