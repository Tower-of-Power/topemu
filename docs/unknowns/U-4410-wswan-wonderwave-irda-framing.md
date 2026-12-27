---
system: wswan
component: "WonderWave (SWJ-7AC001)"
question: "What internal IC, baud-rate range, half-duplex echo suppression, and PocketStation packet framing does the WonderWave IrDA adapter use?"
impact: medium
impact_note: "blocks accurate WonderWave IR link and PocketStation cross-play emulation"
filed_from: "[WonderSwan accessories research](../research/wswan/accessories.md) (epic #2951)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4410 — WonderWave IrDA bridge hardware and PocketStation framing

- **Question** — What bridge IC or microcontroller sits inside the WonderWave (`SWJ-7AC001`), does it support 38,400 bps or only 9,600 bps, how does it handle half-duplex IR optical echo and TX/RX turnaround on the EXT UART lines, and what application-layer framing do Bandai's PocketStation crossover titles expect?
- **Why it matters** — Modelling WonderWave as a naïve full-duplex UART loopback or raw byte pipe would misrepresent optical echo, turnaround latency, and framing expected by *Digital Partner*, *SD Gundam G Generation Gather Beat*, *Tag Tamers*, *D-1 Tamers*, and WonderWitch IrDA transfers.
- **What the references say** — WSdev ("WonderWave", rev 45, `single-source`) states only that the adapter is a bi-directional 9,600 bps converter between IrDA and the console's EXT UART, citing WonderWitch note `waza035`. Community teardown posts on yAronet (`single-source`) note a small surface-mount PCB connected to EXT power and serial pins, without publishing a schematic or IC part number. `psx-spx` (`single-source`) documents the PocketStation's raw IR registers (`0C800000h`, `0C800004h`, `INT_INPUT.12`) and notes that PocketStation titles implement IR framing in software rather than BIOS. Mesen2 (`b9fa69dd`), ares (`99a40a48`), MAME (`43299ee9`), Mednafen/Beetle (`77d26500`), and MiSTer (`c964245d`) do not emulate WonderWave.
- **How it could be settled** — Photograph and trace the `SWJ-7AC001` PCB to identify its IC(s) and electrical wiring to EXT pins 1–4. Capture EXT `MOSI`/`MISO` and an IR photodiode trace simultaneously during a 9,600 bps transfer (both WonderWave-to-WonderWave and WonderWave-to-PocketStation with *Digital Partner* or *Gather Beat*), and test whether 38,400 bps passes through.
- **Current implementation choice** — Not implemented. The WonderSwan serial port models only the wired console-to-console cable (`LINK1`) and leaves WonderWave unimplemented until hardware captures exist.
