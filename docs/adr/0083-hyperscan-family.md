<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0083 — Mattel HyperScan standalone machine

- Status: Accepted
- Date: 2026-12-28
- Deciders: Architecture guardian under the owner's delegation, 2026-12-28
- Inputs: ADR-0003, ADR-0045, ADR-0063, ADR-0071, ADR-0076, [hardware dossier](../research/hyperscan/README.md), [plan](../research/hyperscan/plan.md)

## Context

The Mattel HyperScan K4386 pairs a Sunplus SPG290A SoC (carrying an S+core 7
fixed-MMU CPU, PPU layer compositor, NTSC/PAL TV encoder, 24-voice SPU with
FIFO and audio DMA, and an 8051-bridged CD servo/CDDSP/CD DMA unit) with
16 MiB of external SDRAM, a parallel program ROM, an optional 32 KiB internal
ROM, and a CD-ROM drive. None of the existing `DomainId` grids carries exact
integer periods for the SPG290A's 27/54/108/162 MHz video PLL clocks,
67.7376/33.8688 MHz audio PLL clocks, 1×/2×/4×/8× CD sectors, 44.1 kHz CD-DA
pairs, and 48 kHz canonical output pairs simultaneously. Assembling
`top-machine-hyperscan` through `top-systems` requires freezing the time
domain, video source tag, machine identity, chunk schemas, and memory-block
layout.

## Decision

1. **Composition.**
   - `top-score7` (`chip`, foundation `top-state`) owns S+core 7 execution,
     cache metadata, write buffer, restartable bus requests, and `SCR7` v1
     state serialization.
   - `top-spg290` (`chip`, foundation `top-state`, dep `top-ima-adpcm`) owns
     SPG290A clocks, MIU, interrupts, timers, watchdog, GPIO, PPU, TV, SPU, CD
     servo/CDDSP/DMA, and `SPG2` v1 state serialization.
   - `top-hyperscan` (`family`, foundation `top-state`, deps `top-disc`,
     `top-score7`, `top-spg290`) owns K4386 board decode, bus arbitration,
     48 kHz integer box stereo resampling, `CdDrive` optical mechanics, and
     `HSBD` / `HSCD` v1 state serialization.
   - `top-machine-hyperscan` (`machine`, deps `top-audio`, `top-core`,
     `top-disc`, `top-hyperscan`, `top-score7`, `top-spg290`, `sha2` plus
     foundation crates) implements the kernel `Composition`, `ResourceTable`,
     `Stateful` / `FileMachine`, dirty-tracked volatile `MemBlock`s, and
     canonical field/PCM publication. `top-systems` re-exports it as
     `top_systems::hyperscan`.
   - Zero chip-to-chip edges.

2. **Time.**
   - Append `DomainId::HyperScan = 29` in `crates/top-time/src/lib.rs` with
     `HyperScanTimebase` in `crates/top-time/src/hyperscan.rs` (timebase
     revision 1) and wire tags in `top-bus`, `top-host-api`, `top-state`, and
     `top-ui`. Existing domain tags and the legacy scalar `DomainId`
     descriptor remain unchanged.
   - Rate: `127,008,000,000` ticks/s (`TICKS_PER_SECOND`), exclusive horizon
     `u64::MAX - 127,008,000,000` (> 40,000 hours).
   - Every live tick is an exclusive cut. Advancing over `[start, target)`
     executes `target - start` grid ticks and closes clock, audio, and CD
     deadlines whose instant equals `target` (`now == deadline`) on the final
     tick of that interval; accordingly, over a 2× CD sector (`846,720,000`
     ticks after landing), a cut at `end - 1` has admitted 319 canonical 48 kHz
     pairs and no new sector, and advancing the single tick `end - 1 -> end`
     admits both the 320th pair and the 2× sector. Exact integer periods hold
     for 27/54/108/162 MHz (`4,704`/`2,352`/`1,176`/`784`), 67.7376/33.8688 MHz
     (`1,875`/`3,750`), 1×/2×/4×/8× CD sectors (`1,693,440,000` down to
     `211,680,000`), 44.1 kHz CD-DA (`2,880,000`), 48 kHz canonical stereo
     (`2,646,000`), NTSC field (`2,118,916,800`), and PAL field
     (`2,540,160,000`). Off-grid clocks (32,768 Hz slow oscillator and
     nonintegral PLL selections) carry exact fractional phase remainders in
     `SPG2`.
   - One Exact `ResourceTable` covers the single S+core 7 master.

