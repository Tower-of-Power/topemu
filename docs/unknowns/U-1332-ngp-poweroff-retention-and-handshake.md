---
system: ngp
component: "Power retention"
question: "What exact B6/HALT sequence completes shutdown and what RAM domains survive battery and switch transitions?"
impact: high
impact_note: "reliable profile commits and wake-up"
---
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

A launch with retained RAM starts in BIOS system call 0 when `$6C7A` is
nonzero (#2175). The reset vector of both World images sets the clock to 1998
and bit 4 of `$6F83`, which asks for the setup. With the RAM retained past
that point, both images skip the setup and start the cartridge on Power. The
state of the CPU and I/O registers in a console that is switched off is not
measured. System call 0 replaces it. The retained state is work and shared
RAM, the clock and WDMOD at `$F0`, which all four stock images write while
they run. A start at the reset vector keeps the reset value `$80`, whose
watchdog period is shorter than the routine.

We compared the MCU registers `$00-$7F` of a running console with their reset
values on both World images, and read in the Color image which of them the
routine uses:

- The clock gear, the interrupt levels `$70-$7A`, the ADC start and the video
  interrupt enable are written by the routine before it needs them. It also
  sets the interrupt mask with `DI` and `EI`.
- The chip selects `$3C-$3F` and `$5C-$6B` and IIMC `$7B` are written again
  before the wait. The routine does not read the cartridge before that.
- The timers `$20-$28`, `$38` and `$48` and the serial port `$51-$53` also
  differ. The routine only clears bit 3 of `$20`.
- WDMOD `$6E` is the only one it depends on and does not set first.

Still open: what a real console does when the retained RAM is corrupt. `$6C7A`
is the only word the launch checks, so RAM that is damaged elsewhere also
starts in system call 0, and the firmware's own checks decide what follows.

See also [U-1316](U-1316-ngp-standby.md) and [U-1322](U-1322-ngp-rtc-alarm.md).

**RTC1 update (2026-12-17).** Version 1 of the board's off-path tracker
(`Shutdown`, chunk `NSDN`) records a BIOS `$50` write to `$B6` and a
following STOP-mode HALT in BIOS space. Powered-on operation is a BIOS `$05`
write since the last reset, so the initial battery wait cannot qualify. A
Power press while powered on is recorded as the shutdown request. A `$05`
write before the HALT cancels the sequence. The tracker reports and never
changes the guest. Completion of the retained range and the physical RAM
domains stay open, as does the per-firmware row.
