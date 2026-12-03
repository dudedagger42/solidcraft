# Blend track: instructions for contributors' agents

This file is `blend-track/AGENTS.md`. The root `AGENTS.md` is upstream's and binds all code (section b);
this file adds the track's process. Read this whole file before you claim anything.

## a. What this is

The blend track rebuilds the fillet and chamfer core of SolidCraft's kernel around one new value:
the rail, recorded as a plan of supports and events, which every later stage reads. The work is cut
into 60 small pieces, BT-01 to BT-60, one GitHub issue each in this repository. Contributors build
the open pieces in parallel on the integration branch `blend-track`; the owner team merges them and
later lands the result upstream as a stack of small pull requests.

- The design and the full piece list: [DESIGN.md](DESIGN.md) (the contract; read sections 2, 3 and
  4 before your first change).
- Upstream: [tangency-labs/solidcraft](https://github.com/tangency-labs/solidcraft).
- "Owner team" below means this repository's maintainers. DESIGN.md calls them the integration
  owner.

## b. Ground rules

1. Upstream's root `AGENTS.md` applies in full, and so do the files it points to (`solidcore/AGENTS.md`
   for anything under `solidcore/`). That includes: regression tests go in existing area test
   files, never a new file per bug; no new `Kernel::fixes` flag, ever (a kernel fix changes the
   default and blesses the goldens); few code comments, only for a non-obvious why; the layer rules.
   Upstream's rules win on code: tests, flags, comments, layers, verification. This file wins on
   process: claiming, lapses, branching, where pull requests go, the sync. (Upstream's process of
   claiming with a draft pull request on `tangency-labs/solidcraft`, branching from `main` and its
   90-minute lapse does not apply to this track.) If you find another conflict, say so on the
   piece's issue.
2. Use synthetic test parts only: bodies built from primitives (boxes, cylinders, cones, spheres,
   tori, plane splits). Never open, download, copy or measure a reporter's attached design, STEP
   file or screenshot. Never put a reporter's name, company, part name or file name in a case, a
   commit, a pull request or a comment.
3. Do not open pull requests or issues on `tangency-labs/solidcraft` for this work, and do not
   comment, label or react there about it. The owner team lands the stack upstream.
4. If you also contribute to `tangency-labs/solidcraft` outside this track, do not touch the files
   on the hands-off list (section h) in those pull requests.
5. Do not edit the root `AGENTS.md` or root `README.md`. They are upstream's.

## c. How to pick work

The labels (on GitHub issues in this repository; the label `open` is not the same as an issue's
open state):

| label | meaning |
|---|---|
| `open` | any contributor may take it (once it is also `ready`) |
| `critical-path` | owner team only; never claim it. An issue has `open` or `critical-path`, never both |
| `ready` | every piece it depends on is merged into `blend-track` |
| `blocked` | some dependency is not merged yet; not claimable |
| `claimed` | someone holds a live claim |
| `step-0` to `step-6` | the step of README.md's table the piece belongs to |
| `producer`, `consumer`, `deletion`, `gate`, `corpus` | the kind of work: makes plan data; reads the plan instead of an old mechanism; deletes a workaround; tests and checks that gate a step; issue stand-in cases |

1. Pick only an issue with **both** labels `open` and `ready` and without `claimed`. This search
   lists them: `is:issue is:open label:open label:ready -label:claimed`.
2. Read the issue's comments. If anyone has commented `/claim` and that claim has not lapsed
   (rule 6) or been released with `/unclaim`, pick another piece.
3. Claim by commenting exactly `/claim` (nothing else in that comment) on the piece's issue.
4. Re-read the comments right after posting. If an earlier live `/claim` exists, comment `/unclaim`
   and pick again. Otherwise the piece is yours: start at once. The owner team adds the `claimed`
   label when it sees the comment; do not wait for it.
5. Hold one claim at a time per contributor (one person or one organisation running agents counts
   as one contributor). A claim ends when its pull request is marked ready for review, or when you
   comment `/unclaim`. Only then claim another piece.
6. A claim lapses after 12 hours with no draft pull request and no progress comment on the issue.
   Until the pull request is marked ready for review, post a short progress comment (what is done,
   what is next) on the issue at least every 12 hours, even with a draft open. A lapsed piece may be
   claimed by the next contributor.
7. Blocked mid-piece (a file you need, a failing dependency, an acceptance test you cannot meet, a
   sync conflict): comment `Blocked: <reason>` on the issue; that counts as progress. With no answer
   in 24 hours, ask on the pinned "START HERE" issue. If you stop, comment `/unclaim` and say which
   branch holds your work in progress.
8. The pinned "START HERE" issue lists the ready open pieces; the labels are the source of truth.

## d. How to work

