---
system: all
component: achievements / memory map
question: "Settled (2026-12-18, #1230): 68000 RAM, CD PRG RAM, and CD Word RAM are `offset ^ 1` word-swapped; Cart SRAM is linear; `rc_libretro.c` ignores `RETRO_MEMDESC_BIGENDIAN`. 32X SDRAM swizzle caveat pending live-set check."
impact: medium
impact_note: "wrong order silently breaks every existing set for MD/32X/MCD"
---
# U-0082 — RetroAchievements: byte order of Mega Drive memory in existing achievement sets

- System: `all`
- Component: achievements / memory map
- Status: **Settled** (2026-12-18, E10.1-R1 / #1230; 32X SH-2 SDRAM swizzle caveat noted below)
- Impact: **medium** — wrong order silently breaks every existing set for MD/32X/MCD

## Question

Which byte order inside 16-bit words were existing Mega Drive (and 32X / Mega CD) achievement sets authored against, as exposed by the emulators RetroAchievements approved (`rcheevos` memory map)?

## Settled answer (2026-12-18)

**68000 RAM, Sega CD PRG RAM, and Sega CD Word RAM are 16-bit word-swapped (`offset ^ 1`). Cartridge RAM (SRAM) is raw big-endian / unswapped linear byte order.**

Specifically, for `RetroAchievements/rcheevos` `v12.5.0` (`1433173220a7eaede6a9ed7a18e94117be1821e0`) and published RetroAchievements sets:

| Region | RA address range | Byte order expected by published RA sets | Confidence |
|---|---|---|---|
| MD / 32X / MCD 68000 Work RAM (`$FF0000..$FFFFFF`) | `$000000..$00FFFF` | **16-bit word-swapped (`offset ^ 1`)**: RA address `a` reads guest 68000 byte `$FF0000 + (a ^ 1)` (the low byte of a 16-bit word sits at the even offset, the high byte at the odd offset). | `consensus` (GPGX + `rcheevos#302`) |
| MD / 32X Cartridge RAM / SRAM | `$010000..$01FFFF` (MD), `$050000..$05FFFF` (32X) | **Raw big-endian / linear (unswapped)**: RA address `base + a` reads `sram[a]` directly with no `^ 1`. | `single-source` (Genesis Plus GX `sram.c`) |
| Sega CD PRG RAM (512 KiB) | `$010000..$08FFFF` | **16-bit word-swapped (`offset ^ 1`)** relative to 68000 big-endian addressing. | `consensus` (GPGX + `rcheevos#302`) |
| Sega CD Word RAM (lower 128 KiB, see `U-0083`) | `$090000..$0AFFFF` | **16-bit word-swapped (`offset ^ 1`)** relative to 68000 big-endian addressing. | `consensus` (GPGX + `rcheevos#302`) |
| 32X SDRAM (256 KiB, real `$06000000`) | `$010000..$04FFFF` (32X) | **Not settled here — verify against published 32X sets**: `rcheevos#243` noted PicoDrive did not expose 32X SDRAM yet when the region was added; confirm byte order before relying on it in `top-session`. | `unknown` (pending test against live 32X sets) |

### Interaction with `RETRO_MEMDESC_BIGENDIAN`, `rc_libretro.c`, and `memref.c`

1. **`rcheevos` `consoleinfo.c`** (`:620–624, :628–633, :856–861`) defines memory regions solely as flat `(start, end, real_address, type, description)` tuples with no endianness or swizzle field.
2. **`rcheevos` `rc_libretro.c`** (`:514–637`, `rc_libretro_memory_get_descriptor` and `rc_libretro_memory_init_from_memory_map`) **completely ignores both `desc->flags` (including `RETRO_MEMDESC_BIGENDIAN`) and `desc->addrspace`**. Setting `RETRO_MEMDESC_BIGENDIAN` does **not** cause `rcheevos` to byte-swap reads.
3. **`rcheevos` `memref.c`** (`:462–571, :612–677`) reads raw bytes via `rc_peek_value` in little-endian order; `RC_MEMSIZE_16_BITS_BE` / `24_BITS_BE` / `32_BITS_BE` are explicitly transformed after reading a plain little-endian word (`rc_memref_shared_sizes`). `rcheevos` PR `#592` fixed `rc_read_memory` on big-endian hosts so host endianness does not invert the byte stream.
4. **Side effect on `addrspace: "SRAM"`**: Because `rc_libretro_memory_get_descriptor` ignores `desc->addrspace`, TopEmu's `SaveRam` descriptor (`start: 0, addrspace: "SRAM"`) only matches `real_address: 0x000000` (Cartridge RAM) as long as no earlier descriptor covers `0x000000`. This must be covered by conformance tests in `crates/top-rcheevos/tests/`.

## Why it matters

RetroAchievements compatibility (E10.1): exposing raw big-endian 68000 RAM instead of `offset ^ 1` swizzled bytes silently breaks every published MD, 32X, and Sega CD achievement set.

## What the references say

- **`RetroAchievements/rcheevos` `v12.5.0` (`1433173220a7eaede6a9ed7a18e94117be1821e0`)**:
  - `src/rcheevos/consoleinfo.c:620–624` (MD), `:628–633` (32X), `:856–861` (Sega CD) — flat region tables, no endian flag (`official` for `rcheevos`).
  - `src/rc_libretro.c:514–637` — ignores `desc->flags` (`RETRO_MEMDESC_BIGENDIAN`) and `desc->addrspace` (`official` for `rcheevos`).
  - `src/rcheevos/memref.c:462–571, :612–677` — explicit `*_BE` transforms operate on little-endian reads of the raw buffer (`official` for `rcheevos`).
  - Issue `#302` (*"Address core memory swizzling (somehow)"*, open) — confirms Mega Drive / Sega CD / 32X achievement sets were authored against 2-byte swizzled (`addr ^ 1`) RAM leaked by little-endian reference cores, and notes BizHawk re-swizzles memory specifically to stay compatible with published RA sets (`consensus`).
  - PR `#592` (*"fix rc_read_memory byte order on big-endian hosts"*, closed) — confirms `rc_read_memory` assembles bytes in little-endian order on all hosts (`official` for `rcheevos`).
  - PR `#243` (*"fix real address of 32X extension RAM"*, closed) — notes PicoDrive did not yet expose `$06000000` when the 32X region entry was fixed (`official` for `rcheevos`).
- **`libretro/Genesis-Plus-GX` (`51348f65738b0c75f4b8b4488fbc67645e3769af`)**:
  - `core/macros.h:6–23` — on little-endian (`LSB_FIRST`) hosts, `READ_BYTE`/`WRITE_BYTE` index `(BASE)[(ADDR)^1]`, so `work_ram`, `scd.prg_ram`, and `scd.word_ram_2M` are stored 16-bit word-swapped (`single-source`).
  - `core/cart_hw/sram.c:260–278` — `sram_read_byte`/`sram_write_byte` access `sram.sram[address & 0xffff]` directly without `^ 1`, and word helpers use big-endian `READ_WORD`/`WRITE_WORD` (`single-source`).
  - `core/cd_hw/scd.c:52, 163, 196–380` — Sub-CPU and Main-CPU accesses to `scd.prg_ram` and `scd.word_ram` use `READ_BYTE`/`WRITE_BYTE` (`^ 1` on `LSB_FIRST`) (`single-source`).
- **TopEmu**: `docs/adr/0006-frontend-core-contract-and-video-backends.md` §1.5, §7 (R8); `docs/adr/0022-retroachievements.md` §4.

## How it could be settled (remaining caveat)

The MD / MCD / 32X 68000 RAM, CD PRG RAM, CD Word RAM, and MD/32X Cart SRAM rules are **settled**. Two remaining verification items belong to E10.1 implementation/conformance:
1. Run `crates/top-rcheevos/tests/` with asymmetric byte patterns across `$000000..$00FFFF` and Cart RAM, and verify against at least one published MD set in E10.1.
2. Verify 32X SH-2 SDRAM (`$06000000` → RA `$010000..$04FFFF`) byte order against a published 32X set that reads SDRAM.

## Current implementation choice

- **`top-core`:** unchanged — guest memory stays in native big-endian guest byte order.
- **`top-session` (`AchievementMemory`, ADR-0022 §2, §4):** apply `addr ^ 1` byte-swizzling on reads of 68000 Work RAM, CD PRG RAM, and CD Word RAM; leave Cartridge SRAM unswapped.
- **`top-libretro` (`crates/top-libretro/src/ffi/memory.rs:177–184`):** **known mismatch to fix in E10.1 follow-up** — currently exposes raw guest-order MD Work RAM with `RETRO_MEMDESC_BIGENDIAN`, which `rc_libretro.c` ignores. Follow-up must expose a swizzled mirror layout for RetroArch/RALibretro compatibility (and keep watching `rcheevos#302` if upstream ever introduces a swizzle flag).
