---
system: lynx
component: "Mikey CPUSLEEP / SDONEACK / REST"
question: "What do non-zero `CPUSLEEP` writes, unmasked-disabled `INTSET` bits, cold-reset `suzy_done_pending`, and Lynx I vs II forced-low `REST` do on real silicon?"
impact: high
impact_note: "Every Suzy sprite wait loop (`sdoneack.lnx`) and frame blanking"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2220 — CPUSLEEP, SDONEACK, IRQ-wake gating, and Lynx I vs II REST blanking

- System — `lynx`
- Impact — high
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

Does writing a non-zero value to `CPUSLEEP` (`$FD91`) have any effect on hardware, what is the cold-reset state of `suzy_done_pending` before the first `SDONEACK` (`$FD90`) write, does an unmasked (`INTSET & ~irq_mask`) pending interrupt bit block `CPUSLEEP` or only a masked-enabled (`INTSET & irq_mask`) interrupt, and how does forcing `IODAT.3` (`REST`) low throughout a frame affect the LCD on Lynx II versus Lynx I?

## Why it matters

Every sprite-rendering game executes the `SDONEACK` / `SPRGO` / `CPUSLEEP` handshake (`sdoneack.lnx`), and `REST` blanking controls screen power-up / frame suppression on real hardware.

## What the references say

Gearlynx (`29d44b80`: `src/mikey.cpp:696,866–871`, `src/mikey_inline.h:496–512,1640–1654`) initializes `suzy_done_pending = true` on reset, clears it on any write to `SDONEACK` regardless of value, halts the CPU on `CPUSLEEP` only when `value == 0 && suzy_busy && suzy_bus_enabled && !suzy_done_pending && (irq_pending & irq_mask) == 0`, wakes the CPU whenever `(irq_pending & irq_mask) != 0` regardless of the 65SC02 `I` flag, and blanks the Lynx I LCD frame if `REST` was forced low (`IODIR.3 = 1 && IODAT.3 = 0`) for the entire frame (`!is_lynx2 && !rest_released`). Holani (`7871f5cc`: `src/mikey/mod.rs:149,544–555`) initializes `done_pending = false`, checks `value == 0 && busy && bus_enabled && !done_pending && INTSET == 0` (blocking sleep on any `INTSET` bit even if disabled in `TIMnCTLA.7`), and does not model `REST` frame blanking. Felix (`f5a9cda3`: `libFelix/Mikey.cpp:324–335`) ignores the written value of `CPUSLEEP`, initializes `mSuzyDone = false`, and checks `!mSuzyDone && mIRQ == 0`. MAME (`043dda96`: `src/mame/atari/lynx_m.cpp:1760–1767`) halts on `!data && m_blitter.busy` and ignores `SDONEACK`. `lynx-tests` (`a920f011`: `sdoneack/tests.s:325–570`) exercises `SDONEACK` sticky behavior, `$A5` ack value, early IRQ resleep, pending IRQ with `SEI`, idle sleep, and `SUZYBUSEN = 0`, but does not test non-zero `CPUSLEEP` writes or unmasked-disabled `INTSET` bits.

## How it could be settled

Extending `sdoneack.lnx` on both Lynx I and Lynx II to test: (a) writing `$01`/`$FF` to `CPUSLEEP`; (b) setting an interrupt bit in `INTSET` whose `TIMnCTLA.7 = 0` before `CPUSLEEP`; (c) sleeping on a freshly booted console before any `SDONEACK`; and (d) holding `IODIR.3 = 1, IODAT.3 = 0` across frames on both Lynx I and Lynx II.

## Current implementation choice

Gearlynx's model: `suzy_done_pending` starts `true` on reset and clears on any write to `SDONEACK`; `CPUSLEEP` halts the CPU iff `value == 0`, Suzy is busy and bus-enabled, `!suzy_done_pending`, and `(irq_pending & irq_mask) == 0`; any active `(irq_pending & irq_mask) != 0` wakes the CPU even with 65SC02 `I = 1`; Lynx I blanks the frame if `REST` remains forced low throughout the frame.
