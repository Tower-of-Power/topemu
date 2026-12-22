---
system: nes
component: "FDS BIOS SHA-256 & DRAM refresh"
question: "What are owner-verified SHA-256 digests for `RP2C33-01` and `RP2C33A-02`, and does any title hit early `M5M4416P` DRAM-refresh watchdog differences?"
impact: low
impact_note: "uniform SHA-256 `Slot::FdsBios` catalogue and early-board refresh fidelity"
filed_from: "Famicom Disk System research (#853)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1168 — FDS BIOS SHA-256 catalogue (`RP2C33-01` / `RP2C33A-02`) and early `RP2C33` DRAM-refresh differences

- System — `nes`
- Impact — low
- Source keys and contract — Famicom Disk System (`crates/top-cart/src/nes/fds.rs`), S-NES-FDS #853, M-NES epic #353

## Question

What are the exact owner-verified SHA-256 digests for the `RP2C33-01` (`CRC32 1c7ae5d5`, `SHA-1 af5af53f66982e749643fdf8b2acbb7d4d3ed229`) and Sharp Twin Famicom `RP2C33A-02` (`CRC32 4df24a6c`, `SHA-1 e4e41472c454f928e53eb10e0509bf7d1146ecc1`) retail BIOS dumps, and does any retail or homebrew FDS title depend on early `RP2C33` DRAM-refresh watchdog behaviour (`M5M4416P` boards) that changed in `RP2C33A`?

## Why it matters

`Slot::FdsBios` verifies user-supplied BIOS files strictly by cryptographic hash and binds `fds_bios_sha256` into machine identity (`ADR-0029` §1.4 & §7.1); completing SHA-256 catalogue rows alongside SHA-1 allows uniform SHA-256 verification across all three retail BIOS revisions, while clarifying DRAM-refresh behaviour confirms whether `RP2C33` vs `RP2C33A` needs distinct hardware sub-profiles.

## What the references say

`RP2C33A-01A` (`disksys.rom`, `8,192` B) has cross-verified CRC32 (`5e607dcf`), SHA-1 (`57fe1bdee955bb48d357e463ccbf129496930b62`), and SHA-256 (`99c18490ed9002d9c6d999b9d8d15be5c051bdfa7cc7e73318053c9a994b0178`). MAME (`src/mame/nintendo/nes.cpp`) publishes exact `8,192`-byte CRC32 and SHA-1 digests for `rp2c33-01.bin` and `rp2c33a-02.bin` (without SHA-256). Neither Mesen2 (`b9fa69dd`: `Core/Shared/FirmwareHelper.h:277-293`) nor ares (`f14ca405`) hashes BIOS revisions or models `M5M4416P` DRAM refresh failures. NESdev Wiki notes that early `HVC-023` boards using `M5M4416P` DRAM had stricter refresh-window requirements than later `RP2C33A` units.

## How it could be settled

Hash verified owner dumps matching the MAME SHA-1 digests of `RP2C33-01` and `RP2C33A-02` to record their SHA-256 digests in `Slot::FdsBios` (never committing BIOS bytes), and audit BIOS `Delay131` / refresh-watchdog usage on early `HVC-023` hardware.

## Current implementation choice

Catalogue `RP2C33A-01A` by full SHA-256 + SHA-1 (`auto #1`), identify `RP2C33-01` (`auto #2`) and `RP2C33A-02` (`explicit`) by verified SHA-1 + exact `8,192`-byte length while always binding the loaded file's runtime SHA-256 into machine identity, and treat `32 KiB` PRG-RAM as non-decaying deterministic RAM until DRAM-refresh failures are measured on hardware.