3. **State.**
   - Machine tag `HSCN`, behaviour epoch `1`, all chunk versions `1`.
   - External 16 MiB SDRAM uses `PowerOn::page_byte` (ADR-0071 §2.2) across
     4,096 × 4 KiB dirty-tracked pages; internal chip RAMs live in dedicated
     volatile `MemBlock`s so `Scalars` stays bounded and zero pages compress
     away cleanly.
   - Launch identity binds `MACHINE_TAG`, wiring string, `BEHAVIOUR_EPOCH`,
     `HyperScanTimebase::REVISION`, `TICKS_PER_SECOND`, `ResourceTable`
     fingerprint, `PowerOn` profile/seed, and the media manifest (parallel ROM,
     optional internal ROM or zero-length sentinel, and each disc in `DiscSet`
     or a zero-length sentinel when empty). No ROM or disc bytes enter state
     files.

   | Path | Tag / Key | Owner | Contents |
   | --- | --- | --- | --- |
   | `[0, 0, 0, 0]` | `HSBD` | `schemas/hyperscan.lock` | Board cut (`now`), arbiter waits/grant/DMA queue/cursor, 48 kHz stereo resampler |
   | `[0, 0, 0, 0]` | mem key 1 | Shared memory format | 16 MiB external SDRAM (4,096 × 4 KiB pages, `PowerOn::page_byte`) |
   | `[1, 0, 0, 0]` | `SCR7` | `schemas/shared.lock` | S+core 7 registers, restartable bus phase, width, cache tags/LRU/locks, write buffer, atomic/sleep/NMI |
   | `[1, 0, 0, 0]` | mem keys 1, 2 | Shared memory format | S+core 7 4 KiB I-cache data RAM and 4 KiB D-cache data RAM |
   | `[2, 0, 0, 0]` | `SPG2` | `schemas/shared.lock` | SPG290A clocks, fractional phases, timers, watchdog, GPIO, IRQ, TV/PPU/buffer regs, SPU 24 voices/FIFO/DMA, CD servo/CDDSP/DMA regs |
   | `[2, 0, 0, 0]` | mem keys 1..=4 | Shared memory format | PPU internal RAM (12 KiB), PPU active frame scratch (6,656 B), CD 8051 DSP RAM (256 KiB), CD staged DMA frame (2,448 B) |
   | `[3, 0, 0, 0]` | `HSCD` | `schemas/hyperscan.lock` | Optical `CdDrive` lid, mechanical phase, speed, head cursor, sector timer, CD-DA cursor/timer/held pair |
   | `[3, 0, 0, 0]` | mem key 1 | Shared memory format | Active CD-DA sector buffer (2,352 B: 588 stereo pairs) |

4. **Outputs.**
   - Append `SourceId::Spg290 = 41` in `crates/top-bus/src/av.rs` with
     `PixelLayout::Rgb888` (ADR-0063 §6).
   - Publish one canonical `Field` per TV field carrying `Parity`
     (`Progressive`, `Even`, `Odd`), `VideoStandard` (`Ntsc`, `Pal`), and 240
     active lines of 320 or 640 RGB888 samples: RGB565/RGB555 top-bit
     replication widening, provisional integer BT.601 YCbCr 4:2:2 decoded from
     the TV reader's latched 32-bit pair (cut-invariant even mid-pair),
     provisional per-field fade `(c * (255 - fade)) / 255`, and driven black
     `[0, 0, 0]` on active-pixel SDRAM underflow.
   - Publish 48 kHz canonical stereo PCM (`PcmBatch`, rate `48,000` Hz) from
     the board's exact integer box resampler mixing SPU and CD-DA.

5. **Scope.**
   - This standalone M2 assembly (`HS12`) excludes serial controllers (HS14),
     IntelliCard RFID scanner (HS15), session/save-units (HS16), runtime,
     desktop and locale registration (HS18–19), family debugger views (HS21),
     and JPEG/MPEG-4 codecs (HS22).

## Consequences

- Existing families keep their time domains, video source encodings, and
  savestate identities unchanged.
- Arbitrary mid-scanline, mid-DMA, and mid-CPU-cycle cuts produce identical
  canonical fields, PCM streams, and memory contents across whole, split, and
  savestate-restored runs.
- Large internal chip RAMs stay out of `Scalars` and compress cleanly via
  `MemBlock` dirty-page tracking.
- Runtime execution speed at 108 MHz with a 16 MiB working set is
  **UNVERIFIED** (deferred to HS23).

## Alternatives considered

- Reusing `DomainId::Cdi` (`423.36 GHz`) fails because 81 MHz and 162 MHz PLL
  clocks do not divide `423.36 GHz` evenly (`423,360 / 162` is non-integral).
- Embedding 256 KiB of CD DSP RAM or 12 KiB of PPU tables directly in `SPG2`
  scalars would bloat every scalar copy and hash; placing them in volatile
  `MemBlock`s keeps `Scalars` compact and zero-page-compressed.

## Acceptance tests

- `crates/top-time/src/hyperscan.rs` verifies all nominal clock ratios, the
  2× sector / 320-pair worked identity, domain bounds, and horizon clamping.
- `crates/top-machine-hyperscan/src/tests.rs` verifies RGB565/RGB555/YCbCr/fade
  decoding, NTSC/PAL progressive and interlaced fields, the `plan.md` §3 worked
  2× sector / 320-pair cut check, mid-raster + live DMA + partial CPU cycle
  savestate round-trips, `PowerOn::page_byte` dirty-page tracking, atomic
  rejection of hostile/mismatched state files, and `MediaFault` prefix
  retention.
- `crates/top-systems/tests/standalone_ids/hyperscan.rs` pins `MACHINE_TAG`,
  chunk/version, `BEHAVIOUR_EPOCH`, `ResourceTable` fingerprint, and launch
  identity fingerprints.

## Unverified and open questions

**UNVERIFIED** on real HyperScan hardware and retail firmware/disc images.
Open questions Q1–Q10 in `docs/research/hyperscan/README.md` remain active,
including YCbCr component ordering, fade transfer curve (Q6), audio DAC
filtering (Q7), and optical mechanism timings (Q5). No HyperScan unknowns
ledger range is allocated yet.
