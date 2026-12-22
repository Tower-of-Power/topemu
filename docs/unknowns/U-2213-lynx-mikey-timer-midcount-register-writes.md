---
system: lynx
component: "Mikey timers / audio"
question: "What happens to queued linked ticks, the first post-write interval, and simultaneous borrow when `CTLA`/`CTL`, `CNT`/`COUNT`, or `BKUP`/`TBACK` are written while running?"
impact: medium
impact_note: "Live pitch bends, refresh changes, and stopwatch reloads"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2213 — Mid-count writes to timer and audio CTLA, CNT, and BKUP registers

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

When software writes `TIMnCTLA`/`AUDnCTL` (changing prescaler, toggling `ENABLE_COUNT`, toggling `ENABLE_RELOAD`, or pulsing `RESET_DONE`), `TIMnCNT`/`AUDnCOUNT`, or `TIMnBKUP`/`AUDnTBACK` while a timer or audio channel is actively running, what happens to queued linked borrow ticks, the first post-write clock interval, and simultaneous terminal borrow?

## Why it matters

Dynamic audio pitch bends (`audio2.lnx` Test 4), live display refresh-rate adjustments (`refresh-rate.lnx`), and mid-count stopwatch reloads (`timers2.lnx` Tests 3–5) write these registers without stopping the timer first.

## What the references say

Gearlynx (`29d44b80`: `src/mikey_inline.h:731–780,842–905,1274–1332`) preserves the global 1024-tick prescaler phase on every write, clears `internal_pending_ticks` whenever the prescaler selector changes or `ENABLE_COUNT` rises `0 -> 1`, applies `RESET_DONE` (`bit 6`) both immediately on `CTLA` write and on each subsequent clock/service (level-sensitive), updates `backup` and `counter` directly without disturbing prescaler phase, and reconfigures LCD line timing on `TIM0BKUP` or `TIM0CTLA` prescaler/enable change. Felix (`f5a9cda3`: `libFelix/TimerCore.cpp:17–41`) resets a per-timer `mBaseTick = tick` on every `CTLA` or `CNT` write, restarting the countdown from scratch. Holani (`7871f5cc`: `src/mikey/timers/timer.rs:143–153,189–196`) resets a per-timer `tick_countdown` to `period / 2` on `CNT` write, prescaler change, or `ENABLE_COUNT` rising edge. MAME (`043dda96`: `src/mame/atari/lynx_m.cpp:1475–1521`) reschedules a per-timer callback for `(counter + 1) * period` on every write.

## How it could be settled

Logic-analyzer or Timer-3-stopwatch measurements on Lynx I and II exercising `CTLA` prescaler/reload/enable toggles, `CNT` writes at known phase offsets relative to the next divider edge, and linked pending-tick preservation across `CTLA` writes.

## Current implementation choice

Gearlynx's model: shared prescaler phase is never reset by CPU register writes; `internal_pending_ticks` clears on prescaler change or `ENABLE_COUNT` rising edge; `RESET_DONE` clears `DONE` immediately and on every subsequent active clock while bit 6 stays high; `BKUP` and `CNT` updates take effect immediately without altering prescaler phase.
