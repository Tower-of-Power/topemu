---
system: gb
component: "Super Game Boy (ICD2)"
question: "What are the exact hardware rules for malformed `JOYP` packet pulses/stop bit `1`, `$6003[5:4]` mode `2` (`MLT_REQ`), and calibrated SNES cartridge-pin (31/62) analog audio mix gain and filtering?"
impact: medium
impact_note: "Fast packet senders, multiplayer edge cases, and GB+SPC audio balance"
filed_from: "[Super Game Boy (ICD2) spec](../../crates/top-core/src/gb/sgb.rs) (issue #780) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2075 — SGB JOYP packet error edges, MLT_REQ code 2, and SNES cartridge-pin analog audio mix

- System — `gb`
- Impact — medium
- Source keys and contract — Super Game Boy (ICD2) specification (`crates/top-core/src/gb/sgb.rs`), R-SGB #780, M-GB epic #742, ADR-0025 §9

## Question

On real SGB1 and SGB2 hardware, (1) what is the minimum reliable `JOYP` pulse/space width below 2 M-cycles, what happens if the 129th bit (stop bit) is `1` (`$10`) instead of `0` (`$20`), and does a malformed consecutive pulse abort cleanly without corrupting `$7000–$700F` or `$6002`; (2) how does ICD2 `$6003` bits 5–4 = `10` (binary `2`, three-player encoding) mask or increment the active player index; and (3) what are the calibrated analog mix gain, DC offset, and filter cutoff of SNES cartridge audio input pins 31 (Left) and 62 (Right) relative to the SNES S-APU / S-DSP?

## Why it matters

Fast packet senders, multiplayer titles (such as *Gamera*), edge-case `MLT_REQ` probes, and SGB games mixing GB PSG with SNES `SOUND` / `SOU_TRN` audio depend on exact packet framing, multiplayer counter transitions, and balanced stereo mixing.

## What the references say

For packet framing, `ares` (`f14ca4059b`, `ares/sfc/coprocessor/icd/interface.cpp:44-94`) requires `$00` start, alternating `$10`/`$20` bit pulses separated by `$30` spaces, aborts on consecutive non-idle pulses, and latches `$6002.0` (packet ready) only on a `0` (`$20`) stop bit (single-source (ares)); `SameBoy` (`ea667ad79a`, `Core/sgb.c:429-504`) commits bits on `$30` transitions and accepts either stop bit in HLE; `mGBA` (`568c431e0d`, `src/gb/io.c:114-152`) advances the bit index on `$30` and dispatches after bit 127 when a `$20` pulse arrives. `Pan Docs` (`728441ad54`, `SGB_Command_Packet.md:14-18`) cites `sgb-speedtest` showing pulses/spaces down to 2 M-cycles work on hardware (hw-measured), with 5/15 M-cycles recommended. For multiplayer `$6003` bits 5–4, `sgb-mlt-test` (hw-measured) established rising-`P15` stepping even while `P14 = 0` (`SGB_Command_Multiplayer.md:45-48`); `ares` `interface.cpp:25-28` masks the player index with `0/1/3/3` (marking code `2` unverified), while `ares` `io.cpp:47-51` contains a bitwise-complement defect (`~0 / ~1 / ~3`), and `SameBoy` (`Core/sgb.c:383-388`) models an extra glitch increment for `MLT_REQ` code `2`. For audio, SNES pins 31/62 analog-mix `SO1`/`SO2` into the SNES output stage (`Fullsnes`), whereas `ares` (`ares/gb/apu/apu.cpp:17-20`, `icd.cpp:83`) routes the GB APU as an independent float stream at half the divided GB clock with a 20 Hz HPF and no calibrated cartridge-pin gain curve.

## How it could be settled

Run a GB-side test ROM on retail SGB1 and SGB2 sending stop-bit `1` packets, back-to-back non-`$30` pulses, 1 M-cycle pulses, and `MLT_REQ` / `$6003` mode `2` transitions while capturing `$6002`/`$7000–$700F`/`JOYP`; separately, capture simultaneous GB APU and SNES S-APU reference tones from the SNES AV multi-out to measure relative gain and frequency response across pins 31/62.

## Current implementation choice

Follow `ares`'s `interface.cpp` packet state machine (strict `0` stop bit, abort on missing `$30` separator), `sgb-mlt-test` / `Pan Docs` / `ares` `JOYP` multiplayer masking (`0 / 1 / 3 / 3`, rejecting the inverted mask in `ares` `io.cpp`), and ADR-0025 §9's timestamped native integer stereo spans handed to the SNES audio mixer.
