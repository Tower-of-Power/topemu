---
system: nes
component: "Length / sweep / `$4015`"
question: "Does a coincident half-frame length reload commit when nonzero and halted, can sweep update at `t == 8`, and what supplies `$4015` bit 5 across consecutive reads?"
impact: low
impact_note: "cycle-exact APU race tests and internal open-bus readback"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1136 — Length-counter halted reload race, `t == 8` sweep boundary, and `$4015` bit-5 internal open bus

- System — `nes`
- Impact — low
- Source keys and contract — Ricoh 2A03 APU specification (`crates/top-apu/src/lib.rs`), S-NES-APU #504, M-NES epic #353

## Question

When a length-counter load (`$4003/$4007/$400B/$400F`) coincides with a half-frame clock while the channel's length counter is nonzero and halted, does real `RP2A03` silicon commit the new length value or ignore it; is a pulse period of exactly `t == 8` eligible for sweep updates; and what exact bit 5 value does `$4015` read back across consecutive `$4015` reads given the 2A03's internal data bus?

## Why it matters

These three micro-architectural corner cases represent direct divergences between Mesen2, ares, and internal-bus hardware descriptions that can be observed by cycle-exact diagnostic ROMs (`AccuracyCoin`, `len_reload_timing`, open-bus tests).

## What the references say

1. **Halted length reload coincidence:** Mesen2 (`b9fa69dd`: `Core/NES/APU/ApuLengthCounter.h:30-35, 77-86`) commits a pending length-counter reload after the half-frame clock iff `_counter == _previousValue` — meaning both a zero counter and a nonzero halted counter (neither of which decremented) accept the reload. ares (`f14ca405`: `ares/fc/apu/length.cpp:11-15`) commits the delayed reload only when `counter == 0`, ignoring reloads on a nonzero halted counter.
2. **Pulse sweep `t == 8` update boundary:** Mesen2 (`Core/NES/APU/SquareChannel.h:183`) allows a sweep period update when `_realPeriod >= 8` (matching the `< 8` muting threshold), whereas ares (`ares/fc/apu/sweep.cpp:15`) tests `pulsePeriod > 8` (preventing sweep updates at `t == 8`).
3. **`$4015` bit-5 internal open bus:** Because `$4015` resides inside the 2A03 die, reading `$4015` does not update the external data bus (`b9fa69dd`: `Core/NES/NesMemoryManager.cpp:133`, `f14ca405`: `ares/fc/cpu/timing.cpp:7`), and hardware supplies bit 5 from the CPU's internal data bus (which retains the last internal/external bus value). Mesen2 tracks `_internalOpenBus` in `OpenBusHandler::SetOpenBus` (`OpenBusHandler.h:37-44`), but `OpenBusHandler::GetInternalOpenBus` (`OpenBusHandler.h:32-35`) returns `_externalOpenBus` instead of `_internalOpenBus`.

## How it could be settled

Visual 2A03 simulation and `RP2A03G`/`RP2A07` test ROMs probing (a) `$4003` write on a half-frame tick with halt=1 and nonzero length, (b) sweep update from `t = 8` with negate=0 and shift=1, and (c) consecutive `$4015` reads after driving bit 5 differently on external vs internal cycles.

## Current implementation choice

Follow Mesen2's length-counter rule (`counter == previous_value`, so nonzero halted reloads commit) and sweep rule (`period >= 8` eligible for update). For `$4015` bit 5, follow hardware / `S-NES-SYS` internal-bus semantics: `top-apu` returns bits `7, 6, 4..0` and leaves bit 5 undriven so `S-NES-SYS` merges bit 5 from the CPU internal open-bus latch without modifying the external data bus latch.
