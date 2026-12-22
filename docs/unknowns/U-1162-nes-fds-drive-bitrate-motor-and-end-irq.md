---
system: nes
component: "FDS Quick Disk timing & motor"
question: "What are exact `149.333...`-cycle bit-rate phasing, motor spin-up/rewind latencies, and end-of-disk IRQ assertion on `HVC-022` / Twin Famicom?"
impact: high
impact_note: "load/NMI races (*Ai Senshi Nicol*) and end-of-disk IRQ (*Kosodate Gokko*)"
filed_from: "Famicom Disk System research (#853)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1162 — Quick Disk exact bit-rate phasing, motor spin-up/rewind latency, and end-of-disk IRQ edge

- System — `nes`
- Impact — high
- Source keys and contract — Famicom Disk System (`crates/top-cart/src/nes/fds.rs`), S-NES-FDS #853, M-NES epic #353

## Question

What is the exact `RP2C33` serial byte cadence (`1,792` master clocks = `149.333...` NTSC CPU cycles vs nominal `96.4 kbit/s` motor tolerance), what are the real mechanical motor spin-up, head-engagement, and rewind timings on `HVC-022` and Sharp Twin Famicom drives, and does reaching the physical end-of-head stop assert a Disk IRQ when `$4025.7 == 1`?

## Why it matters

Disk load races with PPU VBlank/NMI updates (such as *Ai Senshi Nicol* level 2-to-3 corruption at `151` cycles/byte), custom fast loaders, and disk copiers (*Kosodate Gokko* hanging without an end-of-disk IRQ) are directly sensitive to byte cadence and end-of-head signalling.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/FDS/Fds.cpp:272-293,356-376`) uses a `150`-CPU-cycle byte transfer period (`_delay = 149`, documenting that `151` cycles breaks *Ai Senshi Nicol*), a fixed `50,000`-CPU-cycle head startup delay from end-of-head, and clears `_motorOn = false` while asserting `IRQSource::FdsDisk` at end-of-side when `_diskIrqEnabled` is set (citing *Kosodate Gokko*). ares (`f14ca405`: `ares/fc/fds/drive.cpp:10-55`) uses `160` CPU cycles per byte, `1,600` cycles for motor power-up, proportional rewind at `16` cycles per byte offset, `960,000` cycles for disk insertion/change, and transitions into rewind at end-of-side without asserting Disk IRQ. NESdev Wiki hardware documentation notes nominal Mitsumi Quick Disk serial rate of `96.4 kbit/s` and `RP2C33` divider timing of `1,792` master clocks (`149.333...` CPU cycles per byte).

## How it could be settled

Logic-analyzer capture of the `HVC-022` `READ_DATA`, `MEDIA_SET`, `READY`, `MOTOR_ON`, and `/IRQ` pins on `HVC-023` during full-side reads and end-of-track hits, measuring exact M2 cycle intervals between consecutive byte-transfer IRQs and motor-on to ready latency.

## Current implementation choice

Adopt Mesen2 (`b9fa69dd`) as the deterministic `behaviour_epoch = 1` baseline: `150` CPU cycles per byte (`byte_delay = 149`), `50,000`-CPU-cycle startup delay from end-of-head, and clearing `motor_on` while asserting Disk IRQ (when `$4025.7 == 1`) on reaching end-of-side.
