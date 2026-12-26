<!-- SPDX-License-Identifier: MPL-2.0 -->
# Sega System 32 and Multi 32 implementation plan

- Date: 2026-12-26
- Cabinet family: `arcade`, driver `system32`
- Board hardware: `crates/top-arcade-system32`
- Input: [hardware research](README.md), especially §§2–9
- Unknown range: U-5720..U-5759 in [RANGES.md](../../unknowns/RANGES.md)
- Status: proposal against `88e33b612`. Coordinate shared CPU and MultiPCM work
  with Model 1 after both research changes merge. No implementation in this change.

## 1. Decisions

| # | Decision | Reason |
|---|---|---|
| D1 | Use one Arcade driver and explicit hardware profiles. | [ADR-0075](../../adr/0075-arcade-family.md) gives Arcade one identity. The two dual-screen configurations have different buses. |
| D2 | Build the exact hardware model first. Keep it executable and observable. | All later Play or Fast optimizations need a reference for the same mechanism. |
| D3 | Share the V60 family core and MultiPCM with Model 1. | The packages, clocks, sample wiring and number of instances can vary independently (§1). |
| D4 | Schedule on the board oscillator with saved rational phases. | Neither the frame boundary nor the PCM rate gives an integral CPU budget on every board. |
| D5 | Declare immutable regions and per-revision wiring, with separate mutable EEPROM per board. | A clone may change cabinet wiring and retain most media (§§4, 9). |
| D6 | Admit each hardware profile only with the devices it needs. | Missing ROMs, an unsupported peripheral and an unverified result require different diagnostics. |

D1 and D2 follow project policy. D3–D6 are design proposals. Section numbers for
hardware refer to the [research note](README.md). Follow [CONTRIBUTING.md](../../../CONTRIBUTING.md)
and [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md). Before each implementation,
move its contract, numbered quirks, unknowns, confidence levels and pinned
source lines into the relevant module header. Tag reference-only expectations
`single-source`. Keep test programs original and synthetic.

### Model first, fast second

