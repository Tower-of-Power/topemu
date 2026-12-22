---
system: ngcd
component: "CPU VRAM access slots on CD"
question: "Which slow and fast VRAM slots accept a CPU access on GRC and GRZ, and what happens to early reads or overlapping writes?"
impact: medium
filed_from: "Neo Geo LSPC spec (the LSPC spec (`crates/top-lspc/src/lib.rs`), crates/top-lspc/src/lib.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0730 — CPU VRAM access slots on CD

- **Question** — Which slow and fast VRAM slots accept a CPU access on GRC and GRZ, and what happens to early reads or overlapping writes?
- **Why it matters** — Timed SCB and fix updates can expose stale reads or dropped writes.
- **What the references say** — [SNK, Hardware pp. 7–8](https://www.neogeodev.org/NG.pdf#page=9) gives 12- and 16-cycle safe spacings (official). [Rendering logic](https://wiki.neogeodev.org/index.php?title=Rendering_logic&oldid=9273) sketches shared CPU slots (single-source (NeoGeo Development Wiki)). `ref: Geolith@b165a0df:src/geo_lspc.c:441-470` has immediate access and `ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:76-97` prefetches immediately (single-source each). An FPGA replica that cites the LSPC2-A2 schematic models a pending write and periodic CPU slots; see [the replica model](#lspc2-a2-replica-model). The actual CD phase and failure rules are unknown.
- **How it could be settled** — Sweep the address-to-read and data-to-data intervals independently through an active line and VBlank. Read back alternating marker words in both VRAM zones and capture the CPU strobe against sync on each ASIC. The [test design](#test-design) gives the full plan.
- **Current implementation choice** — Immediate Geolith word effects with no extra wait or dropped-write model inside the populated address range. See §1.1 (`crates/top-lspc/src/lib.rs`). [HACK-0024](../hacks/HACK-0024-ngcd-immediate-vram.md) gates every access inside SNK's spacing, and strict mode stops before it.

## LSPC2-A2 replica model

The MiSTer core's LSPC2-A2 replica names the chip cells it was transcribed
from. It describes the cartridge ASIC, not GRC or GRZ, and its files report no
console measurement. Confidence: single-source, inferred for CD. `ref:
NeoGeo_MiSTer@ffaab14c:rtl/video/lspc_regs.v:93-152`, `ref:
NeoGeo_MiSTer@ffaab14c:rtl/video/lspc2_a2.v:214-248`, `ref:
NeoGeo_MiSTer@ffaab14c:rtl/video/slow_cycle.v:89-92,172-199`, `ref:
NeoGeo_MiSTer@ffaab14c:rtl/video/fast_cycle.v:127-131,211-231`.

- Each zone has one CPU slot in a repeating access cycle of 16 master ticks,
  which is 8 68000 clocks. The wiki's
  [slot lists](https://wiki.neogeodev.org/index.php?title=Rendering_logic&oldid=9273)
  give the same period: four slow slots of 4 ticks, and ten fast slots that add
  up to 16. `ref: NeoGeo_MiSTer@ffaab14c:rtl/video/fast_cycle.v:357-371`.
- Every CPU slot refreshes a read buffer for its zone from the current working
  address. A CPU read returns the buffer of the zone selected by A15 of the last
  address the program wrote. A read before the next slot returns the old word.
- A data write fills one holding register and sets one pending flag. The
  selected zone's next slot stores the word, clears the flag and then applies
  the modulo.
- A second data write before that slot replaces the held word. One word is
  stored and the address advances once.
- An address write before that slot cancels the pending write and loads the new
  address.
- The CPU slot logic has no vertical blanking input.

These rules make SNK's 12 and 16 clocks a safe margin over an 8-clock slot
period. They are predictions for the test below, not a contract for the CD
boards.

## Test design

Status: queued in the
[hardware lab queue](HARDWARE-LAB-QUEUE.md#neo-geo-cd-ngcd). No Neo Geo CD
board is available to the project, so issue #268 stays open until a capture
exists.

**Boards.** Use at least one GRC board (front or top loader) and one GRZ board
(CDZ). Read the marking on the package, because the wiki's CDZ and GRZ pages
disagree about the CDZ part. Add a cartridge board with a discrete LSPC2-A2 as
a control for the replica model. Record the PCB and ASIC markings and the SHA-1
of the system ROM.

**Guest program.** Write a synthetic 68000 program loaded from a CD-R. Author
it for this test, without firmware or game code. Start each trial from a timer
interrupt at a known line, then keep interrupts masked and the board DMA idle
until the trial ends. Before a trial, fill the
target words with a background value using at least 32 clocks between port
accesses, and load both zones' read buffers with different known words. After a
trial, wait 32 clocks, then read back every target and its neighbours at that
same safe spacing.

Run each pair below with the second access at increasing intervals from the
first, from the shortest the 68000 can produce up to 24 clocks. `MOVE.W` pairs
reach 8 clocks start to start. A predecrement `MOVEM.W` to $3C0002 and $3C0000
reaches 4 clocks for data to address, and an ascending one to $3C0002 and
$3C0004 does the same for data to modulo. Register shifts and `NOP` between the
accesses lengthen the interval; the capture gives the real value.

The last column applies when no CPU slot falls between the two accesses. With a
slot between them, both columns agree.

| Case | Pair | Immediate service (current model) | Pending slot (replica model) |
|---|---|---|---|
| A | Address write, data read | New word at every interval | Old buffered word |
| B | Data write, data write | Both words stored, address advances twice | Second word at the first address, one advance |
| C | Data write, address write in the same zone | Word stored | Word lost |
| D | Data write, address write across A15 | Word stored | Word lost |
| E | Data write, data read | Word at the advanced address | Old buffered word |
| F | Data write, modulo write | Old modulo applied | New modulo applied |

Run every case with the first access in the slow zone and in the fast zone.
Use modulo 1, 0 and $FFFF in cases B, E and F. Modulo 0 in case B is a control:
both models leave the second word at the first address. Repeat every case:

1. at start delays covering 16 clocks in 2-clock steps, twice the predicted slot
   period, so that a different CD period shows;
2. on an active line, in horizontal blanking and in vertical blanking;
3. with sprites filling the line's active list, and with none;
4. at least 256 times per point, storing the count of each distinct outcome.

**Signals.** Capture A1–A23, D0–D15, AS, UDS, LDS, R/W and DTACK on the 68000,
the LSPC read and write strobes, the 24 MHz master and 68000 clocks, and
horizontal and vertical sync. The LSPC strobes may be internal to GRC and GRZ;
then use the 68000 bus edges. Slow VRAM is external on GRZ according to the
[wiki](https://wiki.neogeodev.org/index.php?title=NEO-GRZ&oldid=9372); there, and on any board where the pins are reachable, add its address,
data and write enable. Fast VRAM is inside the ASIC, so read-back is its only
evidence.

**What to read from the capture.**

- Slot phase: the master-clock offset from sync at which each zone's outcome
  changes, and whether it repeats every 8 clocks.
- Measurement points: which edge of the first strobe and which edge of the
  second predict the outcome. This also settles the CD part of
  [U-2438](U-2438-neogeo-vram-access-interval-measurement.md).
- Conflict rule: which of the two table columns each case follows. Record any
  third outcome, such as a mixed word or a write to the wrong address.
- Added waits: whether DTACK is ever delayed at these ports.
- Differences between zones, blanking, sprite load and ASIC.

**Self-measuring fallback.** Without an analyser, the program can store the
outcome counts per instruction sequence and start delay in backup RAM. This separates the two
columns and gives the shortest safe sequence. It cannot give the slot offset
from sync or the exact strobe edges.

**Record.** Board and ASIC markings, firmware hash, outcome counts per case and
the signal edge list. Then write the slot schedule and conflict rules into LSPC
§1.1 and implement them there. Retire HACK-0024 for each ASIC the capture
covers.
