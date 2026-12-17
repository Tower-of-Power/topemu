# U-1332 — Power retention

## Question

What exact B6/HALT sequence completes shutdown and what RAM domains survive battery and switch transitions?

## Why it matters

A host-side early exit can drop BIOS writes or a title save. The board may retain more bytes than SNK guarantees to user software.

## What the references say

SNK System Work guarantees $004000–$005FFF on valid resume and documents battery requirements. The inspected BIOSes write $50/$05 to $B6 around off/on, and change $6C7A around wake, in headless MAME. ares `cpu/cpu.cpp:18–33,43–98` and `apu/apu.cpp:10–25` retain main and sound RAM. MAME `ngp.cpp:731–742,799–837` writes main RAM and first $20 board I/O bytes, and chooses a different relaunch PC. The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

Fill work and sound RAM with distinguishable sentinels. Save, power-cycle, swap carts, remove main cells and remove the backup cell separately. Capture $B6, clock and rail transitions and inspect the first RAM reads after wake.

## Current implementation choice

Keep an opaque console profile with main and sound RAM plus RTC. Let firmware own the resume decision and persist after guest shutdown has reached its wait state.

See also [U-1316](U-1316-ngp-standby.md) and [U-1322](U-1322-ngp-rtc-alarm.md).
