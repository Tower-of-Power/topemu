---
system: lynx
component: "BLL `.o` / boot bypass"
question: "What exact post-load CPU, Mikey, `MAPCTL`, and RAM bounds state apply to BLL `.o` (`BS93`) direct loads (D8 hack) and Epyx headerless carts?"
impact: medium
impact_note: "homebrew `.o` executables; Gearlynx register init + strict pre-load bounds check (`< $FC00`)"
filed_from: "[Atari Lynx cartridge hardware](../../crates/top-core/src/lynx/cart.rs) and [cartridge media/catalogue](../../crates/top-cart/src/lynx/mod.rs) specifications (issue #384) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2258 — BLL `.o` direct-load handoff state and Epyx headerless cartridges

- System — `lynx`
- Impact — medium
- Source keys and contract — Atari Lynx cartridge boundary (`crates/top-core/src/lynx/cart.rs`) and media resolver (`crates/top-cart/src/lynx/mod.rs`), S-LYNX-CART #384, M-LYNX epic #370

## Question

What exact post-load 65SC02 register values, Mikey timer/display/palette register settings, `MAPCTL` (`$FFF9`) value, and RAM fill/bounds checks should apply when loading a BLL `.o` (`BS93`) direct RAM executable (under the D8 registered hack boundary) or an Epyx headerless development cartridge (`410`/`512` leading zero bytes)?

## Why it matters

Real Atari Lynx consoles never load `.o` files directly from hardware reset—they were received over ComLynx by a resident BLL stub cartridge that had already finished the stock boot ROM sequence. Homebrew `.o` binaries sometimes assume specific Mikey display timers, cleared RAM, or `MAPCTL` settings on entry.

## What the references say

References diverge sharply:
- Gearlynx (`29d44b8045`, `src/media.cpp:1118-1155,1169-1197`, `src/gearlynx_core.cpp:1286-1348`) clears 64 KiB RAM to `$00`, loads payload bytes at `boot_address` (wrapping past `$FFFF` to `$0000`), sets `A=0, X=0, Y=0, S=$FF, P=$34, PC=boot_address`, writes `TIM0BKUP=$9E, TIM0CTLA=$18, TIM2BKUP=$68, TIM2CTLA=$1F, DISPCTL=$09, PBKUP=$29`, zeroes palette `$FDA0..$FDBF`, sets `MAPCTL=$0C`, and reuses the same stub for Epyx headerless (`410`/`512` leading zero bytes) decrypted into `$0200`.
- Felix (`f5a9cda3d0`, `libFelix/ImageBS93.cpp:22-41`, `libFelix/Core.cpp:54-60,129-143`, `libFelix/BootROMTraps.cpp:159-174`) rejects overflow past `$10000` and copies the 10-byte header into `loadAddress - 10`, writes `DISPCTL=$0D`, `DISPADR=$2000`, `GREENF=$0E`, `BLUEREDF=$3E`, `SDONEACK=$00`, sets `MAPCTL=$08` (boot ROM still mapped at `$FE00`), and enters via the RAM reset vector `$FFFC`.
- Holani (`7871f5cc6a`, `src/cartridge/mod.rs:64-82,232-243`) prepends an encrypted `BLL_LOADER` stub to synthesize a 256 KiB cartridge that runs through the real 512-byte boot ROM.
- MAME (`043dda967f`, `src/mame/atari/lynx.cpp:146-176`) loads payload bytes at `start`, patches `$FFFC`/`$01FC`, and sets `PC = start` without initializing Mikey registers.

## How it could be settled

Capturing the exact CPU and Mikey register state handed off by 42Bastian's real BLL cartridge loader on Atari Lynx hardware (and verifying whether any real `.o` homebrew relies on `MAPCTL = $0C` vs `$08` or expects `$FE00` boot ROM helpers to remain mapped).

## Current implementation choice

Follow Gearlynx's post-load CPU/Mikey register state (`A/X/Y=0, S=$FF, P=$34, PC=load_addr, TIM0BKUP=$9E, TIM0CTLA=$18, TIM2BKUP=$68, TIM2CTLA=$1F, DISPCTL=$09, PBKUP=$29, MAPCTL=$0C`, RAM zeroed before load) as the provisional contract, gated behind a registered D8 hack (`docs/process/HACKS.md`) and strictly enforcing pre-load bounds validation (`total_len > 10`, `file.len() >= total_len`, `load_addr + payload_len <= $FC00` before any RAM mutation).
