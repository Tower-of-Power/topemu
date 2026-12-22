---
system: snes
component: "5A22 MDR & reset"
question: "Which $4000–$4FFF reads skip MDR updates, what is the exact cycle breakdown of the 186-clock reset delay, and which cold power-on registers float?"
impact: low
impact_note: "expansion-range open bus, boot frame-0 phase, and cold-boot tests."
filed_from: "[65C816 CPU](../../crates/top-w65c816/src/lib.rs) and [5A22 board](../../crates/top-core/src/snes/board.rs) specifications (issue #778) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1512 — 5A22 internal-register MDR isolation bounds, cold power-on state, and exact 186-clock reset startup sequence

- System — `snes`
- Impact — low
- Source keys and contract — 5A22 board specification (`crates/top-core/src/snes/board.rs`), S-SNES-CPU #778, M-SNES epic #651

## Question

(1) Which exact address range inside `$4000–$4FFF` is decoded internally by the 5A22 without updating external `MDR` (`$4000–$43FF` vs `$4000–$4FFF`)? (2) What is the exact cycle-by-cycle breakdown of the ~186-master-clock delay between `/RESET` release and the first opcode fetch (and how does it align the 8-clock DMA phase and first scanline's WRAM refresh)? (3) Which power-on register fields (`WMADD`, `WRMPYB`, `WRDIVB`, `RDDIV`, `RDMPY`, `JOY1–4`, `MDR`) are electrically deterministic vs floating/random on cold boot across S-CPU steppings?

## Why it matters

Open-bus tests reading unmapped holes in `$4400–$4FFF`, cycle-exact frame-0 boot timing (first NMI / first WRAM refresh position), and uninitialized-memory tests depend on these details.

## What the references say

- **Internal MDR isolation:** Mesen2 (`20ba206cef5b`: `Core/SNES/SnesMemoryManager.cpp:238–241`) skips updating `_openBus` for every read routed to `_registerHandlerA` (`$4000–$4FFF`). `ares` (`f14ca4059b78`: `ares/sfc/cpu/memory.cpp:17`) skips updating `r.mdr` for `(address & 0x40fc00) != 0x4000` (`$4000–$43FF`). Because `$4400–$4FFF` is unmapped open bus on stock consoles anyway, the two only differ if a cartridge decodes an expansion register in `$4400–$4FFF`.
- **186-clock reset startup delay:** Mesen2 (`SnesConsole.cpp:102,140`, `SnesMemoryManager.cpp:176–181`) runs `186` master clocks (`IncMasterClockStartup()`) after `Reset()`/`PowerOn()` with `PC` already preloaded from `$FFFC–$FFFD`. `ares` (`ares/sfc/cpu/cpu.cpp:52–57`) steps `132` master clocks and then runs the 7-cycle `interrupt()` reset sequence (`54` clocks, total `186` master clocks -> `H = 186`).
- **Cold power-on state:** Official Nintendo documentation confirms S-WRAM is uninitialized/random at cold power-on and preserved across `/RESET`, while `$4200`, `$420B`, `$420C`, `$420D` reset to `$00`. Both Mesen2 and `ares` initialize DMA `$43x0–$43xB = $FF`, `WRIO = $FF`, `HTIME/VTIME = $01FF`, `WRMPYA = $FF`, `WRDIV = $FFFF`. Mesen2 supports configurable RAM power-on state (defaulting to all zeros for deterministic comparisons); `ares` fills WRAM with low-entropy PRNG (`random.seed(0)` when deterministic entropy is enabled).

## How it could be settled

A cartridge probe mapping a readable test byte at `$4400` to observe whether reading it updates `MDR` for a subsequent `$4211` open-bus read; a cold-boot H/V latch (`$2137`) executed as the very first instruction at the reset vector; and multi-unit cold-power-on dumps of `$4214–$421F` and `$2180`.

## Current implementation choice

Follow Mesen2 (`single-source (Mesen2)`) for MDR isolation and the `186`-master-clock startup alignment (while letting `top-w65c816` execute the real reset vector pull cleanly in `#876`), and adopt `PowerOnPolicy::Zeroed` (default, Mesen2 oracle baseline) plus optional deterministic `PowerOnPolicy::Seeded(u64)` for hardware-random cold fields.
