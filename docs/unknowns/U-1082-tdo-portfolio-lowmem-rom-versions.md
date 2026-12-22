---
system: tdo
component: "Portfolio OS `KernelBase` discovery"
question: "Do all stock 3DO ROM revisions (FZ-1, FZ-10, GoldStar, Sanyo) populate `MAGIC_KERNELADR` (`0x28`) in both disc-boot and ROM-app modes, and do early V20–V22 kernels place `KernelBase` at `+0x100`?"
impact: medium
impact_note: "governs primary vs SWI-vector fallback `KernelBase` discovery"
filed_from: "[Portfolio OS debugging spec](../specs/3do-portfolio-os-debug.md) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1082 — Low-memory `MAGIC_KERNELADR` (`0x28`) and boot-handoff vector stability across stock 3DO ROM revisions

- System — `tdo`
- Component — Portfolio OS `KernelBase` discovery (`0x0000_0028` / `0x0000_0008`)
- Impact — **medium** — governs primary `KernelBase` discovery across retail BIOS revisions and ROM-app mode
- Source keys and contract — [`docs/specs/3do-portfolio-os-debug.md`](../specs/3do-portfolio-os-debug.md), `T-3DO-DBG3` (`#898`), M-3DO epic `#422`

## Question

Do all stock 3DO console ROM revisions (Panasonic FZ-1, Panasonic FZ-10 Anvil,
GoldStar GDO-101M, Sanyo TRY IMP-21J) populate `MAGIC_KERNELADR` (`0x0000_0028`)
in both disc-boot and disc-less ROM-app (`KB_ROMAPP`) paths, and do earlier
Portfolio 1.0–1.3 kernels always place the `KernelBase` pointer word at exact
offset `+0x100` from the kernel AIF header?

## Why it matters

Passive `KernelBase` discovery uses `*(uint32*)(*(uint32*)0x0000_0028 + 0x100)`
as its primary fast path and falls back to decoding `newswi` from the ARM SWI
vector at `0x0000_0008`. Knowing whether any stock ROM omits `0x0000_0028` or
whether early kernels placed `KernelBase` at a different offset confirms that
Path B (`0x0000_0008` decode) is essential on those systems.

## What the references say

- **Portfolio OS V24/2.5 vendor source** (`trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e`,
  `src/dipir/dipir.h:24-29`, `src/dipir/cdromdipir.c:826,868`,
  `src/dipir/fmvdipir.c:286`, `src/dipir/romsysinfo.c:30,64-65`,
  `src/kernel/startup.s:54-67,229-231,588`, `official (vendor source)`) —
  confirms that CD-ROM and FMV DIPIR write the kernel AIF address to
  `0x0000_0028`, that `startup.s` places `KernelBase` at `+0x100` specifically
  because `romsysinfo` relies on it, and that `startup.s` unconditionally
  installs `B newswi` at `0x0000_0008` with a PC-relative `LDR r8, KernelBase`.
  Stock ROM-app boot code and earlier V20–V22 `startup.s` layouts are not
  included in the pinned archive.

## How it could be settled

Run passive discovery against owner-supplied stock FZ-1, FZ-10, GoldStar, and
Sanyo ROM boots (both empty-tray ROM-app mode and V20–V24 retail disc handoffs)
and record which discovery path (`Path A`, `Path B`, or `Both`) succeeds.

## Current implementation choice

Implement both Path A (`0x0000_0028` + `+0x100`) and Path B (`0x0000_0008` SWI
vector decode), run identical multi-field `KernelBase` validation on whichever
path produces a candidate, and report the active discovery path in the snapshot
metadata.
