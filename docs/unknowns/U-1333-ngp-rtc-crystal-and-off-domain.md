---
system: ngp
component: "RTC clock domain"
question: "Is the RTC oscillator 32.768 kHz on each board, and what advances or wakes the system in HALT, STOP and while off?"
impact: medium
impact_note: "alarm wake, time replay and RTC phase"
---
# U-1333 — RTC clock domain

## Question

Is the RTC oscillator 32.768 kHz on each board, and what advances or wakes the system in HALT, STOP and while off?

## Why it matters

A scheduler can preserve exact RTC phase only when its input clock and relevant power gates are defined. A powered-off alarm must remain distinct from an in-game IRQ.

## What the references say

SNK System Call documents operating and powered-off alarms and SNK System Work documents startup flags. The TMP95C061 manual §3.3 gives generic HALT subsystem behavior. ares `cpu/rtc.cpp:1–45` counts elapsed CPU-thread master clocks, and MAME `ngp.cpp:710–711,804–820` uses a one-second timer and host time on load. The console backup battery is reported to sustain clock/settings, but these sources provide no measured oscillator frequency or gating waveform. The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

Measure the RTC oscillator and alarm signal with the CPU running, halted, stopped and powered off. Repeat using main power with and without coin cell and test pending alarm delivery at wake.

## Current implementation choice

Use a separately serialized RTC phase, the proposed 12,288,000 tick grid and guest-backed clock/alarms. Treat 32.768 kHz as the board-clock candidate pending measurement.

See also [U-1316](U-1316-ngp-standby.md) and [U-1322](U-1322-ngp-rtc-alarm.md).

**RTC1 update (2026-12-17).** Off time is an explicit session input
(`rtc::Inputs`): whole seconds spent off advance the retained calendar through
the same run gate and minute matches, and the fractional phase comes from the
profile. The machine records policy, seed, off seconds, start phase, start
calendar and the profile hash in its identity. No host clock reaches the
core. How the backup oscillator behaves while the console is off, and the wake
timing of a powered-off alarm, remain open.
