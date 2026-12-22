---
system: md
component: "SVP EXT ports / PMC"
question: "Which ST5/ST6 pins enable each EXT port, and how do PMC partial programming, readback permutation, custom displacement, wrap and raster behave?"
impact: medium
impact_note: "homebrew PM routing depends on it"
---
# U-0192 — SVP external-port pin matrix and PM cursor rules

- System: `md`
- Component: SVP gate array (EXT0–EXT7, PMC)
- Impact: **medium** — retail software uses ST `$0020`/`$0060` and canonical modes only; homebrew SVP code depends on the rest
- Filed by: review R45 (opus-5.5), 2026-11-30, from the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) proposals
- Source keys: as in the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Which ST5/ST6 combinations put each of EXT0–EXT3 into memory mode, per direction? What do EXT5 reads do, and what do EXT1/EXT2 non-memory writes do? How does PMC behave on non-blind, interrupted, repeated or single-half programming? What exact permutation does a mode-phase PMC read return for unequal bytes? How is custom displacement set? How does the cursor wrap at 21 or 20 bits and at area boundaries? What do mode bits 9:5 do? Which wins between raster and a nonzero step? Do raster reads and PM reads of IRAM work?

## Why it matters

The spec's baseline port map (ST5 for EXT0/1, ST6 for EXT2/3) rests on two separately derived sources, while three emulators accept either pin. A core that picks wrongly misroutes homebrew PM accesses.

## What the references say

- **T RG A.04, A.08–A.10, X.01–X.03** (final 2008, `single-source`) — ST bit 5 selects r_8/r_9 and bit 6 selects r_a/r_b. Describes single-half reprogramming (write a new address, blind-read PMC, keep the old mode). Mode-phase readback is "apparently a 4-bit rotation". Custom displacement is set by a PMC write after assignment plus a blind AL read.
- **F** MegaDrive_MiSTer@1b3f21f `SVP.vhd`:108–137,313–412 — the same per-pair split. Programming needs a blind strobe. Raster ignores direction. Custom displacement is implemented. The mode-phase read swaps nibbles within each byte.
- **A/P/M** — either pin for all four ports. A/M program on the next PM access even if it is not blind. P requires a blind operand and drops the armed state otherwise (P `ssp16.c`:475–499). Mode-phase read is `(addr<<4)|((addr>>4)&15)`. Raster applies only to exact-match DRAM write modes.
- **J** jgenesis@c00da91 `svp.rs`:172–208 — mode-phase read rotates left 4.
- **HE** svpdev External-registers (`hw-measured`) — with both pins clear, EXT1 reads work as PM and writes do not, and EXT2 reads vary and writes fail. EXT5 writes work with UP0 and EXT5 never reads. Setting UP1 alone failed for unnamed registers. Negative raster is −1 at odd and −31 at even. Bits 9:5 block reprogramming. The sentences "UP0 enables EXT1/EXT2" are framed as prior understanding, not as tests.

## How it could be settled

Write an SVP probe that, for each of the four ST5/ST6 combinations and each port EXT0–EXT3 in both directions, programs a unique DRAM descriptor and writes or reads unique values. The 68000 then reads DRAM through `$300000` to see which accesses landed. Extend it to PMC half-sequences, unequal-byte readback, custom displacement and boundary wraps. Needs real SVP hardware.

## Current implementation choice

`top-svp` (prior discussion, reviewed in R3h) implements the model below. Each choice is a `Config` field or a fixed baseline, and each has a test that fails if the choice changes. Tests are in `crates/top-svp/src/spec_rows.rs` unless prefixed `tests::`. No hack is registered for this behaviour, and no idle-loop shortcut exists.

- Pins: ST5 selects EXT0/EXT1 and ST6 selects EXT2/EXT3 (T/F). EXT1 also reads as PM with both pins clear (HE). EXT5 writes need ST5, and EXT5 never reads. `either_pm_pin` gives the A/P/M decode. Test: `u0192_ext_pin_matrix_split_baseline_and_either_pin_option`.
- Programming: a blind access consumes the armed PMC pair. A non-blind access on an armed PMC consumes it without programming (P). Test: `u0192_non_blind_access_on_armed_pmc_consumes_without_programming`.
- T's single-half reprogramming falls out of PMC latch retention. Test: `tests::pmc_partial_programming_preserves_the_other_half`.
- A mode-phase PMC read returns a 4-bit rotation of the address (T/J). A/P/M's and F's permutations are options. Test: `u0192_pmc_mode_phase_readback_permutations`.
- Only a blind AL read ends the PMC sequence (T/F). Ordinary AL reads leave it. Test: `u0192_al_write_low_word_and_only_blind_al_read_ends_pmc_sequence`.
- Raster applies to DRAM writes, keeps the direction bit (HE) and wins over a nonzero ordinary step. `pm_raster_reads` extends it to reads. Test: `u0192_raster_takes_precedence_and_applies_to_dram_writes_only`.
- Step 7 is 128 words. `custom_step` uses T's PMC + blind-AL displacement. Test: `u0192_custom_step_seven_is_128_or_programmed_displacement`.
- The cursor wraps at 21 bits. `preserve_pm_bus_bit` keeps bit 20 (F). PM reads of IRAM work (F/J), and `pm_iram_reads = false` gives A/P/M. Test: `u0192_pm_iram_reads_and_cursor_wrap_models`.
- Setting any of mode bits 9:5 leaves the old descriptor (HE). Test: `mode_word_bits_9_5_block_reprogramming`.
- A blind access with no armed PMC pair is an ordinary access: `LD PMx,-` stores `$FFFF` and `LD -,PMx` advances the cursor. No source covers this case. Test: `u0192_blind_access_without_armed_pmc_is_an_ordinary_access`.
