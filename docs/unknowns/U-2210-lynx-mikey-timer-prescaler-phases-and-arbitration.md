---
system: lynx
component: "Mikey timers / arbitration"
question: "What are the exact silicon tap phases of Mikey's 1024-tick shared prescaler across 1–64 µs domains and the exact 16-tick round-robin register-access arbitration schedule for timers 0–7 and audio 0–3?"
impact: high
impact_note: "Timer enable ordering and register access timing (`timers2.lnx`)"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2210 — Shared timer prescaler phases and 16-tick register arbitration slots

- System — `lynx`
- Impact — high
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

What are the exact silicon tap phases of Mikey's free-running shared prescaler across the 1–64 µs clock domains (including power-on phase distribution) and the exact cycle-level arbitration schedule when the 65SC02 reads or writes timer (`$FD00–$FD1F`) and audio (`$FD20–$FD3F`) registers?

## Why it matters

Software timing loops, timer-to-timer enable ordering, and back-to-back timer/audio register accesses (`timers2.lnx` tests 1–8) depend on both the shared prescaler phase offsets between the 1–64 µs sources and the variable 0–15 tick wait inserted to align CPU accesses with each unit's hardware service slot.

## What the references say

Gearlynx (`29d44b80`: `src/mikey.h:277`, `src/mikey.cpp:718–719`, `src/mikey_inline.h:692–710,1045–1120`) models a single 1024-tick free-running counter initialized to a seeded phase `1..=7`, firing the seven prescaler domains at phase values `{1, 17, 56, 120, 120, 376, 897}` (modulo `16..=1024`), and aligning every CPU read or write of timer `0..7` or audio channel `0..3` (slot `8..11`) to `(slot - phase) & 0x0F` additional ticks. `lynx-tests` (`a920f011`: `timers2/tests.s:52–92,509–545`) expects 64 repeated timer register reads to take `$83` or `$84` 1 µs ticks and 64 writes to take `$83`/`$84` (timers 0–1) or `$84` (timers 2–7), matching a 16-tick per-slot cycle, but both projects share the same author and no raw DSLogic trace for `timers2` is published. Felix (`f5a9cda3`: `libFelix/Mikey.cpp:113–133`, `libFelix/TimerCore.cpp:133–143`) tracks an independent per-timer `mBaseTick` rather than a shared prescaler and computes register access alignment as `(timer * 16 / 12)`. Holani (`7871f5cc`: `src/consts.rs:32–35`, `src/mikey/timers/timer.rs:146–150`) uses fixed delays (`12` ticks read, `5` ticks write) and independent per-timer countdowns initialized to `period / 2`. MAME (`043dda96`: `src/mame/atari/lynx_m.cpp:1441–1505`) schedules independent per-timer callbacks with zero register arbitration stall.

## How it could be settled

A logic-analyzer capture on both Lynx I and Lynx II running `timers2.lnx` (plus a probe sweeping reads/writes across all 12 timer/audio slots and measuring relative phase between all seven prescalers from cold power-on).

## Current implementation choice

Gearlynx's model: a single 1024-tick shared prescaler with seeded power-on phase `1..=7`, domain phases `{1, 17, 56, 120, 120, 376, 897}`, and `(slot - phase) & 0x0F` register arbitration wait ticks for slots `0..=11` (timers 0–7 and audio channels 0–3).
