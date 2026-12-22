---
system: lynx
component: "Mikey register decode"
question: "What exact values does Mikey drive on Lynx I and II when software reads write-only registers, `MAGRDY0/1`, `AUDIN`, `$FD40–$FD50` on Lynx I, `$FD98`, and unmapped holes in `$FD00–$FDFF`?"
impact: low
impact_note: "Diagnostic probes and Lynx I/II stereo probing"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2211 — Undocumented and write-only Mikey register readback values

- System — `lynx`
- Impact — low
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

What exact values does Mikey drive onto the data bus on Lynx I and Lynx II when software reads write-only registers (`SYSCTL1`, `MIKEYSREV`, `IODIR`, `SDONEACK`, `CPUSLEEP`, `DISPCTL`, `PBKUP`, `DISPADRL/H`, `MTEST0–2`), legacy tape/audio-in registers (`MAGRDY0/1`, `AUDIN`), Lynx II stereo registers (`$FD40–$FD50`) on Lynx I, `$FD98`, and unmapped holes in `$FD00–$FDFF`?

## Why it matters

Diagnostic ROMs, accidental reads by homebrew, and strict-mode bus observers need deterministic readback values for every address in `$FD00–$FDFF`, and Lynx I vs Lynx II stereo probing may read `$FD40–$FD50`.

## What the references say

Gearlynx (`29d44b80`: `src/mikey_inline.h:81–215,931–958`) returns `$00` for `MAGRDY0/1` (`$FD84/$FD85`), `$80` for `AUDIN` (`$FD86`) and `SYSCTL1` (`$FD87`), `$FD` for `$FD98` and for `$FD40–$FD50` on Lynx I, and `$FF` for `MIKEYSREV`, `IODIR`, `SDONEACK`, `CPUSLEEP`, `DISPCTL`, `PBKUP`, `DISPADRL/H`, `MTEST0–2`, and all unmapped addresses in `$FD00–$FDFF` (while treating `$FDC0–$FDC4` as optional emulator-only debug-message sinks). Felix (`f5a9cda3`: `libFelix/Mikey.cpp:175–230`) allows reading `IODIR` (masked `& $1F`), places `MIKEYHREV` at `$FD89` (bug), and returns `$FF` for other write-only and unmapped addresses. Holani (`7871f5cc`: `src/mikey/mod.rs:365–408`) returns `$FF` for `SYSCTL1`, returns stored register latches for `DISPCTL`, `PBKUP`, `IODIR`, `DISPADR`, and unmapped slots, and does not separate Lynx I from Lynx II. MAME (`043dda96`: `src/mame/atari/lynx_m.cpp:1639–1689`) returns `$00` for `MAGRDY0/1`, `$80` for `AUDIN`, and stored `m_mikey.data[offset]` for most other write-only and unmapped addresses.

## How it could be settled

A hardware probe reading every address `$FD00–$FDFF` on both a Lynx I and a Lynx II immediately after reset and after writing distinct patterns to all write-only registers and `RAM[$FDxx]`.

## Current implementation choice

Gearlynx's readback table: `$00` for `MAGRDY0/1`, `$80` for `AUDIN` and `SYSCTL1`, `$FD` for `$FD98` and Lynx I `$FD40–$FD50`, and `$FF` for all other write-only and unmapped addresses in `$FD00–$FDFF` (with no emulator-only debug ports mapped at `$FDC0–$FDC4` in the hardware chip).
