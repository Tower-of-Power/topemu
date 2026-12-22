---
system: md
component: "TMSS boot ROM"
question: "Is the 2 KiB TMSS mask boot ROM byte-identical across all standalone ASICs/regions (315-5433, FC1004/FF1004, Toshiba, FJ3002, FQ8007), and how does MAME's 16 KiB `tmss_usa.bin` relate to it?"
impact: medium
impact_note: "single open replacement vs per-ASIC variants"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0340 — Whether every standalone TMSS ASIC embeds the identical 2 KiB boot ROM, and MAME's 16 KiB dump provenance

- System: `md`
- Component: TMSS boot ROM
- Impact: **medium** — determines whether one open replacement profile covers all TMSS Mega Drive / Genesis hardware revisions or per-ASIC variants exist
- Filed: 2026-12-06, from `crates/top-core/src/md/board.rs`

## Question

1. Is the canonical 2,048-byte TMSS boot ROM (`md-tmss-us.bin`, SHA-1 `3f50b76b0529db7f79c396b5e808cc0786ffc311`, MD5 `d3293ebaaa7f4eb2a6766b68a0fb4609`) byte-identical across every TMSS-equipped standalone Mega Drive / Genesis ASIC and console variant — specifically `315-5433` (MD1 VA6–VA6.8), `FC1004`/`FF1004` (MD1 VA7, MD2 VA0/VA1/VA1.8/VA3, Nomad, CDX/Multi-Mega, Wondermega, Mega Jet), Toshiba `T9N13BF`/`TC6158AF` (MD2 VA2/VA2.3), `FJ3002` (MD2 VA4, Genesis 3 VA1), and `FQ8007` (Genesis 3 VA2) — across North American, European/PAL, and Japanese consoles?
2. Does any late-model ASIC (for example, `FJ3002`/`FQ8007` if fitted with a larger VSRAM population; see [U-0012](U-0012-md-board-revision-fingerprint-behaviours.md)) modify the VDP initialisation, VSRAM clear count, delay timing, header check, or display geometry?
3. What is the exact relationship between MAME's 16 KiB `tmss_usa.bin` (`CRC 5f5e64eb`, `SHA-1 453fca4e1db6fae4a10657c4451bccbb71955628`) and the canonical 2 KiB image `3f50b76b0529db7f79c396b5e808cc0786ffc311` (8× mirror, `$FF` pad, or distinct content)?

## Why it matters

Tower of Power ships an open-source clean-room replacement for the 2 KiB TMSS boot ROM whose acceptance gate checks hand-off state and boot timing against `md-tmss-us.bin`. Existing emulators treat that single 2 KiB image as universal across standalone US/PAL/JP TMSS units, whereas the Sega TeraDrive uses an entirely separate 4 KiB TMSS/initialisation ROM. If Toshiba MD2, Genesis 3 (`FJ3002`/`FQ8007`), Japanese, or compact-unit ASICs ship a modified internal boot ROM (changing VDP/VSRAM initialisation, delay length, or displayed layout), per-board profiles and open replacements would need to account for those differences.

## What the references say

- **Two independent public disassemblies of the single canonical 2 KiB image** — Tristan Seifert (`TMSS_Disassembly.zip`, MegaDrive Wiki, input MD5 `d3293ebaaa7f4eb2a6766b68a0fb4609`) and Kelsey Boey (`WinFutureX/md-tmss@0dbbe69e98e043a88146c7895db67f180c220181:tmss.asm`) (`single-source` as one firmware image, verified by two independent disassemblies): both describe the same 2,048-byte ROM image with a 20-longword (80-byte) VSRAM clear loop and a single standard boot header.
- **Nuked-MD FC1004 die model** (`Nuked-MD@594ca2a:tmss.c:31-74,106-112`) (`single-source`, die-derived): addresses a 1,024-word (2,048-byte) mask ROM (`A10–A1`), independent of the region strap `ext_jap` (though `ext_jap` gates the VDP lockout CPU-reset output; see [U-0011](U-0011-md-tmss-per-revision-lockout.md)).
- **MAME `mdconsole.cpp`** (`mamedev/mame@d066f161:src/mame/sega/mdconsole.cpp:99-105,282-288`) (`single-source`): loads a 16 KiB (`0x4000`) `tmss_usa.bin` (`CRC 5f5e64eb`, `SHA-1 453fca4e1db6fae4a10657c4451bccbb71955628`) for `genesis_tmss` and has no separate TMSS ROM entries for PAL, Japanese, Nomad, or Model 2/3 drivers.
- **Genesis Plus GX** (`Genesis-Plus-GX@2499cd3:core/genesis.c:49`) and **ares** (`archived ares reference@f14ca405:ares/md/cpu/cpu.cpp:14`) (`consensus` for emulator 2 KiB mask ROM allocation): both allocate a single 2 KiB TMSS ROM (`bios_MD.bin` / `tmss.rom`) across all regions.
- **TeraDrive contrast** (`mikepavone/teradrive_tmss_disassembly`, 4 KiB TeraDrive initialisation ROM) (`single-source`): proves that hybrid PC/MD hardware used a completely distinct boot ROM, unlike standalone consoles.
- **SEGAChips board inventory** (`emu-russia/SEGAChips@1b378b45:MDRevisions/Models.md`) (`single-source`): identifies `315-5433`, `FC1004`, `FF1004`, `T9N13BF`/`TC6158AF`, `FJ3002`, and `FQ8007` across MD1/MD2/Genesis 3/Nomad/CDX/Wondermega, without publishing per-ASIC boot-ROM hashes.

No verified per-ASIC catalog of SHA-1 hashes covering Toshiba `T9N13BF`/`TC6158AF`, `FJ3002`, `FQ8007`, Japanese `315-5433`/`FC1004`, Nomad `FF1004`, CDX, and Wondermega was located; per-ASIC byte identity remains `unknown`.

## How it could be settled

1. **Self-measuring console ROM (E1.7)**: Run a RAM-resident dumper/hasher on each named board revision and region. From Work RAM, write `0` to `$A14101`, compute CRC32/SHA-1 over `$000000–$0007FF` (and verify mirroring over `$000800–$003FFF`), write `1` to `$A14101`, and save the resulting hashes plus `$A10001` Version and board label to save RAM. (Store hashes only; never commit ROM bytes.)
2. **MAME dump check**: Owner-side offline hash check of `tmss_usa.bin` (16 KiB) against an 8× repetition or `$FF`-padded form of `md-tmss-us.bin` (2 KiB) — no hardware lab needed for part 3.

## Current implementation choice

**Project choice** (not a proven hardware fact across every ASIC): use the canonical 2,048-byte `md-tmss-us.bin` behaviour (SHA-1 `3f50b76b0529db7f79c396b5e808cc0786ffc311`) as the shared baseline for standalone TMSS Mega Drive / Genesis profiles (US, PAL, JP, MD1 VA6+, MD2, Genesis 3, Nomad, CDX/Wondermega cartridge boot) while keeping per-ASIC byte identity open as `unknown`. TeraDrive stays a separate out-of-scope architecture. Not a registered hack.
