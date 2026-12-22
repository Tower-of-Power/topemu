---
system: md
component: "TMSS / reset domains"
question: "Does `/VRES` (or the 68000 `RESET` instruction) preserve both `$A14101` and `$A14000` latches across every TMSS ASIC?"
impact: medium
impact_note: "soft-reset skip and `/VRES` cartridge bypasses"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0341 — TMSS boot-ROM switch ($A14101) and signature ($A14000) retention across /VRES and 68000 RESET per ASIC

- System: `md`
- Component: TMSS / reset domains
- Impact: **medium** — governs whether soft reset skips the TMSS screen, whether cartridge `/VRES` bypasses work, and whether a cartridge must re-unlock `$A14000` after reset
- Filed: 2026-12-06, from `crates/top-core/src/md/board.rs`

## Question

Across every TMSS-equipped ASIC (`315-5402`, `315-5433`, `FC1004`/`FF1004`, Toshiba `T9N13BF`/`TC6158AF`, `FJ3002`, and `FQ8007`):

1. Does asserting `/VRES` (via the front-panel Reset button or cartridge connector pin B27) leave the `$A14101` ROM/cartridge overlay flip-flop unchanged, so the console boots directly into the cartridge without re-running the TMSS boot ROM?
2. Does `/VRES` also preserve the `$A14000–$A14003` signature match latch and VDP lockout flip-flop, or do any ASICs clear the signature latch on `/VRES` while keeping `$A14101` set?
3. Does the privileged 68000 `RESET` instruction (external `/RESET` pulse) affect either `$A14101` or `$A14000` on any TMSS ASIC?

## Why it matters

- Real TMSS consoles boot straight back into the cartridge when the user presses the front-panel Reset button after cold boot, rather than re-displaying the ~3.1-second TMSS screen.
- The retail *Micro Machines (USA)* cartridge (16S25HB1 PAL chip, Genesis Plus GX reference 350) and community ATtiny TMSS-disable mods rely on pulsing `/VRES` during the brief window in which the TMSS boot ROM sets `$A14101` bit 0 = 1 to read `$000100`, expecting `/VRES` to reset the 68000 while keeping `$A14101` bit 0 = 1.
- Conversely, `top-core`'s current `BoardState::host_reset` (`crates/top-core/src/md/board.rs` (`BoardState::host_reset`)) clears `signature` and re-arms `boot_internal = self.config.boot_tmss` on every host reset (flagged `SPEC-QUESTION: 2`), which matches a cold `/MRES` reset rather than a `/VRES` front-panel reset on FC1004/315-5433.

## What the references say

- **Nuked-MD FC1004 die model** (`Nuked-MD@594ca2a:tmss.c:36-37,51`, `fc1004.c:87`) (`single-source`, die-derived): `dff1` (signature match), `dff2` (lockout capture), and `dff3` (ROM/cartridge switch `$A14101` bit 0) are all reset exclusively by `ext_sres` (cold/master reset), not `ext_vres`. In this die-derived model, `/VRES` preserves both `$A14101` and the `$A14000` unlock/lockout state, whereas only power-on / `/MRES` re-enables the TMSS overlay and clears the security match latch.
- **Genesis Plus GX** (`Genesis-Plus-GX@2499cd3:core/genesis.c:308-335`) (`single-source`): re-maps `boot_rom`, clears `tmss[4]`, and re-locks VDP only when `hard_reset` is true; soft reset leaves both `$A14101` and `$A14000` unchanged.
- **Micro Machines (USA) PCB analysis** (Genesis Plus GX reference 350) (`single-source` PCB inspection + hardware behaviour): the 16S25HB1 PAL asserts `/VRES` on the cartridge port after detecting a write with `D0 = 1` to `$A14101`, consistent with `/VRES` preserving `$A14101 = 1` on stock TMSS consoles.
- **ATtiny TMSS-disable hardware mod** (`wurthless-elektroniks/sega-tmss-killer-attiny85`, `readme.md`) (`hw-measured`, scoped strictly to the two tested boards): confirmed `$A14101` retention across `/VRES` on `315-5433` (MD1 VA6) and `315-5660`/`FC1004` (MD2 VA1.8); Toshiba MD2, single-chip `FJ3002`/`FQ8007` (MD2 VA4 / Genesis 3), and Nomad are explicitly listed as untested.
- **Related unknowns**: [U-0011](U-0011-md-tmss-per-revision-lockout.md) tracks per-revision VDP lockout differences and `315-5402`; [U-0086](U-0086-md-68k-reset-instruction-peripherals.md) tracks peripheral response to the 68000 `RESET` instruction on MD1 discrete boards; [U-0141](U-0141-md-asic-decode-dtack-edges.md) tracks TMSS strobe/DTACK edges.

## How it could be settled

Self-measuring cartridge ROM (E1.7) with save RAM, paired with an external video capture or operator observation for visible screen output, run on each named ASIC revision (`315-5433`, `FC1004`/`FF1004`, Toshiba `T9N13BF`/`TC6158AF`, `FJ3002`, `FQ8007`):

1. After cold boot through TMSS, unlock `$A14000`, write distinct warm-boot sentinels into Work RAM `$FFC000–$FFC07F` and save RAM, and trigger `/VRES` via the Reset button or cartridge pin B27.
2. On the reset entry, **before** writing `"SEGA"` to `$A14000`, the ROM records reset provenance in save RAM by checking whether the `$FFC000–$FFC07F` sentinel survived intact (proving the TMSS ROM did not re-run its trampoline copy) and logging a coarse reset-to-entry marker; separately, an external observer or video capture records whether the licence screen visibly reappeared. The ROM then writes a heartbeat to save RAM and attempts one VDP status read to determine whether `$A14000` remained unlocked across `/VRES`.
3. In a second trial, write `0` to `$A14000` (re-lock), then pulse `/VRES` and test with a save-RAM heartbeat whether VDP remains locked.
4. In a third trial, execute a privileged 68000 `RESET` instruction from Work RAM with `$A14101 = 1` and `$A14000` unlocked, then read `$000000` (comparing against cartridge vs TMSS ROM vector words) and probe VDP to check whether either latch changed.

## Current implementation choice

Model cold reset (`/MRES` / power-on) as re-enabling the TMSS boot overlay (`$A14101` bit 0 = 0) and clearing the security match latch, while scoping `hw-measured` `/VRES` retention of `$A14101` to the two tested boards (`315-5433` MD1 VA6 and `FC1004` MD2 VA1.8) and keeping `FC` signature/lockout retention at `single-source` (die-derived model) confidence. `crates/top-core/src/md/board.rs` (`BoardState::host_reset`) currently treats `host_reset` as a cold reset pending separation of `/MRES` vs `/VRES` reset scopes. Not a registered hack.
