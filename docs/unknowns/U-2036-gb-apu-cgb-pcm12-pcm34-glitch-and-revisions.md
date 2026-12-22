---
system: gb
component: "CGB PCM12/PCM34 & rev quirks"
question: "What are the exact T-cycle bitmasks for CGB-0..C PCM12/PCM34 read glitches, the CGB-D/E phantom duty step on trigger, and the CGB-D/E double-speed delayed envelope tick?"
impact: low
impact_note: "cycle-exact SameSuite PCM12/PCM34 tests across CGB revisions"
filed_from: "[Game Boy APU spec and M-GB × M-GBA cross-plan contract](../../crates/top-gb-apu/src/lib.rs) (issues #759 and #462) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2036 — CGB PCM12/PCM34 read glitch masks, CGB-D/E phantom duty step, and delayed envelope

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy APU specification (`crates/top-gb-apu/src/lib.rs`), R-APU #759, M-GB epic #742

## Question

What are the exact hardware timing windows and bit-mask rules for the `PCM12` (`$FF76`) and `PCM34` (`$FF77`) read glitches on CGB-0 through CGB-C (including CGB-0 instance-specific anomalies), the CGB-D/E trigger phantom duty step, and the CGB-D/E double-speed 4 T-cycle envelope tick delay?

## Why it matters

`SameSuite` APU tests read `PCM12` and `PCM34` on specific cycles to inspect channel transitions; distinguishing CGB-0/A/B/C from CGB-D/E requires knowing when a read observes a glitched bitwise AND versus clean channel outputs.

## What the references say

SameBoy (`ea667ad7`: `Core/memory.c:637–646`, `Core/apu.c:544–595, 732–745, 991–993, 1072–1074, 1901–1925`, `Core/timing.c:304–306, 474`) applies transient `pcm_mask` bitmasks on CGB-0 through CGB-C during coincident envelope/edge updates (noting CGB-0 CH2 transitions are instance-specific and non-deterministic), models a 4 T-cycle delayed envelope tick in double speed on CGB-D/E, and models a phantom duty-step increment on CH1/CH2 trigger on CGB-D/E when `NRx4` bit 2 is clear and countdown bit 10 is zero (marking the schematic mechanism TODO). Pan Docs (`728441ad`: `src/Audio_details.md:50–60`), mGBA (`568c431e`: `src/gb/io.c:586–600`), and ares (`f14ca405`: `ares/gb/apu/io.cpp:2–16`) return clean channel samples on all CGB revisions without glitch masks. Gambatte (`c29be25d`: `libgambatte/src/gambatte-memory.cpp:649–695`) does not implement `PCM12`/`PCM34`.

## How it could be settled

Running `SameSuite` `apu/` tests plus targeted `PCM12`/`PCM34` cycle sweeps across multiple specimens of CGB-0, CGB-A, CGB-B, CGB-C, CGB-D, and CGB-E in both normal and double speed.

## Current implementation choice

SameBoy's revision-specific `PCM12`/`PCM34` glitch masks (`Cgb0..CgbC`), clean readback (`CgbD`, `CgbE`, `AgbGbHost`), CGB-D/E phantom duty step, and CGB-D/E double-speed delayed envelope tick are adopted as the `single-source (SameBoy)` contract.
