---
system: wswan
component: "Sound"
question: "What do bits 0, 2, 3 and 4 of the sound test port 0x95 do?"
impact: low
impact_note: "only test programs are known to write the port"
filed_from: "[top-wswan](../../crates/top-wswan/src/sound/unit.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4379 — Bits of the sound test port

**Question** — What do bits 0, 2, 3 and 4 of the sound test port 0x95 do?

**Why it matters** — A program that sets them would sound different here.

**What the references say** — The WSdev wiki ("Sound", https://ws.nesdev.org/wiki/Sound, single-source) lists the port as a test register.

**What the reference emulator does** — `single-source (Mesen2)`. It names bit 0 as a hold of the channels and bits 2 and 3 as a hold of the noise register, keeps both, and applies neither. Bit 4 is marked as open. Bits 1, 5, 6 and 7 work, and its author notes that 6 and 7 need a review `ref: Mesen2@b9fa69dd:Core/WS/APU/WsApu.cpp:77-85`, `ref: Mesen2@b9fa69dd:Core/WS/APU/WsApu.cpp:361-371`.

**How it could be settled** — A test program that sets one bit at a time and reads the output ports 0x96-0x9B and the noise register 0x92.

**Current implementation choice** — The port keeps all eight bits. Bits 1, 5, 6 and 7 work as in the reference, and the others do nothing.
