---
system: lynx
component: "Mikey / system arbitration"
question: "When CPU, Suzy, LCD DMA, DRAM refresh, timers, audio, and UART events coincide on one 16 MHz tick, what is the true silicon priority and observation order?"
impact: high
impact_note: "Deterministic M-LYNX ADR scheduler tie-breaking"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2222 — Same-tick tie-breaking order across CPU, Suzy, LCD DMA, refresh, timers, audio, and UART

- System — `lynx`
- Impact — high
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

When multiple Mikey and system events fall on the exact same 16 MHz (`62.5 ns`) tick — such as CPU register read/write, Suzy bus access or completion, LCD DMA burst, DRAM refresh, shared timer prescaler edge, linked timer/audio service slot, UART bit clock, and IRQ assertion — what is the true silicon priority and observation order?

## Why it matters

Deterministic scheduling in TopEmu's M-LYNX ADR (and `ADR-0002` canonical edge ordering) requires a total order for simultaneous events so that register reads see consistent timer/UART/IRQ state, LCD DMA and DRAM refresh stall CPU/Suzy consistently, and replay/savestates are bit-exact.

## What the references say

No published silicon capture or official manual defines sub-tick ordering within one 16 MHz cycle (`U-0059` global tie-case class). Gearlynx (`29d44b80`: `src/gearlynx_core_inline.h:29–55`, `src/mikey_inline.h:1005–1140`) executes in this effective order per step: (1) CPU instruction and bus wait/arbitration cycles (synchronizing Mikey up to the CPU read/write tick via `SynchronizeCPURead()` before latching register effects); (2) Suzy bus-stall application (`ApplyBusStall`) against pending LCD DMA stolen cycles; (3) when CPU is halted, Mikey clocks before Suzy (so an IRQ can wake CPU before Suzy advances), otherwise Suzy clocks before Mikey; (4) inside Mikey `Advance`, `UpdateVideo` (pixel draw -> DMA burst -> DRAM refresh) runs before `UpdateUART` (`rx_age`/`tx_empty_cycles`), then `UpdateTimerHardware` (prescaler domain clocks in index order `0..11`, followed by status expiry and linked slot service `0..11`), then `UpdateIRQs`; (5) `Audio::Clock` samples the resulting channel outputs. Felix (`f5a9cda3`: `libFelix/Core.cpp:477–492`) drains its `ActionQueue` (`DISPLAY_DMA`, `FIRE_TIMERn`, `ASSERT/DESERT_IRQ`, `SAMPLE_AUDIO`) ahead of Suzy and CPU steps. Holani (`7871f5cc`: `src/lynx.rs:246–269`, `src/mikey/mod.rs:198–355`) ticks RAM/ROM/Vectors/Suzy/Cartridge then Mikey (`timers -> UART -> HSync -> display -> video DMA/refresh -> INTSET -> CPU`).

## How it could be settled

Targeted 100 MHz logic-analyzer captures on Lynx I and II triggering simultaneous Timer 0 borrow, LCD DMA burst, CPU Mikey write, and Suzy bus grant on the same 16 MHz clock edge.

## Current implementation choice

Gearlynx's ordering, formalized as the explicit tie-case table in `crates/top-mikey/src/lib.rs` (§8) for adoption in the M-LYNX ADR: bus priority LCD DMA > DRAM refresh > CPU/IRQ > Suzy; within Mikey on a shared tick, CPU access synchronization precedes register effect, and Mikey internal advancement runs display/DMA/refresh -> UART timers -> shared prescaler domains (units `0..=11`) -> linked slot service -> IRQ evaluation -> audio stem sampling.
