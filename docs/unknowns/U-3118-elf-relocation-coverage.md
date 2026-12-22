---
system: a2600
component: "ELF relocation coverage"
question: "Which relocation types and container forms must the loader accept: `MOVW`/`MOVT`, `THM_JUMP19`, `THM_JUMP11`, `REL` against `RELA`, a non-relocatable `ET_EXEC`, ELF embedded in an ACE file?"
impact: low
impact_note: "images from other launchers only."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3118 — ELF relocation coverage

- System — `a2600`
- Impact — low
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

Which relocation types and container forms must the loader accept: `MOVW`/`MOVT`, `THM_JUMP19`, `THM_JUMP11`, `REL` against `RELA`, a non-relocatable `ET_EXEC`, ELF embedded in an ACE file?

## Why it matters

Each extra type widens the set of images that load. The hardware loader refuses everything outside five types, so a title that runs there cannot contain more, but images for other launchers (or a later firmware) might.

## What the references say

Hardware: `ABS32`, `TARGET1`, `THM_CALL`, `THM_JUMP24` on `ET_REL` images only (`elfLib.c:114-129, 213-302`; official, vendor source). Stella: the same plus `REL32` (`ElfLinker.cxx:481-523`). Gopher2600: those plus `PREL31` (partly), `MOVW_ABS_NC` and `MOVT_ABS` that ignore the in-place immediate, and an ACE container with the ELF at the offset stored at byte `$28` (`memory.go:430-731`, `elf.go:116-125`; single-source).

## How it could be settled

Scan released ELF images (when a corpus exists) for relocation types; decide the container question with the owner of the PlusCart format.

## Current implementation choice

The five types of the hardware plus `REL32`; `MOVW`/`MOVT` only with tier T1; `ET_REL` only; ACE is not supported.
