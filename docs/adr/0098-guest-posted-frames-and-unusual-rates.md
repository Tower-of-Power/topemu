<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0098 — Frames posted by the guest, and pacing at unusual rates

- Status: Accepted, subject to the draft checks and independent review of the implementing revision
- Date: 2026-12-30
- Deciders: the owner, with acceptance delegated to the architecture guardian
- Inputs: [#3230](https://github.com/Tower-of-Power/topemu/issues/3230),
  epic [#3062](https://github.com/Tower-of-Power/topemu/issues/3062),
  [ADR-0006](0006-frontend-core-contract-and-video-backends.md),
  [ADR-0062 §§5.3 and 7](0062-zeebo-family.md),
  [ADR-0063 §12](0063-video-frame-contract-views-interlace-rasters.md),
  [ADR-0094 §§2–3](0094-zeebo-and-ngage-identity-allocation.md)
- Amends: nothing. It gives ADR-0063 §§12.1, 12.2, 12.4 and 12.5 their shared
  code and states what a family must supply

## Context

ADR-0063 §12 decided what a frame step is, which posted image it shows and when
a session may answer `VideoOut::Duplicate`. Its steps A to D are on main: the
timer test at 4000/53 Hz, the rules of the repeat mark, `ends_frame_step` and
the WonderSwan session. Two things were left open.

1. **Each posting machine would write the rules again.** `top-zeebo` finds the
   next edge of its own grid (`crates/top-zeebo/src/timing.rs`,
   `field_edge_after`), and no other family can use it. Nothing shared remembers
   which image the host holds. The only version was a flag in a runtime test.
2. **The rates were settled one at a time.** The WonderSwan and the Lynx have
   driver tests. Nothing states the rule for all of them.

*Failing scenario.* A Zeebo program posts in a step that run-ahead predicts, and
the player then changes the pad. The machine goes back to the image before the
post. The host still holds the predicted one. A session that only asks "was
there a post in this step?" answers `Duplicate`, and the wrong image stays on
the screen until the program posts again.

## Decision

### 1. The grid

1. A machine without a raster ends a frame step at every multiple of a constant
   period, counted from the zero of the time that its cuts carry. It does so
   with no post, one post or many. `top_host_api::posted::FieldGrid` is that rule.
2. The period is a whole number of ticks. A rate that does not divide the
   family's clock is settled in the timebase, as ADR-0094 §3 says, and not by
   rounding edges here.
3. The grid stores no position. The step of a tick and its end follow from the
   tick alone. A stop, a state load, a rewind and a replay therefore end each
   step on the same tick, and nothing is added to a savestate.
4. A post never ends a step, moves an edge or wakes the host. Neither does the
   display, the speed of the host or an option.
5. `edge_after` has no answer past the last tick. The domain still checks its own
   horizon first (ADR-0094 §2).

| Machine | Period | State |
| --- | --- | --- |
| Zeebo | 8,808,800 ticks, 60000/1001 Hz | decided in ADR-0062 §3 and ADR-0094 §2. The order of a post on an edge is ADR-0062 §5.3 |
| N-Gage | pending | the family's ADR, for which 0061 is reserved, has to pick a constant in guest time. The rate of the panel is unknown ([U-5300](../unknowns/U-5300-ngage-panel-refresh.md)), so the choice must be recorded as one |

### 2. The image and its mark

1. A step shows the image posted last before its edge. A post on the tick of an
   edge belongs to the next step. Earlier posts of the step are not shown, and
   that changes no state and no digest.
2. `top_host_api::posted::PostedFrames` decides between a whole picture and a
   repeat. It counts posts and remembers the count at the last picture handed
   out. It never compares pixels.

   | Event | Call | Next picture |
   | --- | --- | --- |
   | The program posts, with or without video, predicted or not | `post`, for each post | whole |
   | A step that asks for video | `present` | the answer: `Whole` or `Repeat` |
   | A step with `video: false` | no `present`. Each post still calls `post` | whole if it posted, else unchanged |
   | Run-ahead goes back, and the discarded part posted | `roll_back` | whole |
   | Run-ahead goes back, and it did not post | `roll_back` | unchanged |
   | Power-on, reset, load, rewind, an option or layer that changes the picture | `invalidate` | whole |

3. The count only grows. A load, a rewind or a rollback does not take it back, so
   a later post never takes the number of an earlier one. These events can change
   the image without a post, and clearing the note is what covers them.
4. The note belongs to the session. It is not machine state: it is not saved,
   hashed or shown to the guest. The image itself is machine state.
5. A repeated step still delivers a complete canonical field with the same digest
   (ADR-0063 §12.3). Only the picture for the host is left out.
6. Raster machines do not use either type. Short fields keep `ends_frame_step`.

### 3. Unusual rates

1. A family declares its exact nominal rate in `AvInfo::fps` and gives each cut in
   ticks of its own clock. It never rounds to 50, 60 or 75 Hz.
2. The timer computes each deadline from one anchor, as
   `ticks × 10⁹ × denominator ÷ numerator`, in integers. Rounding is less than a
   nanosecond for each deadline and does not add up.
3. Steps of unequal length change the ticks between two cuts, and the timer needs
   nothing more. Such a family gives `fixed_vsync_field`, and `CadenceWindow`
   allows display sync only after 16 aligned steps within its tolerance. If the
   declared rate itself changes, as on the Lynx, the driver takes a new anchor
   and clears that window.
4. A display can be used for sync only within 0.2 % of a whole multiple of the
   rate. Otherwise the timer paces, the display drops or repeats whole pictures,
   and the guest keeps its own rate.

The table says which displays pass the test of rule 4. A display that fits still
needs the other gates: no variable refresh, and a full cadence window where the
family has one.

| Rate | Hz | At 60 Hz | At 75 Hz | At 120 Hz | At 144 Hz |
| --- | ---: | --- | --- | --- | --- |
| Neo Geo MVS, 15625/264 | 59.186 | no | no | no | no |
| Game Boy, 262144/4389 | 59.728 | no | no | no | no |
| Lynx, 200000/3339 | 59.898 | fits | no | fits | no |
| Zeebo, 60000/1001 | 59.940 | fits | no | fits | no |
| Lynx, 200000/2667 | 74.991 | no | fits | no | no |
| WonderSwan, 4000/53 | 75.472 | no | no | no | no |

This needs no product code in `crates/top-runtime/src/pacing.rs`.

### 4. Ownership and scope

`top-host-api` owns both types. A machine calls nothing in them: its session uses
the grid to find the end of a run and the note to choose a `VideoOut`. The Zeebo
session (ADR-0063 §12.7, step E) is the first product user and is its family's
work, as is the grid of the N-Gage.

## Consequences

- A posting family supplies one constant and calls five functions.
- **Savestate identity:** none. No layout, epoch or `schemas/*.lock` file changes.
- **Determinism:** the grid is integer arithmetic on guest ticks. The note is
  outside the machine and cannot reach it.
- **Speed:** a division for each step, and none for a raster machine.
- A program that posts faster than the grid loses pictures on screen. One
  that posts at half the rate of the grid has a repeat in every other step.

## Alternatives considered

- **End a step at each post.** The length of a step would depend on the program.
  One that stops posting would stop movies, frame advance and input as well.
- **Pace by the posts.** Audio follows guest time, so sound would drift from the
  picture whenever the program is late.
- **A flag for "new image" instead of a count.** A flag cannot tell whether a post
  was made before or after the point that run-ahead returns to.
- **Save the note.** It describes the host and not the machine. A state loaded in
  another session would claim that its host holds a picture it never got.
- **Stretch a rate to the nearest display**, for example 75.47 to 75 Hz. It is
  0.63 % off, more than the 0.5 % that the audio rate controller can absorb.
- **A grid with a fractional period.** Both posting families have a clock on
  which a whole period can be chosen.

## Acceptance tests

- `top-host-api`, `posted`: posts on, before and after an edge; the last tick;
  60,000 Zeebo steps are exactly 1,001 seconds; steps with zero, one and three
  posts; the same steps when a run stops on any side of a post or an edge; every
  five-step run of posts, predictions and calls without video, in which a repeat
  always means the image that the host holds.
- `top-runtime`, `driver/repeat_tests.rs`: the scripted session now uses
  `PostedFrames`, over a load, a rewind, run-ahead and a slow shell.
- `top-runtime`, `pacing`: for each rate above, every deadline up to the first
  one on a whole second is the exact time rounded down; steps whose length
  changes every time; the table of displays.

## Unverified and open questions

- No Zeebo or N-Gage session exists, so no real program has used the grid. When
  the Zeebo console takes a posted frame is
  [U-5430](../unknowns/U-5430-zeebo-frame-post-and-pacing.md).
- **UNVERIFIED:** how a dropped or repeated picture looks at these rates on a
  real display. The tests use a virtual clock.