Apply the [fast-path policy](https://github.com/Tower-of-Power/topemu/pull/4575)
to V60/V70, Z80, YM3438, both PCM types, video fetches, sprite buffers,
mixer, I/O and protection hardware. Exact steps the devices at their observable
boundaries. It stays runnable with every fast path disabled. An unresolved
measurement stays in the ledger. Matching a nominal rate alone cannot validate
cycle timing.

Only after the exact mechanism passes its tests may a separate change derive
an optimization. Document the replaced model, its guard, fallback, class and
observable limits. For example, batch a line only while no scheduled write,
fetch, interrupt or observation can split it. Fall back before the first
uncertain edge. Never key a path by title, supply a result from a profile,
skip protection, slow a clock or reduce the CPU budget. Differential tests
must use identical initial state and inputs, force guard failures, interrupt
batches and compare event times, pixels, audio and state against Exact.

Proved paths must replay across the switch in either direction. Accepted paths
require a recorded decision and named comparison granularity. State any
approximation explicitly. Bind result-affecting execution options and data to
identity. Leave any new shared Fast profile to its own ADR. An unsupported
mechanism stays unsupported. Record any proposed workaround under
[HACKS.md](../../process/HACKS.md) before use.

## 2. Crate map

| Location | Layer | Responsibility |
|---|---|---|
| `crates/top-v60` | shared chip, M1 then M3 | V60 µPD70616 and Model 1 µPD70615, V70 µPD70632 variant before Multi 32 |
| `crates/top-z80` | existing chip, M1 | Sound CPU, reset, memory and I/O cycles, interrupt acknowledge |
| `crates/top-opn2` | existing chip, M1 | YM3438 slot engine, timers, pins and IRQ |
| `crates/top-audio` | existing audio, M1 | RF5C68 building block, deterministic stereo conversion to 48 kHz |
| `crates/top-multipcm` | shared chip, M3 here | 315-5560 voice engine and sample bus, independent of host CPU |
| `crates/top-arcade-system32` | family, M1–M3 | Boards, buses, scheduler, IRQs, I/O, protection interfaces, video, audio routing and state |
| `crates/top-arcade` | existing family | Stable board ID, reviewed ROM declarations, cabinet, video and persistent media contracts |
| `crates/top-machine-arcade/src/drivers/system32.rs` | machine | Join regions to board, map cabinet controls and outputs, own kernel and state adapters |
| `crates/top-host-api/src/debug/family/arcade.rs` | host | Arcade inspection through the family extension |

The machine depends on both family crates. Neither family depends on the other.
Pass typed immutable slices and hardware settings down to the board. Give chips
only foundation and library dependencies. Place bus decoding and chip composition
in the family. Keep archive I/O in the host and the kernel outside the board.
Add layer metadata and lockfile entries with the future crates.

### 2.1. Shared chip handoff

1. **CPU.** Provide a restartable little-endian bus interface with explicit
   instruction, operand, I/O and interrupt acknowledge cycles, byte enables,
   waits, reset and IRQ inputs. Keep the 32-bit architectural PC separate from
   the external address width. Test unaligned operations across bus words and
   the top-of-space wrap, independent operand modes, register side effects,
   flags, exception frames, interrupt return and resumption after a wait.
   Carry widths, package and processor identity in configuration. Exercise V60
   on 16-bit cycles and V70 on 32-bit cycles. Only the Multi 32 board trims
   a V70 address to 24 bits. No Sega address constants in the chip.
2. **Z80.** Reuse the acknowledge cycle in [engine.rs:345–352](../../../crates/top-z80/src/engine.rs#L345-L352)
   and the IM 2 contract at lines 16–32. Return the winning sound vector on
   that cycle. Verify a stalled read and interrupt recovery during a bank switch.
3. **FM.** No new CMOS flag. [Config::YM3438](../../../crates/top-opn2/src/lib.rs#L497-L537)
   already selects the required profile. The [advance API](../../../crates/top-opn2/src/lib.rs#L635-L664)
   takes MD reference ticks. In a board adapter accumulate FM clocks and issue
   one `SLOT_TICKS` interval per six completed clocks. Keep the sub-slot
   remainder in exactly one place. Stop at bus accesses and every IRQ edge.
   Compare split and unsplit advances and preserve existing MD timing and state.
4. **RAM PCM.** Use [Rf5c68](../../../crates/top-audio/src/rf5c68.rs#L82-L163)
   with board-owned wave RAM. Exercise the board's read path separately from
   Marty. Check marker re-fetch, double marker, channel disable, saturation
   and playback reads against §9 before selecting any silicon-specific changes.
5. **MultiPCM.** Accept host byte strobes, chip clocks and an external byte
   reader. Fetch descriptors and samples through that reader. Leave page
   registers on the board. Supply stereo samples and per-voice inspection.
   Test two independent instances on disjoint buses for Model 1 and one on
   Multi 32. Save the selected voice/register, all 28 voices, descriptor
   latches, loop fractions, previous samples, envelope, key, ramp, LFO and
   divider phases. Keep the chip free of Z80 and 68000 dependencies.

### 2.2. Machine identity and time

Follow [ADR-0075 §2](../../adr/0075-arcade-family.md). Append a free
`BoardId::System32` at integration, register games in `drivers/mod.rs` and
dispatch once per interval in `ArcadeMachine`. Keep `ARCD`, `ARC0` at
`[0,0,0,0]` and `DomainId::Arcade`. Use a 32,215,900 Hz grid on System 32
and 40 MHz on Multi 32. Carry exact phase for every other oscillator,
15,720 nominal lines/s, timer and output stream. Resolve sub-tick edges by
rational order. Test each simultaneous edge separately under U-5721. As a
provisional ordering, retire due device events before sampling a CPU bus
access, then apply resulting pin changes. Save pending transfers at a cut.

Proposed tags and paths use `[unit, board, instance, 0]`, zero-based board
numbers, and only fitted hardware. Verify uniqueness before reserving them.

| Unit | Tag | Contents |
|---|---|---|
| 1 | `AS32` | Profile, clock fractions, work and shared RAM, IRQs, deadlines, bank latches and board bus state |
| 2 | `AS3V` | Beam, VRAM, sprite RAM, both surfaces and coverage, list progress, controls, palette, mixers and partial outputs |
| 3 | `AS3I` | Input snapshot, direction and output latches, counters, serial protocol and EEPROM, ADC and expansion state |
| 4 | `AS3A` | Board resampling, filter history, wave RAM and embedded RF5C68 state when fitted |
| 5 | Shared CPU tag | V60 or V70 including in-flight cycles |
| 6 | `Z80 ` | Sound CPU |
| 7 | `OPN2` | Instance 0 and, on System 32 only, 1 |
| 8 | Shared MultiPCM tag | Multi 32 only |
| 9 | `AS3X` | Optional link or protection bus, shared pair RAM once on board 0. Give separate chips their own higher paths |

Append board layouts and versions in `schemas/arcade.lock`. Coordinate chip
tags and versions in `schemas/shared.lock`. Refresh
`crates/top-systems/tests/standalone_ids/arcade.rs` for each fitted topology.
Bump the affected chunk version for layout changes and driver epoch for
behaviour changes. Bind board ID, epoch, clocks, resources, DIP selection,
wiring, processor and sound variants, topology and assembled digest. Keep
mutable battery contents out of the fingerprint. Rebuild derived caches only.
Reject a mismatched profile, region, tag, configuration or phase before mutation.

## 3. Milestone 1 — single-screen System 32

### 3.1. Catalogue and loader

**Documented** [source key](README.md#references), [D 4083–4103, 4891–4947,
5972, 5996–5998]. Start with `spidman`, then `spidmanu` for clone coin
wiring and `holo` for an erased tile region and vertical reflection.
Treat this reflection as cabinet presentation. Keep the internal raster intact.

1. Pin each member's source revision, length, CRC32 and SHA-1. Assemble
   `MainCpu`, `AudioCpu`, `Graphics` for tiles, a stable `Other` role for
   sprites, `Samples`, `NvramDefault` and separate auxiliary device roles.
   Follow [romset.rs:12–61](../../../crates/top-arcade/src/romset.rs#L12-L61)
   and [its lane rules](../../../crates/top-arcade/src/romset.rs#L358-L388).
   For byte and word lanes on a 64-bit bus use groups of one skipping seven
   or two skipping six with the lane in the offset. Use reloads preserving
   stride. Test the first and last byte at every repetition in §9.
2. Resolve dependencies before dependents with whole-chain lane overrides.
   Test merged, split and non-merged ZIP, 7z and loose directories including
   renamed members, clone selection with `arcade_set` and auxiliary lookup.
   Expect identical region digests. Preserve holes and undumped status.
   Check hashes even for bad dumps. Reject ambiguous, overlapping, truncated,
   out-of-bounds or missing required inputs with typed diagnostics.

### 3.2. Synthetic programs and checkpoints

1. A V60 reset stub at program offset 0FFFF0 enters RAM, walks all mirrors,
   writes opposite byte lanes and checks the I/O ID and EEPROM. Release Z80
   reset, exchange a sequence through shared RAM and strobe both controllers.
   Program vector 12 as in §2. Mask two pending sources, unmask together,
   accept one and clear only it. Verify the second survives. Sweep timer
   writes around expiry and count 60 frames over one oscillator second.
2. The Z80 program identifies pages with synthetic markers, including bank
   bit 6 from B0 data bit 2. Set IM 2, test each slot, simultaneous reply
   and clear, FM A overflow and FM B polling. Fill each wave page, play a
   synthetic impulse and compare per-source pins and 48,000 stereo frames
   over that second. No game audio fixtures.
3. Render a one-bit tile pattern, cross all page seams and test zero opacity,
   fractional zoom, row lookup, line windows, text edits, bitmap depths and
   both widths. Exercise manual and alternate-frame exchange, clip and jump,
   inline table skip, scale, shadow, both palette encodings, tied priority
   and all eight blend factors. Compare intermediate layer and final hashes.
4. Add an active rectangle per output frame through the Arcade adapter.
   [ScreenSpec](../../../crates/top-arcade/src/video.rs) is static at baseline.
   Keep the maximum surface and expose the current crop without stretching.
   Test all player, coin, service, test and DIP bits independently.

### 3.3. Exit criteria

- One Arcade library row per selected set, identical desktop and headless
  launch identity. Cold start, reset and EEPROM reload preserve save isolation.
- Restore between bus strobes, on a timer edge, during sprite exchange and
  mid-scanline. Require identical subsequent event, state, video and audio
  hashes with split scheduling and passive observers.
- Run each candidate on owner media where available. Record self-test,
  attract, credit, start and gameplay checkpoints and compare a pinned
  reference. Missing media means skipped and unverified. Keep hashes, board
  revision, DIP and calibration settings, initial EEPROM hash, scripted inputs,
  tick and first divergence. Keep media, captures and dumps out of Git and PRs.

## 4. Milestone 2 — controls, protection and direct pairs

1. Extend [cabinet input](../../../crates/top-arcade/src/cabinet.rs) beyond
   four digital players under [ADR-0065](../../adr/0065-controls-pointers-and-vibration.md).
   Timestamp relative deltas, absolute axes and switches in emulated time.
   Use [ADR-0070](../../adr/0070-save-media.md) for per-board EEPROM. Test
   an interrupted write, busy polling and factory initialization only once.
2. Use `radm` and `radr` for analog selection, gear and lamps, `alien3` for
   independent gun calibration and recoil, `sonicp` for three trackballs.
   Shift a synthetic 81 hex sample, change input halfway and verify the
   latched byte. Cross a 12-bit counter wrap and reset one player only.
3. Model V25 and FD1149 devices separately from the V60. Require their own
   specifications and tests, validated device media where applicable and
   accurate bus handshakes. Compare `arabfgt` and `ga2` independently.
   Exercise `sonic` stage transitions and `brival` and `darkedge` service
   and combat scenes. No title-triggered RAM writes or substitute replies.
4. Compose two complete boards for `f1en` with common deterministic link
   scheduling, distinct roles, saves and outputs. Exercise simultaneous
   writes and one-sided reset. Keep the 801000 interface separate from
   810000 pair RAM. Exclude unsupported remote links and DSP boards.

**Exit.** Repeat M1 replay and owner-media checks per fitted variant.
Restore mid-shift, between counter bytes, during device communication and
on a pair RAM access. Require matching seat inputs, both local timelines
and outputs. An unavailable device must produce a specific diagnostic.
Leave its gate open until the hardware path works.

## 5. Milestone 3 — Multi 32

1. Test V70 longwords across RAM and both even I/O lanes, 24-bit aliases,
   128 KiB work RAM and timer 0 against the 32 MHz source. Prove one main
   blank request per frame with both monitors enabled.
2. Extend the single-frame [sink](../../../crates/top-machine-arcade/src/drivers/mod.rs#L16-L24)
   with paired, timestamped output and explicit per-screen geometry. Retain
   the existing single-output path. Carry seat identity through presentation,
   input, audio and the debugger. Coordinate any shared contract change
   through an ADR before implementation.
3. Start with `titlef` for twin sticks and line windows, then `orunners`
   for ADC banking and two mono feeds, then `scross` for reversed steering,
   active-high wheelie and separate memory/I/O bank tests. Fill each sample
   page with distinct synthetic values. Switch while playing, test both
   sample widths, all valid voices, loop carry, retrigger and key-off.
4. Expose both CPUs through common debug capabilities. Put beam, sprite,
   layer, mixer, bank and cabinet views in the Arcade extension. Verify MCP
   side-effect-free inspection, including ADC, IRQ and EEPROM reads.

**Exit.** Compare A and B hashes independently and as a timestamped pair.
Send one sprite to each screen, change only B's palette, blank A and verify
B continues. Isolate a pulse on each seat. Restore between two bank writes
and across a paired swap. Require uninterrupted replay equivalence and M1
owner-media checkpoints on both sides for every admitted set. Re-run the
single-screen and direct-pair fixtures without changing their identities.

## 6. Review and merge

This research change is documentation only. Check architecture, the ledger
and whitespace. Require a read-only review of the evidence, device boundaries
and clean-room compliance. Resolve blockers and require the GitHub Actions
[merge gate](../../process/MERGE-GATE.md) on the merge with main. Later
changes supply focused tests for the exact devices before any optimization.
