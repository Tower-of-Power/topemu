<!-- SPDX-License-Identifier: MPL-2.0 -->
# Saturn bus costs and hand-over (R-04)

For BRD-05 and SH-07, use the device charges below, keep outstanding writes
separate and count a high work RAM fill as **one burst**. For BRD-04 and
SCU-07, distinguish waiting for a grant from occupying a bus and from waiting
for the end interrupt. These intervals can overlap.

[Plan D1](plan.md#decisions) selects Mednafen where the manuals leave gaps.
All numerical model costs below are **single-source** estimates from the
named implementation, including totals derived from them. **Official** refers
to the cited manual rule. **Unknown** marks what still needs measurement.
T1–T3 describe TopEmu at the [revision below](#sources). No console timing
is claimed.

## Processor access costs

[U-4804](../../unknowns/U-4804-saturn-bus-access-times.md) concerns elapsed
time on the board. The table gives **system clocks added to the memory
timeline** for one aligned master SH-2 access with the bus available, no
pending write and no refresh. Exclude instruction execution, arbitration and
the turnaround below. Zero means no extra charge in the model. In each
triple the widths are **8 / 16 / 32 bits**. The tail is time still busy
*after* the write returns. A dash means no separate tail.

| Bus and target | Read | Write | Write tail | 16-byte fill | Evidence |
|---|---:|---:|---:|---:|---|
| CPU · boot ROM, internal backup RAM | 8 / 8 / 16 | 8 / 8 / 16 | — | 64 | M1 |
| CPU · SMPC | 0 / 0 / 0 | 0 / 0 / 0 | — | 0 | M1, disputed F1 |
| CPU · low work RAM, including its upper gap | 7 / 7 / 14 | 7 / 7 / 14 | — | 56 | M1 |
| CPU · MINIT, SINIT | 8 / 8 / 16 | 8 / 8 / 16 | — | 64 | M1 |
| CPU · remaining unmapped space below MINIT | 4 / 4 / 8 | 4 / 4 / 8 | — | 32 | M1 |
| CPU · high work RAM (SDRAM) | 7 / 7 / 7 | 2 / 2 / 2 | 2 / 2 / 2 | **7** | M2 |
| A · CS0, CS1 (cartridge) | R / R / R | W / W / L | — | 4R | M3 |
| A · dummy | 0 / 0 / 0 | 0 / 0 / 0 | — | 0 | M3, unknown on board |
| A · CS2 (CD block) | 16 / 16 / 16 | 8 / 8 / 16 | — | 64 | M3 |
| B · sound RAM, SCSP registers | 48 / 48 / 48 | 2 / 2 / 2 | 17 / 17 / 30 | 192 | M4 |
| B · VDP1 VRAM, frame buffer | 28 / 28 / 28 | 2 / 2 / 2 | 9 / 9 / 10 | 112 | M4 |
| B · VDP1 registers | 28 / 28 / 28 | 2 / 2 / 2 | 9 / 9 / 9 | 112 | M4 |
| B · gap at `05D80000–05DFFFFF` | 0 / 0 / 0 | 2 / 2 / 2 | — | 0 | M4, unknown on board |
| B · VDP2 VRAM, colour RAM, registers | 40 / 40 / 40 | 2 / 2 / 2 | 3 / 3 / 4 | 160 | M4 |
| SCU registers | 8 / 8 / 8 | 4 / 4 / 4 | — | 32 | M5 |
| SCU · outside the A, B and register windows | 7 / 7 / 7 | 4 / 4 / 4 | — | 28 | M5 |

The rows describe charges even for ignored or prohibited operations. A ROM
store changes no data. Sega requires word writes to VDP1 registers and
cache-through access to SCU registers. It prohibits reads and writes to
unused SCU addresses (S2 p. 4, items 3, 5–6). Fill totals
for I/O illustrate the cost of the reads a miss would issue. They do not
make speculative reads safe. See [the map](README.md#2-memory-map-sh-2-view-27-address-bits-big-endian)
and T1 for decode. T1 treats the B-bus gap as an ordinary SCU gap
(7 read, 4 write), whereas M4 charges only the B-bus write issue time
and honours any outstanding B-bus tail.

- **Widths.** On the narrow CPU side a long word takes two accesses, high
  half first (M1). For A and B, even a byte read requests a long word.
  Stores preserve width (**official**, S2 p. 9, item 32). On the 16-bit
  path that means two reads and one or two writes. The CD register path
  can reuse the first value for the second half and still charge both (M3).
- **Buffered writes.** Wait for any unexpired tail on the same resource
  before charging the next access. All B devices share one tail. SDRAM has
  a separate one, per processor in M2 and board-wide in T1. A long VDP1
  VRAM store followed immediately by a sound RAM read takes 2 + 10 + 48
  clocks. Ten clocks elsewhere hide the entire tail (M2, M4). Actual VDP2
  VRAM availability also depends on the bank schedule. Sega says a read
  waits for an eligible slot and up to two long writes can proceed without
  waiting (**official**, S5). A single fixed tail only approximates this.
- **Line fill.** Fetch the long word after the miss first and wrap inside
  the line so the requested word comes last. For offset 8 the order is
  12, 0, 4, 8 (**official**, H1, S2 p. 4). M2 charges the first SDRAM read
  and no further bus time for the three continuations. Other rows pay four
  long reads. T1 passes the beat number but charges all four independently,
  giving **28** for SDRAM. Four separate uncached reads also cost 28 before
  contention. Hitachi documents the SDRAM burst. Its seven-clock cost
  is an estimate. On every target, keep the grant through the fourth
  read even when each read incurs a separate charge (H2 p. 202).
- **Turnaround.** The SH7604 can insert 0–2 idle clocks after reads on a
  change of chip select or a write, crediting any idle gap. An immediate
  read-to-write transition needs at least one. Arbitration already supplies
  idle time (H2 pp. 200–201, **official**). M2 adds one on an immediate
  write after a read or a read changing SH-2 chip select, comparing with
  that processor's last access. T1 has no such charge.
- **Cross-check.** MiSTer in normal mode targets seven clocks for low RAM
  and eight for ROM, backup RAM **and SMPC** before wait adjustments (F1).
  Ymir's normal cache-through costs include two for a high RAM read, four
  for a low RAM long read, 40 for CS2 and 20 for VDP2. Its cache-enabled
  miss timing uses one access of the requested width (Y1). These models
  give no independent confirmation of the full table.

### A-bus settings and refresh

ASR0 at `25FE00B0` selects CS0 in the upper half and CS1 in the lower.
Number bits within that half. For the 16-bit path define **N** as 5 plus
the normal wait (7–4) plus bit 13 for a read or 14 for a write. Define
**B** as 2 plus the burst wait (11–8). **R** is two read halves and **L**
two write halves, each costing N then either N (burst length bits 3–2
zero) or B (burst enabled). **W** is one write N. At ASR0 zero this gives
R = 10, W = 5, L = 10. With just the four-address burst selected the
values become 7, 5, 7 (M3, T1).

The fields are **official** (S1 pp. 62–72, 162). The fixed bases and treating
every nonzero length alike are estimates. External wait sampling (bit 12),
8-bit mode (bit 0), burst boundaries and ASR1 at `25FE00B4` for CS2 and
dummy can change the hardware transaction. The estimates omit those effects.
Sega (S2 p. 5, items 9 and 11) withdraws preread and restricts setting changes to
an idle A-bus. Keep bits 31 and 15 clear in both registers. The four-clock
preread shortcut in M3 and [the cartridge model](cartridges.md#bus-width-and-waits)
is outside that specification.

For extended RAM, S4 §8 prints ASR0 = `23301FF0` and AREF = `13`. The
CS0 half yields R = 18, W = 8, L = 16. Use S1 for addresses. The bulletin's
addresses disagree with S1 and its prose about identical CS0 and CS1 settings
disagrees with its own table. Its approximate fourfold slowdown relative to
work RAM does not identify a width or RAM bank.

Keep the two refresh mechanisms separate.

- **A-bus** — AREF at `25FE00B8` selects 0–15 refresh waits in bits 3–0.
  Bit 4 enables refresh and powers up set under the final specification
  (S1 p. 72 as amended by S2 p. 10, item 33, **official**).
- **SDRAM** — The master's timer requests refresh on compare. Precharge
  all banks, insert one idle clock if TRP is set, issue refresh, then
  inhibit commands for the decoded TRAS duration (2, 3 or 4 clocks) plus two clocks (H3,
  **official**). Requests can wait for bus return (H2 pp. 204–206).
  Neither M1–M5 nor T1 adds a periodic refresh charge to CPU accesses.
  The actual collision penalty and phase remain **unknown**.

## CPU bus hand-over

[U-4803](../../unknowns/U-4803-saturn-cpu-bus-hand-over.md) asks for the gap
from the outgoing cycle's end to the incoming cycle's start. The SH-2s
share all external targets (S3 p. 1). The following chip rules are
**official** (H2 pp. 201–206).

1. The master normally owns the bus. At a simultaneous arbitration point,
   refresh precedes an external request, then the local DMAC, then the CPU.
   Finish the current cycle, including necessary precharge. Never split a
   cache fill, a 16-byte DMAC block, a TAS read/write pair or the pieces
   of a single wide access between owners.
2. Request and grant are sampled on falling edges. After sampling grant
   the slave starts on the next rise. On return the master can start on
   the rise after sampling release. Counting CKIO periods from the end of
   one two-clock access to the next start in Hitachi's direct connection
   example gives **two idle clocks each way** (fig. 7.48, p. 204). This
   example excludes the Saturn's selection between the slave and SCU.
3. Cache reads can continue during external ownership. Write-through
   stores need the bus. On-chip peripheral access can overlap unless the
   user break controller monitors external addresses. Neither CPU snoops
   the other's cache (S3 p. 5). A cache hit can therefore return stale data.

| Direction | Evidence for the board | Remaining unknown |
|---|---|---|
| Master ↔ slave | M6 adds time around slave accesses. F2 models request and grant separately. | Gap in each direction and how often the slave reacquires |
| Master ↔ SCU | F2 waits for master grant before CPU-bus DMA. M7 models a halt. | Trigger to grant and last transfer to master return |
| Slave ↔ SCU | F1 keeps an active requester until release. With both newly requesting, the slave wins. | Saturn tie winner, intervening master cycle and hold limit |

In Mednafen's instruction-cache path the slave pays one clock before a read,
or two if more than one clock has elapsed since its last recorded access,
then one after. A fill pays this once. A write pays one before, waits through
any outstanding SDRAM write and pays one after. The alternate stepping path
omits the surcharge (M6). These are per-access charges even without a change
of owner. Ymir advances the master then catches the slave up in slices with
a target of at most 32 clocks (Y2). Neither supplies a measured grant delay.

[ADR-0056 §4](../../adr/0056-saturn-family.md) and T2 currently add zero
handover clocks. Except for locked TAS, ties go to SCU DMA, then a retaining
DMAC, then master before slave, with each local DMAC before its CPU. This
differs from F1 for a fresh slave/SCU tie. Keep the distinction between that
scheduler choice and Hitachi's priority at the master's pins.

## SCU DMA duration and overlap

[U-4831](../../unknowns/U-4831-saturn-scu-dma-duration.md) covers the three
DMA levels. For **one direct, aligned transfer** of whole long words, take
the longer of source and destination time per four bytes. A B-bus destination
accepts two 16-bit writes (S1 pp. 43–45, **official**). The overlap and
numbers below are **single-source** (M3, M4, M7–M8). They exclude start,
other channels, descriptor fetches and interrupt delivery.

| Direction | System clocks per long word | CPU access during transfer |
|---|---|---|
| High RAM → B | VDP1 2, VDP2 2 plus slot waits, sound 26. Apply the SDRAM exception below. | CPU bus contested |
| B → high RAM | VDP1 memory 2, sound 26 | CPU bus contested |
| A → high RAM | CS0/1 2N or 2B, CS2 16 | CPU bus contested |
| A → B | Greater of the A read and B write above. CD to VDP1 costs 16, CD to sound 26. | Work RAM remains accessible |
| CPU bus → A, B → A, VDP2 → high RAM, low RAM either way | Prohibited by S2 p. 4, items 1, 2 and 4 | No supported duration |

- M3 charges **both** cartridge DMA halves at B when bursts are enabled,
  otherwise both at read N. T1 uses N then B for a burst. With zero waits
  and a four-address burst, that is 4 versus 7. Both charge 32 for a dummy
  long read, a fallback with **unknown** physical timing.
- M8 adds 0–4 clocks per VDP2 VRAM half written according to bank use,
  zero in internal vertical blank. M7 normally charges zero on the SDRAM
  side but charges six on every 31st high RAM source read. For 31 reads
  from a fresh counter to VDP1 memory this gives 30 × 2 + 6 = **66**
  clocks versus **62** in T3. The counter persists across transfers.
  There is no evidence identifying this adjustment as DRAM refresh.
- **Official** (S1 p. 2, S2 p. 5 items 8 and 12, S6 p. 15). Continuous
  CPU writes to A or B can defer A-to-B DMA start. Once it starts, software
  must avoid both buses. A waiting CPU access can prevent SDRAM refresh and
  hang the system. The work area on the CPU bus remains usable. The rule
  about CPU writes is specific to A-to-B start, separate from CPU bus ties.
- **Model limits.** M7 primes the source at start, overlaps reads and
  writes and drains remaining read time at the end. It schedules completion
  separately and has no fixed setup charge. It requests a halt of both CPUs
  for CPU-bus transfers and can force early completion on a conflicting
  A/B access. Ymir stalls both CPUs on active DMA, processes transfers
  until done or blocked and can delay the interrupt separately (Y2).
  Neither resolves cache-only progress during Saturn SCU DMA.
- T3 starts without a fixed delay, reserves the CPU bus or the A/B path
  for at least one clock per step and omits the two variable penalties
  above. Cache hits need no external grant. The SCU raises end in the
  final step before the board accounts for that step's duration. A DSP
  transfer has a separate minimum of two clocks per long word. Do not
  infer a hardware interrupt edge from either scheduling rule.

For hardware tests, record board revision, clock mode, cache state and bus
settings. Measure isolated accesses first, then alternate owners. Compare
cached counting loops with cache-through polling and vary DMA length across
31-word boundaries. Record request, grant, first and last bus strobes and
interrupt separately. Timer-only loop totals cannot distinguish a grant
delay from a slower destination.

## Sources

Manuals use printed pages unless marked PDF.

- H1–H3 — Hitachi, [SH7604 Hardware Manual, ADE-602-085C rev. 4](https://antime.kapsi.fi/sega/files/sh7604.pdf).
  H1 pp. 161, 164, 217–218 (fig. 8.4). H2 pp. 200–206. H3 pp. 142–143, 174–175.
- S1 — Sega, [SCU User's Manual, ST-097-R5](https://antime.kapsi.fi/sega/files/ST-097-R5-072694.pdf), pp. 2, 4–6, 43–45, 62–72, 162.
- S2 — Sega, [SCU Final Specifications: Precautions, ST-210](https://antime.kapsi.fi/sega/files/ST-210-110194.pdf), pp. 4–5, 9–10.
- S3 — Sega, [Dual CPU User's Guide, ST-202-R1](https://antime.kapsi.fi/sega/files/ST-202-R1-120994.pdf), pp. 1, 5.
- S4 — Sega, [Preliminary Technical Bulletin 47, Extended RAM Cartridge Manual v1.02](https://antime.kapsi.fi/sega/files/ST-TECH-47.pdf), PDF pp. 2–3, §§7–8.
- S5 — Sega of America, [Technical Bulletin SOA-6](https://antime.kapsi.fi/sega/files/Sattechs.pdf#page=145), PDF p. 145, VRAM access restrictions.
- S6 — Sega, [Saturn Overview Manual, ST-103-R1](https://antime.kapsi.fi/sega/files/ST-103-R1-040194.pdf), pp. 14–15.

[Mednafen 1.32.1](https://mednafen.github.io/releases/files/mednafen-1.32.1.tar.xz),
archive SHA-256 `de7eb94ab66212ae7758376524368a8ab208234b33796625ca630547dbc83832`,
relative to `src/ss/`

- M1 — `ss.cpp:187–319,340–349`, `sh7095.inc:2158–2191,2233–2265`.
- M2 — `sh7095.inc:2158–2164,2195–2304,2615–2647`.
- M3 — `scu.inc:1010–1134,1148–1200`.
- M4 — `scu.inc:818–1007,1206–1240`.
- M5 — `scu.inc:1243–1275`.
- M6 — `ss.cpp:723–748`, `sh7095.inc:2307–2373,3387–3403,3471–3496,3519–3525`, `sh7095s_rsu.inc:1–50`.
- M7 — `scu.inc:598–618,1285–1317,1380–1421,1445–1547,1549–1747,2095–2098,2184–2188`, `sh7095.h:52–60`, `sh7095_ops.inc:2018–2027`.
- M8 — `vdp2.cpp:234–290,757–772,862–875`, `scu.inc:915–947`.

[Ymir e12c8689a1fb8d85d679315abc815a6add9fd310](https://github.com/StrikerX3/Ymir/tree/e12c8689a1fb8d85d679315abc815a6add9fd310/libs/ymir-core),
relative to `libs/ymir-core/`

- Y1 — `src/ymir/sys/saturn.cpp:730–763`, `include/ymir/sys/bus.hpp:289–330`, `src/ymir/hw/sh2/sh2.cpp:968–999`.
- Y2 — `src/ymir/sys/saturn.cpp:526–569`, `include/ymir/hw/scu/scu.hpp:90–95`, `src/ymir/hw/scu/scu.cpp:676–712,1068–1086`.

[Saturn MiSTer 964714a0655ca10321c735da2dfb7d828d9966e0](https://github.com/MiSTer-devel/Saturn_MiSTer/tree/964714a0655ca10321c735da2dfb7d828d9966e0),
relative to `rtl/`

- F1 — `Saturn/Saturn.sv:628–651`, `Saturn/DCC.sv:51–125`.
- F2 — `SH/SH7604/BSC.sv:922–962`, `Saturn/SCU/SCU.sv:1536–1557,2496–2525`.

TopEmu `bf6da4c0972b541a8ea79e29fad41396896ea74d`, relative to `crates/`

- T1 — `top-saturn/src/map.rs:132–161`, `top-saturn/src/bus.rs:68–150,179–292`, `top-machine-saturn/src/processor.rs:663–697`, `top-machine-saturn/src/machine.rs:173–209`.
- T2 — `top-machine-saturn/src/machine.rs:74–91,173–209,220–237,431–483`.
- T3 — `top-scu/src/dma.rs:160–184,281–341`, `top-machine-saturn/src/devices.rs:52,315–350,595–606,622–632,676–733,828–831`.
