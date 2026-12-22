---
system: 32xcd
component: achievements
question: "Settled (2026-12-18, #1230): uses `RC_CONSOLE_SEGA_CD` (`9`), 512-byte track-1 sector-0 MD5 hash, and Sega CD memory map (no 32X SDRAM in console 9)."
impact: low
impact_note: needed for correct hashing/identification
---
# U-0084 — RetroAchievements: console id for 32X CD titles

- System: `32xcd`
- Component: achievements
- Status: **Settled** (2026-12-18, E10.1-R1 / #1230)
- Impact: **low** — needed for correct hashing/identification

## Question

Which RetroAchievements console id (32X or Sega CD) and which hashing method apply to 32X CD titles?

## Settled answer (2026-12-18)

**32X CD titles use `RC_CONSOLE_SEGA_CD` (`9`), standard Sega CD disc hashing, and the standard Sega CD memory map in `rcheevos` `v12.5.0`.**

1. **Console ID:** `RC_CONSOLE_SEGA_CD = 9` (`include/rc_consoles.h:24`). There is **no** separate 32X CD console ID anywhere in `rcheevos` `v12.5.0` (`1433173220a7eaede6a9ed7a18e94117be1821e0`).
2. **Hashing method:** `rc_hash_sega_cd` (`src/rhash/hash.c:971–975`, `src/rhash/hash_disc.c:1191–1216`):
   - Opens track 1 and reads the first **512 bytes** of sector 0 (volume + ROM header).
   - Verifies the first 16 bytes match `"SEGADISCSYSTEM  "` (or `"SEGA SEGASATURN "`, verbatim from `hash_disc.c:1211–1212` because `rc_hash_sega_cd` is shared with `RC_CONSOLE_SATURN` in `hash.c:971–976`).
   - Computes the MD5 hash of those 512 bytes.
   - Multi-disc `.m3u` playlists use `rc_hash_generate_from_playlist`.
   - It does **not** use `RC_CONSOLE_SEGA_32X` (`10`) whole-file MD5 hashing (`hash.c:831–835`).
3. **Memory map:** Same 3-region table as Sega CD (`src/rcheevos/consoleinfo.c:856–861`, total `0x0B0000` bytes):
   - `$000000..$00FFFF`: 64 KiB 68000 RAM (real `$00FF0000`, `offset ^ 1` per `U-0082`)
   - `$010000..$08FFFF`: 512 KiB CD PRG RAM (real `$80020000`, `offset ^ 1` per `U-0082`)
   - `$090000..$0AFFFF`: 128 KiB CD Word RAM (real `$00200000`, `offset ^ 1` per `U-0082`, live Main-CPU window per `U-0083`)
   - 32X SDRAM (`$06000000`) is **not** mapped in console `9` in `v12.5.0`.

## Why it matters

RetroAchievements compatibility (E10.1): assigning `RC_CONSOLE_SEGA_32X` (`10`) to a 32X CD disc would fail hashing and expose the wrong memory map.

## What the references say

- **`RetroAchievements/rcheevos` `v12.5.0` (`1433173220a7eaede6a9ed7a18e94117be1821e0`)**:
  - `include/rc_consoles.h:14–102` — defines `RC_CONSOLE_SEGA_CD = 9` and `RC_CONSOLE_SEGA_32X = 10`, with no `32X CD` console entry (`official` for `rcheevos`).
  - `src/rhash/hash.c:831–835, 971–976` and `src/rhash/hash_disc.c:1191–1216` — disc hashing routes to `rc_hash_sega_cd` (first 512 bytes of track 1 sector 0) (`official` for `rcheevos`).
  - `src/rcheevos/consoleinfo.c:856–861` — Sega CD memory map (`official` for `rcheevos`).
- **`RetroAchievements/docs` (`378013658b66fa80239776edee0b09e72f7e2f2d`)**: `docs/developer-docs/devjam/7-segacd-32x.md` — lists only Sega CD (system 9) and Sega 32X (system 10) as eligible consoles; `docs/developer-docs/game-identification.md:186–190` — documents the 512-byte track-0 hash rule for Sega CD (`official`).
- **TopEmu**: `crates/top-core/src/x32cd/mod.rs:610` (independent of content hint); `docs/adr/0022-retroachievements.md` §4.

## How it could be settled (if upstream changes)

If RetroAchievements ever introduces a dedicated 32X CD console ID or expands console `9` with 32X SDRAM, update `AchievementConsole` and `crates/top-rcheevos/tests/` during the corresponding `rcheevos` version bump.

## Current implementation choice

Per ADR-0022 §4: map 32X CD sessions to `AchievementConsole::SegaCd` (`9`), hash track 1 sector 0 (first 512 bytes), and expose the Sega CD memory map.