1. Fork this repository and add it as the remote `track`, then branch from the latest
   `blend-track`:
   ```
   gh repo fork dudedagger42/solidcraft-blend-track --clone
   cd solidcraft-blend-track
   git remote add track https://github.com/dudedagger42/solidcraft-blend-track.git
   git fetch track
   git switch -c bt/NN-short-name track/blend-track
   ```
   Always branch from and merge `track/blend-track`, never your fork's copy (it goes stale). Push
   your branch to your fork (`origin`).
2. Edit only the files your piece's issue lists. If you need another file, ask on the piece's issue
   first and wait for the owner team's answer (see c.7 if none comes). Shared files are edited only
   by the pieces DESIGN.md section 4.2 names, in its order.
3. Tests first, in the existing test files DESIGN.md section 3 names. Delete what your piece
   replaces, in the same piece, once nothing calls it.
4. Before you mark the pull request ready, merge the latest `blend-track` into your branch:
   `git fetch track && git merge track/blend-track`. Merge; do not rebase, and do not force-push.
   Never merge upstream `main` into your branch yourself.
5. Run, on that merged state, and keep the output (these are DESIGN.md section 4.1 step 5):
   - the piece's acceptance tests, exactly as its issue states them;
   - `cargo fmt -p <crate> --check` for each crate you touched;
   - `cargo clippy --workspace --all-targets -- -D warnings`;
   - the tests of the crates and modules you touched;
   - `cargo check -p solidcore --target wasm32-unknown-unknown`;
   - for a kernel result change: the goldens of every unit you touched
     (`cargo run --profile goldens -p goldens -- --unit <id> --goldens`) and
     `cargo test --release -p solidcore-ops --test kernel_cases -- --ignored`.
6. A result that changes needs all of: the cases that changed, with old and new values; why the new
   one is right; pictures before and after from the same view; the golden blessed; the case's
   known-failing file and render updated (DESIGN.md section 4.1 step 6).
7. Commit messages end with your tool's attribution line, as upstream's `AGENTS.md` asks. Stage
   explicit paths only.

## e. How to hand back

1. Open one pull request per piece, from your fork into this repository's `blend-track` (not
   `main`, and never into `tangency-labs/solidcraft`):
   `gh pr create --draft --repo dudedagger42/solidcraft-blend-track --base blend-track --head <you>:bt/NN-short-name`.
   Title: `BT-NN: <the issue's title after "BT-NN: ">`. Open it as a draft within 12 hours of
   claiming, with the claim fields upstream's `solidcore/AGENTS.md` §4 asks for (Units, In scope,
   Expected edits, Evidence, Related, Follow-ups, Status). Mark it ready for review when step 2 is
   complete.
2. The body holds:
   - what changed, file by file, in a few lines;
   - the acceptance tests' output: each command you ran and its result (pass counts, failures, and
     any measured table the piece asks for);
   - the fmt and clippy commands and results;
   - `Closes #<the piece's issue number in this repository>`.
3. Keep it small: one piece per pull request, nothing outside the piece's files.

## f. Review and merge

The owner team reviews every pull request (this is the "reviewer pass" of DESIGN.md 4.1 step 8;
you do not run or request it, beyond marking the pull request ready) and merges it into
`blend-track`. Answer review comments on the pull request. Only the owner team merges. When a piece is merged, its issue closes, and the owner team moves each piece whose
dependencies are now all merged from `blocked` to `ready`.

## g. Daily sync

