<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0079 — An external MAME reference seat on a native Workbench

- Status: Accepted, with the [dynamic raster amendment](#dynamic-raster-amendment)
  and [parked command amendment](#parked-command-amendment)
- Date: 2026-12-27
- Deciders: Architecture guardian under the owner's delegation, 2026-12-27
- Inputs: [MAME in the Workbench](../research/mame-in-workbench.md),
  [ADR-0006](0006-frontend-core-contract-and-video-backends.md) §§1.6–2,
  [ADR-0042](0042-movie-container.md) §2
- Amends: [ADR-0040](0040-multi-machine-bench.md) §§2.4, 2.9–2.12

## Context

A player wants to route Coin to a native game and a stock MAME driver,
take one turn on each, and inspect both rasters and the sound delivered
between cuts. The live host has a native-only bench. Its headless comparator
can already put a libretro guest behind a runtime session, but a stalled
in-process guest can stall the entire application. A foreign guest also
cannot supply the evidence required for native replay.

The relevant contracts are `crates/top-host-api/src/lib.rs:97–227`,
`crates/top-workbench/src/seat.rs:46–75,114–199` and
`crates/top-runtime/src/bench/seat.rs:245–270,368–425`. The 0.289 interface
evidence and its limits are in the [dossier, option B](../research/mame-in-workbench.md#b--drive-stock-mame-with-a-fixed-lua-command-set).
Confidence is single-source for those binding details. No hardware accuracy
claim follows from agreement between two emulators.

## Decision

1. **Placement.** Permit one unlinked, observation-only reference on a
   native desktop bench. The host still owns the entire bench. Keep law
   revision 1, the native grid, routing, holds, release, split mixer and
   stop rules. No exported bench, cables, early starts, speculative runs,
   replay, run-ahead, coordinated saves or rewind with this seat. No change
   to eligibility, identity or recovery rules for all-native benches.
   `top-mame-seat` implements `CoreSession` and a field-only `Seat` directly
   for headless use. A later live runtime adapter must preserve its admission
   and fault semantics before enabling any desktop command.
2. **Trust and isolation.** Option B uses a trusted user-supplied executable
   and independently written MPL-2.0 Lua bootstrap. No MAME library, source,
   downloader or executable is linked or bundled. No dependency enters the
   kernel, families or bench law. Start with little-endian POSIX hosts, a
   private working and writable tree per child, one explicit ROM search
   directory, disabled physical inputs, no config import and an isolated
   plugin path. The process boundary contains crashes, but grants no file
   sandbox. Review licensing and distribution before shipping either artifact.
3. **Transport.** One blocking pipe pair per child. A fixed POSIX shell
   command moves the inherited pipes to descriptors 3 and 4, redirects
   standard streams to `/dev/null` and replaces itself with the executable.
   The executable and its arguments never enter the script text. Lua opens
   the pipes through `/dev/fd`. Diagnostics stay off the protocol even
   during hard reset. A fixed command vocabulary carries data only.
   Check the version, generation, request sequence, expected edge, sizes and
   reply kind. Limit each operation and bound the whole exchange including
   writes. A parked callback sleeps in a read and exits on EOF. A timeout,
   partial reply, invalid evidence, child failure or uncertain mutation
   retires that child. No retry. Report a stopped core at the last good cut
   and a failed bench turn. Never publish partial output or a synthetic field.
4. **Cuts.** Record the first running callback's guest time and screen
   number as preroll. One credit applies all mapped digital levels before
   returning from the frame-done callback. Park at the next running callback.
   Accept exactly one screen increment and one declared period P in
   attoseconds. Use one edge per accepted field at reduced rate 10¹⁸/P.
   Reject changed clocks or geometry. Timeouts use host time only outside
   the guest. Keep the screen tag, raw XRGB raster and original 48 kHz float
   speaker blocks with their own times and indices. The two selected speaker
   channels can coincide for mono. A 50 Hz sound hook may supply zero or
   several blocks in a field. Never manufacture samples to fill a field.
   Playback converts once to signed stereo PCM and counts delivered samples.
   Require a single raster, LCD or SVG screen and check the preroll bitmap's
   length. The manual omits `screen_type`. The pinned 0.289 binding exposes the
   [property](https://github.com/mamedev/mame/blob/f34f02505e32c1993c6a782b6814232cbfc74e36/src/frontend/mame/luaengine.cpp#L1894)
   and [string values](https://github.com/mamedev/mame/blob/f34f02505e32c1993c6a782b6814232cbfc74e36/src/frontend/mame/luaengine.cpp#L446-L454)
   (single-source). A different or missing type fails closed. Optional
   host-side `XRGB8888` rotation or upright orientation (from
   `screen:orientation()`) may be enabled explicitly at launch; the default
   keeps raw driver orientation unchanged.
5. **Commands.** Validate an entire event batch before changing any latch.
   Accept only mapped, untimed digital fields (`controller`, `misc` and
   `keyboard` type classes) and soft reset. Optional media-slot bindings
   (`cart`, `flop1`, `cass`, `quik`, …) are validated against an allowlist of
   MAME image device slot names and safe values before spawning, while
   continuing to refuse arbitrary CLI overrides. A soft reset is staged
   until the next credit and must be observed through the reset notifier
   before completion. Hard reset consumes the session, reacquires machine
   objects and establishes a new origin. Power-on requires a fresh launch.
   Read-only inspection at a parked cut is limited to integer registers and
   named 8-bit RAM shares selected through the configured address map.
   These report backing bytes independently of runtime bus handlers.
   Mirrored pure RAM share entries (`handlertype == "ram"`, `address_mask == 0`,
   disjoint mirror bits) may be read by masking each address into the backing
   share only when every byte in the requested range maps unambiguously to
   that single RAM share without overlapping any non-RAM handler. Reject
   masked, degenerate or ambiguous entries. No console or expressions.
   Same-instance state save/load is experimental. The bootstrap uses MAME's
   scheduled `save`/`load` in the child's private `sta/` tree with
   `pre_save`/`post_load` notifiers and pause-parking so MAME's scheduler
   time and screen frame counter synchronize cleanly outside frame callbacks.
   Bind opaque bytes to the instance and reset epoch, restore the cut and
   controls, and check guest time and frame. A failed foreign load can lose
   the session. No portable state, managed tokens, bench checkpoint or
   state-preservation guarantee.
6. **Integrity and evidence.** Every reference and derivative is permanently
   non-canonical, even alone. Refuse Hardcore, Ranked and Verify at launch
   and dispatch. Include a machine-altering entry in the ordinary integrity
   gate. No achievements, account data, submissions, execution profile,
   movie manifest, digest or TOPM recording. Detach never upgrades a run.
   Require a clean eligible native restart. A caller supplies the media,
   settings and build digests for bench placement. Before live placement,
   verify constituent media, firmware, executable, plugin, storage and
   mapping identity and retain those facts with both origins in a separate
   diagnostic log. A driver name alone proves no match.

## Parked command amendment

2026-12-29. Extend §5 at the same parked cut. A mounted cassette accepts
status, play, stop and rewind without spending a field credit. For the
0.289 ZX81 16K configuration, `crates/top-mame-seat/src/boot.lua` can also
inspect an anonymous CPU RAM allocation by its registered item name after
checking the configured map, allocation geometry and installed extent.
This grants no arbitrary item access, bus reads or checkpoint support.
See [the MCP contract](../tools/mcp.md#mame-references) for source evidence.
Stock-machine qualification remains **UNVERIFIED**.

## Dynamic raster amendment

2026-12-28, #4990. Extend §4 to drivers that reprogram the display during
execution. Each FIELD reply in `crates/top-mame-seat/src/boot.lua` reports
the completed credit, the raw screen counter, guest time, current period and
native snapshot dimensions. An empty target keeps the credit and audio
pending within the existing deadline and block limits. A valid black image
completes a credit normally.

In `crates/top-mame-seat/src/wire.rs`, require one credit and strictly
increasing guest time. The screen counter and nominal period describe the
display and can change independently of the elapsed interval. Keep checking
cumulative speaker continuity against actual guest time. The Workbench
placement clock stays fixed at preroll, while the core reports the current
mode. After a rate change, bench turns measure credits and no longer imply
equal elapsed guest time. Stock CGA POST remains **UNVERIFIED**.

## Consequences

The native scheduler and savestate identities are unchanged. IPC copies a
raster and variable audio per field. The serial budget, delay and bitmap
phase must be measured per profile. A missing comparison interval stays
pending while paused. The desktop must reject unsupported actions and
display failures even when the reference pane is hidden. Desktop integration
and media resolution are separate work.

## Alternatives considered

- A trusted in-process libretro core (A) provides a useful baseline but
  shares failure and address space with the host.
- A libretro worker (C) is the fallback for playback if B fails field,
  input or sound qualification. Its observations belong to another run.
- UI single-step and asynchronous file saves do not prove completion at a
  particular running cut. The bootstrap parks inside the callback instead.

## Acceptance tests

Exercise the real Workbench law with media-free child peers, including
mirrored controls, release, unequal rates, admission refusal and failure.
Check every core method, empty and multiple sound blocks, raw and clipped
samples, reset and load boundaries, malformed lengths, stale replies,
deadline and crash isolation. Pass the ordinary integrity report through
`entry_list` and `refused_class` for all three claims.

On Linux, run the packaged bootstrap under Lua 5.4 with a synthetic
machine that drives the actual callbacks. Exercise diagnostics on stdout,
signed register bits, floating-point refusal, ambiguous maps, nil and
failed saves, soft reset, restore and machine recreation. The standalone
interpreter is a test dependency only.

## Unverified and open questions

**UNVERIFIED** on stock MAME. Before desktop use, qualify a pinned build
and driver with 10,000 numbered raster credits, repeats, input flashes,
coin impulses and audio pulses. Compare a software-rendered control,
test long pauses, disconnects, reset notification, channel order, sample
continuity and state suffixes. Check that reads leave the control run
unchanged. Report latency percentiles and the SDL driver. Withhold failing
profiles. Windows pipe behavior, distribution review and live UI integration
remain open.
