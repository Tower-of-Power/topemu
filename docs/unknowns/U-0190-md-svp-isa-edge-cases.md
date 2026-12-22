---
system: md
component: "SVP SSP1601 ISA edges"
question: "How do direct r3/r7, RB indexing, RPL (window or step), store-side RPL, `((ri))` modifiers, stack overflow/underflow, P writes, program stores and unallocated encodings behave?"
impact: medium
impact_note: "retail code avoids them; homebrew and single-step oracles hit them"
---
# U-0190 — SSP1601 ISA edge cases

- System: `md`
- Component: SVP (SSP1601 core)
- Impact: **medium** — retail *Virtua Racing* avoids these forms; homebrew and single-step oracles hit them
- Filed by: review R45 (opus-5.5), 2026-11-30, from the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) proposals
- Source keys: as in the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

How does the SSP1601 behave on the instruction forms retail code does not use? This covers direct r3/r7 loads and stores, RB indexing of r3/r7 short forms, the RPL modifier (modulo window or step of 2^RPL), RPL on stores, nonzero modifiers on `((ri))`, PC read and write phase, stack overflow and underflow, writes to P, any program-memory store, invalid or unallocated encodings including nonzero fixed fields, the bit-8-clear MAC forms (`36`/`96`/`B6`), and MOD operations 0, 1, 4 and 5.

## Why it matters

An implementer has to pick behaviour for every opcode. Retail software uses only canonical forms, so the SVP header in [crates/top-svp/src/lib.rs](../../crates/top-svp/src/lib.rs) leaves these open instead of copying one emulator's choice. Single-step test vectors and SVP homebrew both reach them.

## What the references say

- **N §§2.1–2.4** (`single-source`) — r3/r7 are fixed and take only the four short forms. `((ri))` with modifiers is "probably invalid". P as a destination is "probably not" allowed. Stack overflow and underflow are unknown. MPY has an optional third operand in bit 8.
- **HF** (svpdev Condition-flags) — RB extends r3/r7 to 16 words. Its example (r3|10 with RB=11 gives address 1100) fits no simple concatenation. It describes RPL as adding or subtracting 2^RPL, which conflicts with N/T/A/J/F (`hw-measured` status unclear for this sentence).
- **T RG B.02** (final 2008, `single-source`) — gives worked modulo-window examples, consistent with N.
- **S p. 1** (`official`) — "Up to 64K word program memory which can be readable and writable". The PD bus is bidirectional. No store opcode is documented anywhere.
- **A** ares@1875ec6 `memory.cpp`:9–53, `registers.cpp`:1–46 — stores r3/r7 directly, uses plain wrap for stores, returns 0 for `((ri))` with a nonzero modifier, wraps the stack 6→0 on push and empty→5 on pop, discards P writes, and does not decode MOD F.
- **J** jgenesis@c00da91 `ssp1601.rs`:612–708,921–972 — r3/r7 read as 0 and discard writes. Applies the modifier on `((ri))`. Decodes only bit-8-set MAC forms.
- **M** MAME@812ca34 `ssp1601.cpp`:258–288, `ssp1601d.cpp`:38–55 — same stack wrap as A. A PC write costs one extra cycle. The disassembler names MOD ops ror/rol/inc/dec.

## How it could be settled

Write a single-instruction probe runner for a real SVP cartridge, or a pin-compatible fixture with the SVP chip. Seed X/Y/A/ST/RAM/pointers/stack with distinct values, execute one form from IRAM, and dump the state to DRAM for the 68000 to read back. Cover each form with both RPL=0 and RPL≠0 and every RB value. Needs real SVP hardware. Queued in [HARDWARE-LAB-QUEUE](HARDWARE-LAB-QUEUE.md).

## Current implementation choice

`top-svp` (prior discussion, reviewed in R3h) implements the model below. Each choice is a `Config` field or a fixed baseline, and each has a test that fails if the choice changes. Tests are in `crates/top-svp/src/spec_rows.rs` unless prefixed `tests::`. No hack is registered for this behaviour, and no idle-loop shortcut exists.

- Direct r3/r7: reads return zero and loads are discarded (J). `direct_short_storage` stores them (A). Tests: `u0190_direct_pointer_loads_low_byte_and_short_pointers_read_zero`, `u0190_short_pointer_direct_read_is_zero_even_with_stored_value`.
- Nonzero RB with an r3/r7 short form: reported as `Event::Unresolved`. `ignore_rb` uses the RB = 0 offset. Test: `u0190_nonzero_rb_short_forms_are_unresolved_unless_configured`.
- RPL: modulo window (N/T/A/J/F), also on first-indirect stores (J/F). `store_rpl = false` gives A's plain store wrap. Test: `pointers_modifier_table_every_rpl_both_banks_reads_and_stores`.
- `((ri))` with a nonzero modifier on r0–r2/r4–r6: unresolved. Test: `pointers_double_indirect_reads_program_word_and_increments_cell`.
- PC: reads return the advanced PC. A write through LD costs one extra DSP clock (P/M). Test: `u0190_pc_read_is_advanced_and_pc_write_redirects_with_one_extra_clock`.
- Stack: circular, with a push at depth 6 to slot 0 and an empty pop from slot 5 (A/M). Test: `u0190_stack_six_frames_wraps_push_and_empty_pop`.
- P writes are discarded. Test: `u0190_p_write_is_discarded`.
- No program-memory store exists. The bit-8-clear MAC forms, MOD 0/1/4/5 and every other unallocated encoding are reported as unresolved and otherwise act as one-slot no-ops. Tests: `u0190_bit8_clear_mac_forms_are_unresolved`, `u0190_unimplemented_mod_operations_are_unresolved`, `tests::all_first_words_execute_or_report_unresolved_without_a_guest_panic`.
