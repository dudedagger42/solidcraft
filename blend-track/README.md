# Blend track

A weekend rebuild of the fillet and chamfer core of
[SolidCraft](https://github.com/tangency-labs/solidcraft), built in parallel by many contributors
and their agents, then landed upstream as a stack of small pull requests.

**Want to help? Read [blend-track/AGENTS.md](AGENTS.md), then pick an issue labelled `open` + `ready`.**

## What

Today a blend is built per picked edge, with one support face per side. Everything else the rolling
ball rests on (the next smooth face, a sliver, an earlier round, a sharp edge, a seam) is patched
afterwards by its own repair, retry or boolean workaround. Each works alone; they do not compose.
The track makes the rail a first-class value: one `BlendPlan` per blend call, holding per smooth
chain an ordered list of pieces (a stretch with a fixed pair of supports) joined by typed events.
Every later stage (ends, corners, refusal sizes, band meetings, closure, build order) reads the plan
and nothing else, and the workarounds are deleted.

## Why

On synthetic parts, splitting a support face on its own surface (which leaves the solid unchanged)
changes the outcome in 26 of 32 composed cases, six of them valid bodies of the wrong shape. The
same root cause sits under about half of the open fillet and chamfer issues. A refusal should also
name a size that builds, without building candidate sizes to find it.

## Status

- Integration branch: `blend-track` (this repository's default branch), based on upstream `main`
  at `5ee042f6b5`, synced with upstream daily at 06:00 UTC.
- 60 pieces, one issue each: 14 critical path (owner team), 46 open to contributors.
- Step 1 (BT-37, BT-39, BT-42) is the go / no-go gate for the whole idea (DESIGN.md 1.4).
- Live state: the issue labels, and the pinned "START HERE" issue.

## Steps

| step | pieces | what it delivers |
|---|---|---|
| 0 Contract and observation | BT-01 to BT-20 | the plan types, the border walker, the split-invariance suite, typed errors, gates; the plan records what every existing mechanism does, with no behaviour change |
| corpus (wave 1, in parallel) | BT-21 to BT-36 | a synthetic stand-in case for each open fillet and chamfer issue, and the census of failure reasons |
| 1 Support as a list | BT-37, BT-39, BT-42 | a side's support is a sequence of faces; the carried-face workaround goes (go / no-go gate) |
| 2 Switch in the trace | BT-38, BT-40, BT-41 | a rail changes support partway, inside the trace |
| 3 Ends and corner dispatch | BT-43 to BT-47 | ends and corner classes read from the plan; the run-out goes |
| 4 Sizes from events | BT-48, BT-49, BT-51, BT-55 | refusals name the first event's size; the application stops searching sizes by building |
| 5 Meets and closure | BT-50, BT-52, BT-53, BT-54 | band meetings are events; a closure gate; one blend call is one session run |
| 6 Seams and close | BT-56 to BT-60 | seams are not events; the old carriers are deleted; the design page updated; the upstream stack cut |

## How to help

1. Read [blend-track/AGENTS.md](AGENTS.md) (the rules for you and your agents) and the parts of
   [DESIGN.md](DESIGN.md) your piece points to.
2. Pick an issue labelled `open` and `ready` that nobody has claimed; comment `/claim`.
3. Branch from `blend-track`, build the piece, and open a pull request into `blend-track` titled
   `BT-NN: ...` with your test output and `Closes #<issue>`.

Questions go on the piece's issue. Please do not open issues or comment on the upstream repository
about this work; the owner team lands it there.
