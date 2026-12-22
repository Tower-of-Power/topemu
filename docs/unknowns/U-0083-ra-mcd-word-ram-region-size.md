---
system: mcd
component: achievements / memory map
question: "Settled for `rcheevos` `v12.5.0` (2026-12-18, #1230): maps 128 KiB at `$090000..$0AFFFF` (PR #418 rationale unstated); expose live Main-CPU `$200000..$21FFFF` window across 2M/1M switches (`offset ^ 1`)."
impact: low
impact_note: "affects only sets that read Word RAM"
---
# U-0083 — RetroAchievements: Sega CD Word RAM region size and mode switches

- System: `mcd`
- Component: achievements / memory map
- Status: **Settled for `rcheevos` `v12.5.0` contract** (2026-12-18, E10.1-R1 / #1230; upstream PR `#418` rationale unstated)
- Impact: **low** — affects only sets that read Word RAM

## Question

Why does `rcheevos` map a 128 KiB Word RAM region for Sega CD when Word RAM is 256 KiB, and how should the mapping behave across 2M/1M Word RAM mode switches?

## Settled answer (2026-12-18)

### 1. Region size in `rcheevos` `v12.5.0`

`RetroAchievements/rcheevos` `v12.5.0` (`1433173220a7eaede6a9ed7a18e94117be1821e0`, `src/rcheevos/consoleinfo.c:856–861`) defines exactly **128 KiB** (`0x20000` bytes) for Sega CD Word RAM:

```c
{ 0x000000U, 0x00FFFFU, 0x00FF0000U, RC_MEMORY_TYPE_SYSTEM_RAM, "68000 RAM" },
{ 0x010000U, 0x08FFFFU, 0x80020000U, RC_MEMORY_TYPE_SYSTEM_RAM, "CD PRG RAM" }, /* normally banked into $020000-$03FFFF */
{ 0x090000U, 0x0AFFFFU, 0x00200000U, RC_MEMORY_TYPE_SYSTEM_RAM, "CD WORD RAM" }
```

The total mapped size asserted by `test/rcheevos/test_consoleinfo.c:188` is `0x0B0000` (`0x10000 + 0x80000 + 0x20000`). The upper 128 KiB (`$220000..$23FFFF` in 2M mode) is **not** exposed to RetroAchievements in `v12.5.0`.

**Why 128 KiB instead of 256 KiB (evidence vs inference):**
- **Fact:** PR `#418` (merge commit `022ac70cff6cf60c8957de63d6297998904a6f05`, merged 2025-04-11) shipped with an **empty description and zero review comments**, citing `https://en.wikibooks.org/wiki/Genesis_Programming/68K_Memory_map/`. The PR author's exact reasoning is **not recorded**.
- **Fact:** In `rc_libretro.c:567–636`, `rc_libretro_memory_init_from_memory_map` caps each region at `end_address - start_address + 1` (`0x20000`). Therefore, even though Genesis Plus GX (`libretro/libretro.c:2745`) publishes a `len = 0x40000` (256 KiB) descriptor at `0x200000`, `rcheevos` truncates it to the lower **128 KiB** (`$200000..$21FFFF`).
- **Inference (not confirmed by PR author):** `$200000..$21FFFF` (128 KiB) is the exact minimum window guaranteed to be mapped to the Main 68000 in **both** 2M mode (where `$200000..$23FFFF` is mapped) and 1M mode (where only a single 128 KiB bank is mapped at `$200000..$21FFFF`). It is equally possible the table author simply entered the 1M-mode window size (`0x20000`) instead of `0x40000`.

### 2. Behaviour across 2M / 1M Word RAM mode switches

- **2M mode (`MEM_MODE` bit 2 = 0):** Expose the lower 128 KiB of 2M Word RAM (`$200000..$21FFFF`, byte-swapped per `U-0082`: `offset ^ 1`).
- **1M mode (`MEM_MODE` bit 2 = 1):** Expose the 128 KiB bank (Bank 0 or Bank 1, per the `RET` bit) **currently mapped to the Main 68000 at `$200000..$21FFFF`** (byte-swapped `offset ^ 1`).
- **Reference-emulator quirk noted:** In `libretro/Genesis-Plus-GX` (`core/cd_hw/scd.c:741–790`), switching 2M→1M de-interleaves `scd.word_ram_2M` into `scd.word_ram[0]` and `scd.word_ram[1]`, and only re-interleaves on 1M→2M. Because GPGX's `set_memory_maps` (`libretro/libretro.c:2745`) points statically at `scd.word_ram_2M`, GPGX actually exposes a **stale** pre-switch `word_ram_2M` buffer while the game stays in 1M mode. Similarly, `irixxxx/picodrive` (`platform/libretro/libretro.c:1449–1467`) does not expose Word RAM in `set_memory_maps` at all. TopEmu's `AchievementMemory` tracks the live Main-CPU `$200000..$21FFFF` view rather than replicating GPGX's stale buffer quirk; if a published Sega CD set is later found to depend on stale `word_ram_2M` during 1M mode, file a follow-up unknown or registered note.

## Why it matters

RetroAchievements compatibility (E10.1): our memory exposure must match the `0x0B0000`-byte layout expected by `rcheevos` `v12.5.0`.

## What the references say

- **`RetroAchievements/rcheevos` `v12.5.0` (`1433173220a7eaede6a9ed7a18e94117be1821e0`)**: `src/rcheevos/consoleinfo.c:856–861`, `test/rcheevos/test_consoleinfo.c:188`, `src/rc_libretro.c:567–636`, PR `#418` (`022ac70cff6cf60c8957de63d6297998904a6f05`, 2025-04-11, empty body) (`official` for `rcheevos`).
- **`libretro/Genesis-Plus-GX` (`51348f65738b0c75f4b8b4488fbc67645e3769af`)**: `libretro/libretro.c:2733–2752` (publishes `len = 0x40000` at `0x200000`), `core/cd_hw/scd.c:741–790` (`word_ram_switch` de-interleaves/re-interleaves between `word_ram_2M` and `word_ram[0]/[1]`) (`single-source`).
- **`irixxxx/picodrive` (`6750f1462ce967458d2769d9c656d8bf3ea5b951`)**: `platform/libretro/libretro.c:1449–1467` (omits Word RAM from `set_memory_maps`), `pico/cd/memory.c:406–422` (`wram_2M_to_1M` / `wram_1M_to_2M`) (`single-source`).
- **TopEmu**: `docs/adr/0006-frontend-core-contract-and-video-backends.md` §1.5, §7; `docs/adr/0022-retroachievements.md` §4.

## How it could be settled (if upstream changes)

If a future `rcheevos` release expands `RC_CONSOLE_SEGA_CD` Word RAM from `0x090000..$0AFFFF` (128 KiB) to 256 KiB, update `top-session`'s `AchievementMemory` implementation and `crates/top-rcheevos/tests/` when bumping the vendored `rcheevos` tag.

## Current implementation choice

Per ADR-0022 §4: expose 128 KiB at RA `$090000..$0AFFFF` reflecting the live Main-CPU `$200000..$21FFFF` Word RAM window (`offset ^ 1` swizzled per `U-0082`) across both 2M and 1M modes.
