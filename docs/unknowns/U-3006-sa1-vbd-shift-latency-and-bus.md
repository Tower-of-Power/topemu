---
system: snes
component: "SA-1 variable-length bit decoder"
question: "Does `$2258 = $80` shift 16 or 0 bits, which memory regions can `VDA` fetch from, and what reload cycles or ROM contention occur on VBD reads?"
impact: low
impact_note: "*Jumpin' Derby* and homebrew bitstream decoders"
filed_from: "[SA-1 coprocessor specification](../../crates/top-core/src/snes/chips/sa1.rs) (issue #904) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3006 — VBD $2258 = $80 shift width, VBR bus reach, and reload cycle penalties

- System — `snes`
- Impact — low
- Source keys and contract — SA-1 coprocessor specification (`crates/top-core/src/snes/chips/sa1.rs`), S-SNES-SA1 #904, M-SNES epic #651

## Question

For the variable-length bit decoder (`$2258–$225B`, `$230C–$230D`): (1) in auto-increment mode with `VB = 0` (`$2258 = $80`), does real silicon shift by 16 bits or 0 bits? (2) Which memory regions can `VDA` fetch from (ROM only, ROM/BW-RAM/I-RAM, or full SA-1 space including bitmap BW-RAM and MMIO), and do `$00:FFEA`/`$00:FFEE` vector overrides apply to VBR reads? (3) How many extra cycles (and ROM contention stalls) occur when `$225B`, `$2258`, or `$230D` reloads the internal shift buffer from ROM?

## Why it matters

*Jumpin' Derby* and homebrew bitstream decoders using the VBD hardware in auto-increment mode with 16-bit shifts or tight cycle budgets depend on the exact shift width and reload timing.

## What the references say

ares (`f14ca4059b`: `io.cpp:410–413`, `memory.cpp:110–130`), bsnes v115 (`8e80d2f8a4`: `io.cpp:458–462`), and MAME 0.289 (`sa1.cpp:282–320,879–893`) mask `VB = data & 0x0F` first and map `0 -> 16` in both fixed (`HL = 0`) and auto-increment (`HL = 1`) modes, and restrict VBR reads to ROM, linear BW-RAM (`$40–$4F` and banked `$6000–$7FFF`), and I-RAM (MAME additionally applies `SNV`/`SIV` overrides in `var_length_read`). Mesen2 (`20ba206cef`: `Sa1.cpp:278–286,405–420`) evaluates `value == 0 ? 16 : (value & 0x0F)` (yielding 0 bits when `value = $80`) and reads through `ReadSa1()` (full SA-1 mappings without advancing cycles). None of the four references models VBR prefetch-buffer reload cycles or ROM contention stalls.

## How it could be settled

Run a VBD hardware probe on a real SA-1 cartridge writing `$2258 = $80` followed by repeated `$230C`/`$230D` reads, pointing `VDA` at ROM, BW-RAM, `$50:0000`, `$60:0000`, I-RAM, and `$2200`, and timing consecutive `$230D` reads across byte/word boundaries with and without S-CPU ROM contention.

## Current implementation choice

Document both behaviors and note the Mesen2 `$2258 = $80` divergence against the ares/bsnes/MAME 3-way consensus (16-bit shift when `VB == 0` in either mode), with zero VBR reload cycles until measured (`crates/top-core/src/snes/chips/sa1.rs`, note 8).
