# U-0082 — RetroAchievements: byte order of Mega Drive memory in existing achievement sets

- System: `all`
- Component: achievements / memory map
- Impact: **medium** — wrong order silently breaks every existing set for MD/32X/MCD

## Question

Which byte order inside 16-bit words were existing Mega Drive (and 32X / Mega CD) achievement sets authored against, as exposed by the emulators RetroAchievements approved (rcheevos memory map)?

## Why it matters

RetroAchievements compatibility (E10.1): our memory exposure must match what existing sets expect.

## What the references say

rcheevos console memory-map tables (to read and cite), approved emulators' memory exposure; nothing verified yet (ADR-0006 §7, R8). Source: `docs/adr/0006-frontend-core-contract-and-video-backends.md` §7 (revision 2).

## How it could be settled

P9 (ADR-0006): stub core exposing asymmetric byte patterns, compared against the rcheevos tooling and a few published sets.

## Current implementation choice

F6b (frontend plan 3.1, `crates/top-libretro/src/ffi/memory.rs`), not yet
checked against rcheevos or a published set:

- `SET_MEMORY_MAPS` lists two descriptors. Work RAM: `start` `$FF0000`,
  `len` `$10000`, `select` 0, flags `SYSTEM_RAM | BIGENDIAN`, bytes in guest
  order (offset 0 is the byte at `$FF0000`, the high byte of the first
  word), the blank address space. Save RAM, when the cartridge keeps any:
  the bytes of the save file, flags `SAVE_RAM`, in its own address space
  `SRAM` from 0, because on most boards those bytes have no single 68000
  address (an odd-lane SRAM packs every other byte).
- `retro_get_memory_data` gives the same two buffers for
  `RETRO_MEMORY_SYSTEM_RAM` and `RETRO_MEMORY_SAVE_RAM`.
- Sound RAM (`MdMemoryRegion::SoundRam`) has no mirror in `top-libretro`: it is
  neither a `RETRO_MEMORY_*` id nor part of ADR-0006 §1.5's MD memory layout
  (`NativeSession::import_ram` still accepts it for the debugger).

Whether rcheevos finds "cartridge RAM" in that `SRAM` space, and which byte
order existing sets expect, is what P9 / F16 and E10.1 must settle.
