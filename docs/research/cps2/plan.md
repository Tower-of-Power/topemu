<!-- SPDX-License-Identifier: MPL-2.0 -->
# Capcom CP System II (CPS-2) implementation plan

- Date: 2026-12-26
- Cabinet family: `arcade`, driver `cps2`
- Board: `crates/top-arcade-cps2`
- Input: [hardware research](README.md), especially §§2–7 and 9
- Unknown range: U-5640..U-5679 in [RANGES.md](../../unknowns/RANGES.md)
- Status: proposal against `88e33b612`. Coordinate the shared chips with the
  [Dash and Changer work](../cps1/plan.md#4-milestone-2--extended-boards)
  before implementation. This change reserves no crate, tag or board ID.

## 1. Decisions

| # | Decision | Reason |
|---|---|---|
| D1 | Add `BoardId::Cps2` with key `cps2` to Arcade. | [ADR-0075](../../adr/0075-arcade-family.md) gives the library one family and a closed driver dispatch. |
| D2 | Share chip implementations first. Compose them inside each board. | Dash and CPS-2 agree on the sound interface but differ in main bus, EEPROM and audio CPU wiring. |
| D3 | Deliver AT&T WE DSP16A LLE with original QSound firmware as the M1 exact model. | The device program determines command latency and output. Both reference models require device data (§7). |
| D4 | Use a 240 MHz rational grid in `DomainId::Arcade` and jump to the next event. | All nominal oscillator edges and 48 kHz output land on integer ticks. |
| D5 | Classify media, supported hardware and verified play separately. | A valid inventory can need an unsupported execution profile or peripheral. |
| D6 | Extract only pure video calculations from CPS-1. | The two boards have different OBJ memory, priority, blanking and interrupt behaviour. |

D1 follows the ADR. D3 follows the [model-first policy](https://github.com/Tower-of-Power/topemu/pull/4575)
in `docs/VISION.md` and `docs/process/FAST-PATHS.md`. D2 and D4–D6 are proposals.
Each implementation change starts with the relevant contract, numbered
quirks, unknowns and pinned
`file:line` evidence in its `//!` header under the [clean-room policy](../../process/CLEAN-ROOM.md).
Mark comparison-only tests `single-source`. Keep provisional timings visible in
traces. Register any workaround under [HACKS.md](../../process/HACKS.md).

## 2. Crate map

| Location | Layer | Responsibility |
|---|---|---|
| `top-m68000`, `top-z80` | chip, existing | CPU cycles, continuation state, IRQ acknowledge and bus strobes |
| [top-i8251](../../../crates/top-i8251/src/lib.rs#L10-L46) | chip, existing | Evaluate asynchronous mode against the µPD71051C before the link follow-up. |
| `top-arcade` | family, existing | Board ID, registry types, region operations, screen, cabinet and NVRAM declarations |
| `top-arcade-cps1` | family, existing | First consumer of shared video calculations, later Dash consumer of the audio chips |
| `crates/top-dsp16` | chip, M1 | WE DSP16A execution, internal RAM, interrupts, parallel and serial pins |
| `crates/top-qsound` | chip, M1 | DL-1425 external logic, staged commands, ready, sample bus and stereo capture |
| `crates/top-eeprom-93c46` | chip, M1 | Microwire pins, ×8 and ×16 organisations, write latch and busy deadline |
| `crates/top-cps-video` | library, M1 | Pure tile addressing, planar pen lookup, palette fields and page selection |
| `crates/top-arcade-cps2` | family, M1 | Board profiles, buses, scheduling, video, audio chip composition, inputs and memory |
| `crates/top-machine-arcade/src/drivers/cps2.rs` | machine, M1 | Selected recipe, board construction, input and output adapters, kernel integration |
| `top-content`, `top-runtime` | host, M2 | Whole-set detection, firmware search, launch, save media and cabinet bindings |
| `crates/top-host-api/src/debug/family/arcade.rs` | host, M3 | Board-specific inspection and commands |

Follow [CONTRIBUTING.md](../../../CONTRIBUTING.md). The machine depends on
`top-arcade` and `top-arcade-cps2`. Neither family depends on another family.
Keep `top-core`, catalogue types and archive paths out of the board. Pass
typed immutable slices and validated configuration. The board wires concrete
chips together. No chip depends on another chip. The video library takes
values and slices, owns no clock, device or bus, and knows no family type.
Use the workspace metadata layers and declare only permitted edges.

### 2.1. Shared work first

1. **DSP16A.** Specify the instruction and data paths before coding from
   [T and Q](README.md#references). Cover arithmetic flags, rounding,
   accumulator limits, multiply pipeline, address updates, loops, interrupt
   entry/return, latent PIO reads and serial clock edges. Use independently
   authored short programs with explicit register and pin expectations.
   Require 2,048 data words and simultaneous internal program and external
   sample access. Do not equate elapsed machine cycles with retired instructions.
2. **QSound.** Define the interface in terms of address, data, pin transitions
   and elapsed cycles. Wire `top-dsp16` to `top-qsound` in the family. Test the
   glue independently with scripted pin events. Supply the program to the
   DSP and samples to the external bus. Keep firmware out of state. Compare
   reset, command acceptance, stereo cadence and subsequent reads on both
   boards. Give Dash its own reset and interrupt profile (U-5620).
3. **EEPROM.** The existing [Microwire model](../../../crates/top-cart/src/microwire.rs#L10-L77)
   documents ×16 cartridge assumptions. Share a pin-level chip for both
   organisations with explicit address width and timing. Leave Jaguar strobes
   and its existing state contract intact. Test both modes with the same
   bitstream harness and independent expected word/byte layouts.
4. **Video.** Start with [CPS-1 video](../../../crates/top-arcade-cps1/src/video.rs#L77-L107).
   Freeze existing CPU-visible behaviour and frame hashes on synthetic scenes
   before moving pure calculations. Rerun the same tests after extraction.
   Keep the CPS-1 PAL, group masks, 256-record latch and backdrop in CPS-1.
   CPS-2 supplies its own fetch ordering, raster logic and compositor. No
   `contains` edge and no CPS-1 state migration for a pure refactor.

## 3. Milestone 1 — exact DSP16A model and synthetic cabinet

### 3.1. Catalogue and loader

At baseline [driver.rs](../../../crates/top-arcade/src/driver.rs#L7-L98)
has only `TestBoard = 1`. Append the next free stable value at integration.
Register `GameDef` entries and one auxiliary `qsound` device in
[drivers/mod.rs](../../../crates/top-machine-arcade/src/drivers/mod.rs).
Use `RomSetDef::device_sets` for that dependency. The game sample region and
the device program have different identities. Choose a free `RegionId::Other`
slot for the latter and use it consistently on Dash and CPS-2.

1. Exercise §9 with synthetic `Word16Swap`, `Raw`, `Continue`, `Fill` and
   `Group` loads. Retain the full raw 0x6000-byte device member for validation
   and identity. Decode only the leading 0x2000 bytes in the DSP adapter.
   [romset.rs](../../../crates/top-arcade/src/romset.rs#L285-L350) derives
   length from the highest cursor. Declaring a short member would reject
   valid media. Test a changed trailing byte and truncated member.
2. Verify clone replacement including the continuation, shared auxiliary
   resolution once, erased gaps and first/last bytes of every lane. Reject
   cycles, bounds errors, wrong hashes and missing required members. Check
   overlapping recipe spans during catalogue review, including mixed lane
   widths. Do not rely on scatter order to validate a declaration.
3. Keep `RegionId::Key` opaque. Test length and signature failures with
   synthetic data. Reject unsupported protected and modified profiles before
   CPU execution. A successful media audit alone enables no game.
4. The baseline [power-on API](../../../crates/top-machine-arcade/src/run.rs#L28-L56)
   receives a board ID, regions, DIP byte and retained media. Add a path
   carrying the resolved game/profile to construction and identity. Retain
   the existing test-board entry point. Reject a set/board mismatch before
   publishing the machine. Dispatch `ArcadeMachine::Cps2` once per interval.

### 3.2. Board, video and sound

1. **Synthetic programs.** Assemble original 68000 reset vectors, a RAM
   routine, interrupt handlers with separate counters and an end signature.
   Have a Z80 program switch between distinct bank sentinels, acknowledge
   INT and exchange a sequence number through shared A. Keep programs,
   generated planar patterns and signed sample ramps independent of all
   commercial media. A small project-authored DSP program exercises the
   parallel handshake and alternating serial words in CI.
2. **Clock grid.** Use 15 ticks per 68000 clock, 30 per Z80 clock or dot,
   4 per DSP input clock, 8 per DSP machine cycle and 1,248 × 8 = 9,984
   per stereo interval. A line is 15,360 ticks, a frame 4,024,320, Z80 INT
   960,000 and host audio 5,000. Assert that 13 lines and 20 nominal stereo
   intervals both take 199,680 ticks. Schedule
   to exclusive cuts, carrying residual phases. Never iterate over empty ticks.
3. **Ordering.** Provisionally complete due scanout and device edges, sample
   IRQ lines, then commit main and sound bus writes in that order. Preserve
   pending grants and waits across cuts. Trace elapsed and stalled cycles by
   target. Compare the [W] acknowledge delay separately from grant latency.
   Keep unmeasured extra delays at zero pending U-5640. Test line 261→0,
   the first visible dot, line 239→240, a delayed line-zero match, coincident
   level 6 and a non-destructive CPU-space peek.
4. **PPU.** Test both aliases, four planar bits, both Scroll 1 column halves,
   every 256-pixel band boundary, row wrap and the §5 page-hole example.
   Give both OBJ banks different markers. Swap before and after blank, write
   through each mirror and compare the displayed copy. Test both terminators,
   full list, high code bits, offset cancellation, group flips and nibble
   crossing. Enumerate 24 layer permutations, eight object priorities, equal
   thresholds, transparent front scrolls, enables and hidden OBJ collisions.
5. **Audio and I/O.** Poll ready before and after address acceptance, interrupt
   between staging bytes, switch sample banks on successive reads and exercise
   reset in flight. Compare left/right before gain and after deterministic
   resampling. Test every lane of 804040, meter edges, service, coin and P2
   action 6. Write-enable, write, busy poll, read, disable, erase and abort
   serial commands. Persist only the 128-byte array through `NvramKind::Eeprom93c46`.

### 3.3. Savestate identity

**Proposal** under [ADR-0075 §2](../../adr/0075-arcade-family.md#2-time-and-state).
Keep machine tag `ARCD`. Below, n abbreviates path `[n,0,0,0]`. Check proposed
tags against both locks before use. Existing CPU tags come from
[68000](../../../crates/top-m68000/src/engine.rs#L1808-L1809) and
[Z80](../../../crates/top-z80/src/state.rs#L751-L752).

| n | Tag | State |
|---|---|---|
| 0 | `ARC0` v1 | Existing board ID, tick and DIP byte |
| 1 | `AC2B` v1 | CPS-2 scheduler, waits, banks, RAM, input/output latches and mixer phase |
| 2 | `AC2V` v1 | Beam, pending IRQs, counters, registers, palette, GFX RAM, both OBJ banks, display copy and partial frame |
| 3, 4 | `M68K`, `Z80 ` | Existing shared CPU chunks including continuations |
| 5 | `DS16` v1 | DSP registers, RAM, pipeline, loops and serial/parallel execution state |
| 6 | `QSND` v1 | Staged and submitted commands, ready, sample address pipeline, partial serial words and last pair |
| 7 | `E93C` v1 | EEPROM array, write enable, pins, shift state and busy time |

Replace the test-only enumeration in [state.rs](../../../crates/top-machine-arcade/src/state.rs#L80-L105)
with active-driver visitation. Keep the synthetic machine's `ARCT` layout and
existing witness unchanged. Include each memory block once. Rebuild derived
graphics caches. Bind profile, epoch, board clock, resource table, cabinet
configuration and assembled digest including firmware to identity. Mutable
EEPROM contents and archive paths stay outside the fingerprint.

Append board layouts to `schemas/arcade.lock` and new shared chips to
`schemas/shared.lock`. Increase changed chunk versions and the affected
behaviour epoch as appropriate. Extend [arcade.rs](../../../crates/top-systems/tests/standalone_ids/arcade.rs)
with directory, fingerprint and file witnesses. Refuse wrong profile, media,
device, epoch or active instance paths before applying any state.

### 3.4. Exit criteria

- Boot the synthetic set without external files. Assert both CPU signatures,
  shared bytes, clock counts, raster edges, frame and stereo hashes.
- Separately, on a machine with owner-supplied `qsound.zip`, run the verified
  original device program (§9) on `top-dsp16` wired to `top-qsound`. Use a
  synthetic host and sample ramp. Require startup, ready transitions, command
  service, bank latency, serial cadence and stereo output to match the pinned
  LLE reference at named checkpoints. CI without firmware reports a skip.
  The synthetic DSP program alone cannot close this M1 requirement.
- Restore between command bytes, mid-wait, mid-serial word, mid-EEPROM write,
  around OBJ capture and during a visible line. Compare subsequent events,
  pixels, samples and final state against an uninterrupted run and varied cuts.
- Maintain CPS-1 and test-board witnesses. Exercise the shared sound pins with
  both board wirings. Publish no commercial compatibility rating at M1.

### 3.5. Conditions for later optimisation

Keep Exact on LLE. Only after M1 may a native QSound fast path be derived
from the working model. Document the replaced code, guard and classification.
For example, reject a proposed batch if a host write, interrupt, observer
or stop can intervene. Fall back to the exact model before consuming an event
outside the guard. Make it switchable and never key it by title. Compare
guard hits, misses and transitions with identical initial state, commands,
poll times, serial output and final state. Measure cost without reducing
guest clock time. Proved paths keep states and movies interchangeable.
Bind result-changing profiles and data into identity and disclose differences.

If original firmware is absent, fail the device check. Any later replacement
firmware must be separately selected and follow the machine-altering identity
and integrity rules in [HACKS.md](../../process/HACKS.md#what-is-not-a-hack).
Register any workaround for an unmodelled mechanism there. Neither is an
M1 substitute.

## 4. Milestone 2 — cabinet profiles and owner media

**Documented set assignments** from [D and V](README.md#references).
The order and coverage are proposed. All commercial runs remain **UNVERIFIED**.

| Stage | Exact sets | Exercise | Evidence |
|---|---|---|---|
| M2a | `ssf2`, `ssf2u` | Parent/clone, six buttons, raster stages and raw samples | D 8632–8666, 8704–8738, 12571–12573, V 310–313 |
| M2a | `ssf2t`, `sfa` | Fourteen banks, swapped samples, graphics fill and mirrored registers | D 1348–1349, 7115–7140, 9248–9282, 12606, 12668 |
| M2b | `sfa2`, `sfa3`, `vsav` | Distinct revisions, priority and screen flip | D 12716, 12760, 12801 |
| M2b | `xmvsf`, `mvsc` | Block overlap and offset override | D 940–944, 12741, 12790 |
| M2b | `avsp`, `ddsom` | Three players with three actions and four with four respectively | D 12614, 12703 |
| M2b | `19xx`, `progear` | Rot270 with two actions and upright byte-lane SIMMs respectively | D 6488–6515, 12694, 12856 |
| M2c | `ecofghtr`, `pzloop2`, `jyangoku`, `choko` | Both rotary selectors and both one-player panels | D 12588, 12813, 12838–12842 |
| Follow-up | `ssf2tb`, `mvscjsing` | Link adapter and single PCB, gated separately | D 12581, 12796 |

1. Use the existing Arcade whole-set host path, firmware roots and
   `FamilyRuntime::prepare`. Test loose, ZIP and 7z libraries in merged,
   split and non-merged form. Verify identical region digest and state
   compatibility for each packaging, one row per selected set and separate
   EEPROM namespaces for clones. Negative cases include missing device,
   invalid member, wrong parent and unsupported profile.
2. Map [CabinetInput](../../../crates/top-arcade/src/cabinet.rs#L5-L58)
   from logical active-high controls. Add explicit timestamped dial and volume
   inputs through the Arcade adapter before admitting those controls. Preserve
   digital bindings and deterministic replay. Development switches and link
   hardware remain separate options. Emit unrotated pixels with orientation
   metadata. Verify rotated display and input independently.
3. On owner media, check device startup and compare command-ready timelines,
   sample addresses and pre-volume stereo hashes with stock LLE. Exercise
   Dash and CPS-2 independently. Record stalls, output drift and cost before
   considering HLE. No hard-coded tune, DSP table or game command stream.
4. **Exit.** For each admitted profile require a successful audit, service
   checks for inputs, audio and EEPROM, attract, start, gameplay checkpoint
   and restore. Report missing media as skipped and unavailable capabilities
   as unsupported. Keep unverified sets out of the playable list. A synthetic
   pass cannot substitute for any of these results.

## 5. Milestone 3 — debugger and verification

- Expose CPU stepping, breakpoints, watchpoints and bank-aware traces through
  common capabilities. Put beam, register, layer, OBJ, EEPROM pin and QSound
  inspection in the Arcade family extension under [CONTRIBUTING.md](../../../CONTRIBUTING.md#family-debugger-extensions).
  Keep debugging side-effect free. No key contents in diagnostics.
- Drive the same synthetic session headlessly through MCP with inspection on
  and off. Compare bus grants, IRQ edges, raster splits, OBJ capture, DSP
  handshake and stereo timestamps. Re-run failed cases from a nearby state.
- Compare admitted profiles with pinned references and hardware when available.
  Record revisions, set and region hashes, cabinet setup, initial EEPROM hash,
  input timeline, checkpoint ticks, first divergence and confidence. Keep raw
  media and captures outside the repository.
- **Exit.** Require identical replay hashes with and without inspection,
  reproducible first-divergence reports, explicit ledger links for differences
  and a per-profile result matrix. Gate link support separately on deterministic
  multi-cabinet scheduling and restoration (U-5671).

## 6. Review and merge

This research change is documentation only. Check architecture, ledger metadata
and whitespace. Require a read-only review of evidence, assumptions, clean-room
compliance and integration. Resolve blockers and require the GitHub Actions
[merge gate](../../process/MERGE-GATE.md) on the current merge with main.
Each later implementation change adds its own focused tests.
