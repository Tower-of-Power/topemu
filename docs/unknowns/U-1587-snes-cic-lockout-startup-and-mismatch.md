---
system: snes
component: "CIC lockout"
question: "What is the exact `/RESET` release delay on matched `F411`/`F413` boot and mismatch lock latency when CIC lockout emulation is added after Milestone 1?"
impact: low
impact_note: "matched-CIC profile admitted in M1 (D11); informs future lockout emulation."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1587 — CIC lockout startup timing and mismatch reset latency

- System — `snes`
- Impact — low
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651 (D11)

## Question

What is the exact delay from power-on or Reset button release until a matched `F411`/`D411` or `F413`/`D413` CIC pair deasserts `/RESET`, how quickly does a mismatched or missing key lock `/RESET` low, and do any cartridges observe CIC state beyond `/RESET` (such as SA-1 / S-DD1 / Super FX key-hosted lockout lines)?

## Why it matters

Milestone 1 admits a matched-CIC profile and explicitly defers lockout microcontroller emulation (D11). Recording the exact reset timing and mismatch symptoms now prevents accidental coupling when CIC emulation or region-mismatch diagnostics are added later.

## What the references say

- Fullsnes and SNESdev documentation describe `F411`/`F413` (console lock, `3.072 MHz`) exchanging a continuous polynomial stream with `D411`/`D413` (cartridge key) and asserting `/RESET` continuously low on mismatch or missing key, resulting in a solid power LED and permanent blank screen with no CPU execution (`hw-measured` / `official` behaviour).
- Neither Mesen2 (`20ba206`) nor ares (`f14ca40`) emulates the 4-bit CIC microcontroller handshake; both assume a matched CIC and begin CPU execution after the ~186-master-clock startup delay.

## How it could be settled

Capture `VCC`, `CIC_CLK`, `CIC_DATA0`, `CIC_DATA1`, and `/RESET` with a logic analyser on an NTSC `F411` and PAL `F413` console booting matched, mismatched, and keyless cartridges.

## Current implementation choice

Admit the matched-CIC profile in Milestone 1 (D11), with lockout microcontroller emulation declared deferred. Software region checks via `$213F.4` and field timing execute normally.
