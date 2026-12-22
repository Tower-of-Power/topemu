---
system: lynx
component: "Mikey timer CTLB"
question: "What do ordinary `TIMnCTLB[7:4]` read back, how long do `BORROW_IN`/`BORROW_OUT` persist, when does `LAST_CLOCK` toggle, and what are the exact side effects of writing `CTLB.1`?"
impact: medium
impact_note: "Software-clocked timers and `CTLB` polling (`timers.lnx`, `timers2.lnx`, `audio.lnx`)"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2212 — Timer CTLB upper nibble, transient borrow/last-clock flags, and software borrow-in writes

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

What do the undocumented upper four bits (`[7:4]`) of `TIMnCTLB` read back on ordinary timers `0..7`, how many 16 MHz ticks do `BORROW_IN` (bit 1) and `BORROW_OUT` (bit 0) remain visible before expiring, when does `LAST_CLOCK` (bit 2) toggle on linked vs prescaled timers, and what exact side effects occur when software writes `TIMnCTLB` / `AUDnMISC` with bit 1 set?

## Why it matters

Software that polls `CTLB`, executes read-modify-write instructions on `CTLB`, or injects software clocks via `CTLB.1` (`timers.lnx` Test 1, `timers2.lnx` Test 10, `audio.lnx` Test 1, `audio2.lnx` Tests 1–3) relies on the exact visibility of bits `3..0` and the edge semantics of writing bit 1.

## What the references say

Gearlynx (`29d44b80`: `src/mikey_inline.h:781–790,906–921,1152–1193,1282–1445`) stores only bit 3 (`value & 0x08`) on ordinary timer `CTLB` writes (and `value & 0xF8` on audio `MISC` writes), triggers one immediate borrow-in (including terminal-borrow link propagation and IRQ) on a `0 -> 1` transition of written bit 1, expires `BORROW_IN` and `BORROW_OUT` (`&= 0xFC`) when the shared 16-tick phase next passes that unit's slot, and updates `LAST_CLOCK` (bit 2) only for non-linked timers (`0` on decrement, `1` on borrow-out). `lynx-tests` (`a920f011`: `timers/tests.s:54–59`, `audio2/tests.s:220`) masks ordinary timer `CTLB` with `&$0F`, noting that bits `7..4` are undocumented (and comments on `TIM7CTLB` that upper bits may mirror LFSR bits on hardware). Felix (`f5a9cda3`: `libFelix/TimerCore.cpp:43–51,83–94`) latches all four lower bits on write without triggering a software borrow-in, exposes `BORROW_IN`/`BORROW_OUT` for `< 16` ticks after the last event, and computes `LAST_CLOCK` as `count == 0`. Holani (`7871f5cc`: `src/mikey/timers/mod.rs:108–110`, `src/mikey/timers/timer.rs:160–169`) clears borrow bits every master tick and decrements `count` on `CTLB.1` rising writes only when `count > 0` (omitting terminal borrow/link cascade). MAME (`043dda96`: `src/mame/atari/lynx_m.cpp:1500–1503`) only updates bit 3 (`DONE`) and leaves `LAST_CLOCK` and `BORROW_IN` unimplemented.

## How it could be settled

A hardware test ROM running on Lynx I and Lynx II that samples `TIMnCTLB` bits `7..0` cycle-by-cycle after prescaled and linked borrows, after `CTLB.1` software writes at `CNT > 0` and `CNT == 0`, and while audio channels shift their LFSRs.

## Current implementation choice

Gearlynx's model: ordinary `TIMnCTLB` upper nibble is 0, `CTLB.1` rising writes invoke one full borrow-in step before masking stored bits to `value & 0x08` (`value & 0xF8` for audio), `BORROW_IN`/`BORROW_OUT` clear at the unit's next 16-tick slot, and `LAST_CLOCK` reflects last-borrow state for prescaled timers.
