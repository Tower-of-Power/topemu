<!-- SPDX-License-Identifier: MPL-2.0 -->
# Spec — Mega CD internal backup RAM (M1b)

- System / chip: `mcd` / internal battery-backed backup RAM behind the gate array
- Status: draft (milestone M1b of the Mega CD plan)

This file is the implementation contract for the Sub-side internal backup
RAM (BRAM) and its persistence. It refines [cd-boot.md §5.1](cd-boot.md#51-internal-backup-ram-fe0000feffff)
and [gate-array.md §8](gate-array.md#8-font-conversion-and-persistent-ram)
without changing them. The optional backup RAM **cartridge** (GA §8 second
table) is out of scope until milestone M5.

## Evidence key

| Key | Source |
|---|---|
| **GA**, **CB** | [gate-array.md](gate-array.md) and [cd-boot.md](cd-boot.md), by section. Their citations and confidence apply. |
| **H** | Sega *Mega-CD Hardware Manual* v1.0, printed pages (GA evidence key). |
| **K** | mcd-verificator, as cited in GA §8 (`hw-measured` for the cases it asserts). |
| **G** | ref: Genesis Plus GX@`2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/cd_hw/scd.c`, `libretro/libretro.c`. |
| **B** | ref: BlastEm@`1935a96634f89ff43ee43bcdbeb1d7257c70afdb`, `segacd.c`. |
| **A** | ref: ares (archived ares reference)@`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/md/mcd/`. |

## 1. Decode and data path

| Item | Contract | Evidence |
|---|---|---|
| Window | Sub A19–A16 = `$E` (canonical `$FE0000–$FEFFFF`, repeated with A20–A23 per GA §1). Main has no aperture. | GA §1, H p.15 `official` |
| Store | 8,192 bytes. Index = `(address mod $4000) div 2`. The 64 KiB window holds four aliases of the 16 KiB CPU span. | GA §8, K `hw-measured` |
| Low-lane write | A byte write to an odd address, or a word write, stores D7–D0 at the index. A longword is two word cycles. | GA §8; G `scd.c:415–431` `consensus` with J |
| High-lane write | A byte write to an even address changes nothing. | GA §8, K `hw-measured` |
| Low-lane read | The stored byte. | GA §8 |
| High-lane read | `$FF` in the non-strict profiles (G `scd.c:399–413`, `single-source`). Strict mode stops with [U-0223](../../unknowns/U-0223-mcd-backup-ram-high-lane-and-cart.md) on a read that samples the high lane (even-byte read or word read). Writes never stop. | CB §5.1 |
| Bus timing | One ordinary Sub bus cycle with no added wait, independent of Word RAM ownership, refresh and the PCM spacing rules. | G maps it as a plain handler (`scd.c:1753–1760`), B as a plain odd-byte buffer with mask `$3FFF` (`segacd.c:1634`), `consensus`. No timing in H. |
| Other masters | No CDC DMA destination and no stamp-ASIC path reaches BRAM. | H pp.26–27 destination table `official` (CD) |

The store is not reset by any reset: power-on loads the persisted image,
and SRES, RES0, the forced gate reset and the front-panel reset leave it
unchanged (GA §3 "Reset preserves a supplied persistent image";
CB §4). G and A never clear BRAM in their reset paths
(G `scd.c:1789–1900`; A `mcd.cpp:207–227`), `consensus`.

## 2. State and identity

- The 8,192 bytes are a `MemBlock` of class persistent in the C island,
  in both Mode 1 and Mode 2 compositions. A Mode 1 (MSU-MD) session uses
  the same store: it is a property of the CD unit, not of the boot mode.
- Savestates carry the bytes like any other RAM. The machine identity
  binds the **persistence key** (§3), not the contents.
- Every Sub write that changes a byte is a confirmed-persistence effect
  in the C island's effect journal (composition plan, "Backup RAM" row).
  A write of the value already stored produces no effect. Reads produce
  none. This keeps the existing cartridge save rule: only confirmed
  writes reach the host, never speculative ones (ADR-0003, journal).

## 3. Persistence (project design)

Decided in [cd-boot.md §5.1](cd-boot.md#51-internal-backup-ram-fe0000feffff); restated here with
the session and file details.

| Item | Contract |
|---|---|
| Key | One store per CD BIOS **region** (Japan, USA, Europe). Every disc and every Mode 1 cartridge booted with that region shares it. The key is in the machine identity. A later per-game option keys by content fingerprint instead and changes the identity. |
| File format | Exactly 8,192 bytes, byte *i* = store index *i*. No header, no checksum, no byte swap. This is the same byte layout G writes (`libretro/libretro.c:1200–1232`; B allocates the same 8 KiB, `segacd.c:1659`), so a user can copy a file between the two. |
| Absent file | Power on with all bytes `$00` (G `scd.c:1786`). The physical blank content is [U-0551](../../unknowns/U-0551-mcd-internal-bram-initial-content.md). Do not create the file until the first confirmed game write, an explicit import, or restoration of a nonzero image. Restoring an all-zero image alone does not create it, regardless of its saved write-generation counter. |
| Wrong length | Refuse the load with a message naming the path, actual length and 8,192. Never truncate or pad. |
| Formatting | The host never writes a directory into the store. G's frontend does (`libretro/libretro.c:1136–1149`). We do not, because the format is software (GA §8). The BIOS's own memory manager formats it. |
| Write-back | Use the session's existing save offer/acknowledge path (`SaveWrite`, `acknowledge_save`). Same atomic file replace, directory fsync and failure reporting as cartridge saves. |
| Two stores in Mode 1 | A Mode 1 cartridge with its own battery RAM keeps its `.srm` file. BRAM is a second, independent store with its own offers. Session APIs that today assume one save per session gain a store id (`cartridge`, `cd-bram`). |
| Import/export | "Import BRAM" replaces and confirms the whole store at the import cut, including while paused. It refuses a wrong length and is refused through `admit_debug` while integrity mode is on, with a clear message. An admitted import counts as an outside write. |

The battery file follows the selected timeline. Before a state load, undo load,
or other timeline restoration publishes a differing image to an existing
regional file, the save worker copies that file's current bytes to
`<Saves>/backups/mega-cd-<r>.<timestamp>.brm`. Keep the last ten backups per
region. Compare against the actual disk file after earlier pending writes
complete; absent or identical files need no backup. Failure to preserve the
old file refuses its replacement and reports the regional BRAM path. Both
headless and desktop use the configured shared `<Saves>` directory, and derive
the regional filename from the mounted BIOS identity.

File names are given in [bios-catalog-launch.md §4](bios-catalog-launch.md#4-files-and-names).

## 4. Tests

| # | Test | Discriminator |
|---|---|---|
| B1 | Authored Sub program writes index *i* through each alias with distinct values, reads back through every alias. | An alias decoded as a separate store, or a modulus other than `$4000`, fails. |
| B2 | Even-byte write, word write, longword write and odd-byte write into the same index. | A high-lane write that changes the store fails. A word write that keeps the old low byte fails. |
| B3 | Non-strict high-lane byte and word reads return `$FF` in the high byte. Strict: the same reads stop with U-0223 before any effect, and replay from the cut. | |
| B4 | Persistence round trip: write, confirm, export, power on a fresh machine with the image, read back. Absent file gives zeros and creates no file before the first write. Wrong length is refused. | Speculative publication (a write in an unconfirmed field reaching the host) fails, as in the cartridge save tests. |
| B5 | Seed the complete store in both boot modes. Authored Main/Sub CPU bus writes exercise SRES, RES0 and forced gate reset, with real Sub BRAM reads afterward. Submit the real front-panel reset pulse and verify Main restarted through its vectors. The complete store survives all four paths. | |
| B6 | Mode 1 session with a battery-RAM cartridge: both stores persist independently. | Offers merged into one file fail. |
| B7 | Exact-cut gate: Play vs Global Exact with a cut between a BRAM write's grant and effect, and across save/load. | |

## 5. Unknowns

- [U-0223](../../unknowns/U-0223-mcd-backup-ram-high-lane-and-cart.md) — high-lane read value.
- [U-0551](../../unknowns/U-0551-mcd-internal-bram-initial-content.md) — blank-store content.

## Revision history

- 2026-12-10 — first draft (Claude Opus 5.5, research only).
