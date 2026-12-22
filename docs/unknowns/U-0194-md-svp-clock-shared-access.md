---
system: md
component: "SVP clock / arbitration"
question: "What exact DSP:VCLK ratio and phase, region-change costs, PM latencies and ROM/DRAM arbitration does the board use?"
impact: low
impact_note: "retail not timing-sensitive; medium for cycle-accurate homebrew"
---
# U-0194 — SVP clock ratio, phase and shared-memory arbitration

- System: `md`
- Component: SVP clocking / cartridge bus
- Impact: **low** for retail (not timing-sensitive per N §4), **medium** for cycle-accurate homebrew
- Filed by: review R45 (opus-5.5), 2026-11-30, from the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) proposals
- Source keys: as in the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What exact ratio and phase relate the SVP DSP clock to cartridge VCLK on PAL and NTSC boards? What does each program-region transition cost? What is the latency of each PM access mode? How do DRAM refresh and arbitration between the DSP, the 68000/Z80 and VDP DMA work on the shared ROM and DRAM?

## Why it matters

The spec's MCLK × 3/7 nominal clock is an inference from one PAL measurement. The arbitration and refresh behaviour decides how DSP progress interleaves with host accesses, and the scheduler must model both.

## What the references say

- **HT** svpdev Timings (`hw-measured`) — 45.6 MHz at C12 on PAL, changing with VCLK. ROM MPYA takes 216 ns and IRAM about 43.75 ns. A data read through `((ri))` costs three slots with a repeated fetch.
- **HP** (`hw-measured` wiring) — the 68000 clock from B19 is inverted and delayed into the RC/PLL, probably to interleave ROM reads.
- **S p. 5** (`official`) — 40 ns typical clock cycle, 25 MHz maximum.
- **Models** — A charges 4/1 clocks (A board 149–153). M runs MCLK/7×3 (M board 382–386). P uses 850 slots per line. J runs 3 instructions per 68000 cycle. None models arbitration.

## How it could be settled

Run a logic-analyser capture of VCLK, the SVP clock node, ROM /OE, DRAM /RAS//CAS and 68000 /AS, with synthetic DSP loops and a quiet 68000. Then add 68000 ROM/DRAM contenders and VDP DMA. Repeat on PAL and NTSC consoles. Needs real SVP hardware.

## Current implementation choice

`top-svp` (prior discussion, reviewed in R3h) implements the model below. Each choice is a `Config` field or a fixed baseline, and each has a test that fails if the choice changes. Tests are in `crates/top-svp/src/spec_rows.rs` unless prefixed `tests::`. No hack is registered for this behaviour, and no idle-loop shortcut exists.

- One DSP clock is 7 MD reference ticks (MCLK × 3/7) for every region. A cartridge-ROM program fetch takes 5 DSP clocks per slot and IRAM/IROM take 1. PM accesses add no time. A denied ROM/DRAM request retries on the next DSP edge with the same address, direction and data. Arbitration and refresh belong to the composition. Tests: `u0194_dsp_clock_is_seven_md_ticks_with_exclusive_bound`, `encoding_rows_slots_and_fetch_region_clocks`, `u0194_program_data_read_charges_each_region_separately`, `u0194_denied_requests_retry_unchanged_without_repeating_effects`.

- `System<Md>` publishes a cartridge-local ROM or DRAM reservation for
  each host beat that selects the corresponding SVP resource. A reservation
  blocks a same-resource DSP request through the host release edge, and a
  host TAS sequence holds its resource from the read through the write.
  DSP local clocks continue during VDP ownership, and the DSP can use ROM
  and DRAM between source beats. This is a deterministic arbitration
  choice pending the contention measurement above.