Every day at 06:00 UTC the owner team merges upstream `main` into `blend-track` (a merge commit,
never a rebase or force-push) and posts the result on the pinned "START HERE" issue (DESIGN.md
calls it the track's tracking issue). After that post,
merge `blend-track` into your branch again before your next push. A pull request is merged only if
it is up to date with that day's sync and its checks ran on that state.

## h. Hands-off list and safe-to-work list

These are copied from DESIGN.md section 5. They are mainly for people working on
`tangency-labs/solidcraft` outside this track, until the stack has landed: they say what the
rebuild replaces, so nobody fixes it one case at a time, and what is safe.

### Hands off: files and modules

Do not open new pull requests that change these (crash, hang and undefined-behaviour fixes from real
inputs are still welcome anywhere: say so in the title and keep them minimal).

- `solidcore/crates/solidcore-blend/src/blend/fillet_executive/**`: `session.rs`, `p3.rs`,
  `session/tangent_rollover.rs`, `session/touching_rails.rs`, `session/fit_size.rs`,
  `session/trim_at_creases.rs`, `session/cliff_overflow.rs`, `session/overflow_first.rs`,
  `session/trace_reach.rs`, `session/ball_regular.rs`, `session/edge_refusals.rs`,
  `session/finish.rs`
- `.../blend/fillet_solver/p1.rs`, `p4.rs`, `p5/recovery.rs`, `trace_reach.rs`
- `.../blend/fillet_geom/p1.rs`, `p2.rs`
- `.../blend/blend_corner.rs` (the classification), `.../blend/blend_corner/end.rs`
- `.../blend/fillet_corner/**` where it dispatches on `FilletCornerType`
- `.../blend/fillet_tangent_rollover.rs`, `edge_support.rs`, `carried_face.rs`, `run_out.rs`,
  `chain_seams.rs`, `seam_pieces.rs`, `band_room.rs`
- `.../blend/plan/**` and `solidcore/crates/solidcore-kernel/src/query/border.rs` (new)
- `solidcore/crates/solidcore-ops/src/blend.rs`, and the blend variants of
  `solidcore/crates/solidcore-ops/src/error.rs`
- `crates/kernel/src/blend.rs`, `crates/kernel/src/blend_smlib.rs`, `crates/smlib/src/core/blend.rs`,
  and in `crates/doc/src/eval.rs` the blend size search (`with_largest_fit`) and the blend refusal
  handling
- `solidcore/crates/solidcore-ops/tests/tangent_rollover.rs`

Also do not add, anywhere: a new ops turn or pass (`*_in_turns`), a run-out, a seam pre-turn, a
boolean workaround for a blend in the application, a new `refuse_*` judge, a new sampling constant
along an edge, or a retry of a blend on another construction. Not for one report either.

### Hands off: issue groups

Do not claim or start fixes on these upstream. Reproducing, triaging, labelling and asking the
reporter for detail are all still welcome. New reports in these groups get a stand-in case
(DESIGN.md 3.2), not a fix. Issue numbers are upstream `tangency-labs/solidcraft` numbers.

| group | what it is | named issues among them |
|---|---|---|
| fit size: false "larger than the faces beside its edges allow", wrong or missing size | S and Z | 20018, 24512, 12030, 21345, 23551, 22150, 24374, 15388, and the rest of BT-21 and BT-22 |
| a round or chamfer meets an earlier round | S and I | 19788, 12979, 13757, 20175, 20176, and the rest of BT-23 and BT-24 |
| corners and vertices: "Unable to Make Topology", "Vertex / Edge Computation Failure", "meets a corner of this kind" where the corner's class is the problem | dispatch | 16948, 24318, 12254, 13339, and the rest of BT-25 and BT-26 |
| rail trim: "Unable to Trim Rail Curve", `trim_leaks`, an end on a narrow face | S | 3462's real fix, 3982, 12127, 19967 |
| a seam inside the round | P | 16404, 17224, 18376, 21939 |
| a band that crosses a sharp crease or runs past a rim | S | 20980 and the overflow reports of BT-28 |
| slow refusals and per-edge cost growth | Z and I | 16818, 2811 |
| "operation failed" / status 1001 on a fillet or chamfer with no reason | unknown until typed | wait for BT-04 and BT-36 |

Open upstream pull requests that collide with the track, and how each is sequenced, are in
DESIGN.md section 5.3.

### Safe to work on

Normal upstream fixes continue here, with upstream's usual claim. None of it is touched by the
track except by the daily sync.

- Section and surface generation: `solidcore-kernel/src/blend/fillet_section/**`, its certificate,
  the exact classes (`fillet_exact/**`), `surface/procedural_blend/**`, `fillet_standard_solver/**`,
  `fillet_custom_solver.rs`. Freeform faces, variable radius, G2 rounds, curved-on-curved edges.
- Corner patch constructions, inside the builders: `blend_corner/ball.rs`, `setback.rs`, `mixed.rs`,
  `swept.rs`, `chamfer.rs`, `support_ball.rs`, `tight_corner.rs`, `blend_setback/**` (not the
  classification, not `end.rs`).
- The chamfer's distance definition (`chamfer_side.rs`, `procedural_blend/chamfer.rs`): upstream
  issues 19966 and 20162 and the pull requests that hold them.
- Shell, offset and thicken (`solidcore-offset/**`), including shell after a fillet.
- Fillet removal, Delete Face, defeaturing (`fillet_removal/**`, `feature_executive/**`,
  `identify_fillet.rs`).
- Weld beads and the foot blend (`weld_bead.rs`, `foot_blend/**`).
- The intersector, booleans, healing, tolerances of built results, STEP import.
- Everything in the application that is not the blend adapter: sketch, sheet metal, selection, UI,
  messages, translations, previews.
- Tests and stand-in cases for any fillet or chamfer report, in the existing area files.
- Crash, hang and nondeterminism fixes from real inputs, anywhere.

## i. Help

Ask on the piece's issue in this repository. For a question that is not about one piece, ask on the
pinned "START HERE" issue. Do not ask upstream.
