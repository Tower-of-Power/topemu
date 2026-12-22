---
system: 3do
component: "ARMv3 modes / ST018"
question: "Does any 3DO BIOS or title ever switch to a 26-bit mode via `MSR`, and how does SNES ST018 strap `PROG32`/`DATA32`/`LATEABT`?"
impact: low
impact_note: "shared `top-arm::armv3` configuration boundary"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1022 — 26-bit mode usage on 3DO and SNES ST018 ARMv3 pin strapping

- System — `3do`
- Impact — low
- Source keys and contract — ARM60 specification (`crates/top-arm/src/armv3.rs` Used in, notes 4, 9), M-3DO epic #422, issue #436

## Question

1. Does any 3DO retail BIOS, diagnostic ROM, or game ever write `M[4] = 0` via `MSR` to enter a 26-bit mode (`USR26`/`FIQ26`/`IRQ26`/`SVC26`) despite `PROG32 = DATA32 = 1`?
2. For the shared `top-arm::armv3` module's second consumer (SNES ST018, epic #353), what are the exact `PROG32`, `DATA32`, and `LATEABT` pin states of the ST018 die?

## Why it matters

Confirming that no 3DO software uses 26-bit modes bounds the regression surface for M-3DO, while knowing ST018's exact pin strapping ensures the shared `ARMv3` configuration parameters in `top-arm` cover both systems without redesign.

## What the references say

- Panasonic FZ-1 and FZ-10 schematics: strap `PROG32 = 1`, `DATA32 = 1`, `BIGEND = 1`, `LATEABT = 1` permanently. Confidence: `official`.
- Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_arm.c:695-715`): forces `M[4] = 1` on every `CPSR` write and omits 26-bit modes entirely while running the 3DO retail library. Confidence: `single-source (Opera)`.
- MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/devices/cpu/arm7/arm7.cpp:562-575`): models full 26-bit mode switching on `ARM60` via `ARCHFLAG_MODE26` and `set_config_pins(prog32, data32)`. Confidence: `single-source (MAME)`.
- SNES ST018 documentation: identifies ST018 as a little-endian `ARMv3`-class core at ~21.477 MHz with a 26-bit-accessible cartridge space, but `PROG32`/`DATA32`/`LATEABT` pin strapping was not verified from a primary ST018 die/ROM analysis in this session. Confidence: `single-source`.

## How it could be settled

Audit 3DO BIOS/diagnostic ROMs (offline) and run a runtime `M[4] == 0` assertion across the M-3DO test corpus; for ST018, settle `PROG32`/`DATA32`/`LATEABT` from ST018 program ROM disassembly and hardware tests under epic #353.

## Current implementation choice

Not yet implemented (spec only; I-ARM60 #582). The specification models `PROG32`, `DATA32`, `BIGEND`, and `LATEABT` as configuration parameters on the `ARMv3` variant, strapped `(true, true, true, true)` for 3DO.
