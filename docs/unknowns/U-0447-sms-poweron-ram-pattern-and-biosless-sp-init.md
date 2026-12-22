---
system: sms / gg
component: "Cold boot"
question: "Which WRAM bits and CPU registers have reproducible values on cold SMS2 and VA0/early VA1 GG boards before software touches them?"
impact: medium
impact_note: "BIOS-less startup"
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0447 — Cold WRAM and BIOS-less CPU state

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Which WRAM bits and CPU registers have reproducible values on cold SMS2 and VA0/early VA1 GG boards before software touches them? Is any particular SP supplied electrically on BIOS-less GG?

## Why it matters

Software that uses the stack before setting SP can depend on a particular startup environment.

## What the references say

A normal Z80 reset preserves the general registers and SP. Reported bare-chip cold AF and SP are $FFFF, with other registers dependent on silicon and power history. [Shared Z80 spec §1.2](../../crates/top-z80/src/state.rs) (hw-measured for the named bare-chip evidence). Sega recommends $DFF0 to software. MAME supplies that value on GG and offers a conjectural board explanation. GPGX supplies it on direct boot and uses $F0 for WRAM on certain Japanese machines. [GG precautions](https://www.smspower.org/Development/GGOfficialDocs) (official for programming advice), `ref: mame@14a711c:src/mame/sega/sms_m.cpp:974-985`, `ref: Genesis-Plus-GX@2499cd3:core/genesis.c:342-347,378-385` (single-source each).

## How it could be settled

On a named BIOS-less board capture SP and untouched WRAM immediately after cold power. Repeat at several off-times and compare with a warm reset.

## Current implementation choice

Follow §3.2 in order. Both demos choose the zero-filled general-register variant with AF $FFFF and SP $DFF0. Fill WRAM with $F0, set $3E ($AB SMS2, $A8 GG), then write $AB to $C000. Initialize mapper latches without memory writes.

With a BIOS present, PROFILES1 instead starts with zeroed WRAM (including $C000), AF and SP at $FFFF and PC at $0000. Which of these values repeat before firmware writes on BIOS-equipped SMS and GG boards? Repeat the same cold-start probe with an instrumented boot fixture on those revisions. `System §3.3` (`crates/top-core/src/sms/bios.rs`).
