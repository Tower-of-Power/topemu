---
system: tdo
component: "Portfolio OS SWI tables"
question: "Which SWI indices differed in Portfolio 1.0–1.4, did post-Nov-1994 V24/2.5 wire `SetSystemState` (`0x1002B`), and what SWI tables exist for reserved system folios (`6`, `7`, `8`, `10`, `15`)?"
impact: low
impact_note: "diagnostic SWI naming only; live folio names and vectors remain available"
filed_from: "[Portfolio OS debugging spec](../specs/3do-portfolio-os-debug.md) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1081 — Pre-V24 and post-Nov-1994 Portfolio SWI table deltas and unlisted system folios

- System — `tdo`
- Component — Portfolio OS SWI decoder (`Kernel`, `Graphics`, `File`, `Audio`, `Math`, and reserved `NST_*` folios)
- Impact — **low** — diagnostic SWI naming only; live handler address and dynamic folio names remain available
- Source keys and contract — [`docs/specs/3do-portfolio-os-debug.md`](../specs/3do-portfolio-os-debug.md), `T-3DO-DBG3` (`#898`), M-3DO epic `#422`

## Question

Which SWI indices differed or occupied now-defunct slots in Portfolio 1.0–1.4
(V20–V23) across Kernel, Graphics, File, Audio, and Math; did post-Nov-14-1994
retail V24/2.5 builds wire `SetSystemState` (`KERNELSWI + 43`, `0x1002B`) into
`KernelFunctions[]`; and what canonical SWI tables exist for reserved system
folios absent from the pinned source tree (`NST_NETWORK = 6`,
`NST_JETSTREAM = 7`, `NST_AV = 8`, `NST_CONNECTION = 10`, `NST_SECURITY = 15`)?

## Why it matters

Accurate SWI trace labels across the full retail 3DO library depend on knowing
whether any defunct slot in V24 was active under a different name in V20–V23,
whether `0x1002B` shipped on retail V24/2.5 discs, and how optional system
folios (`6`, `7`, `8`, `10`, `15`) name their SWIs.

## What the references say

- **Portfolio OS V24/2.5 vendor source** (`trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e`,
  `src/kernel/folio.c:607-654`, `src/kernel/includes/sysstate.h:49`,
  `src/kernel/KernelChangeLog.doc:2-8,52-61,151-155,259-271,326-332`,
  `src/graphics/intgraf.c:69-144`, `src/audio/audiofolio/audio_folio.c:118-159`,
  `src/filesystem/FileFolio.c:248-265`, `src/libs/operamath/mathfolio.c:35-162`,
  `src/kernel/includes/nodes.h:22-32`, `official (vendor source)`) — settles
  exact V24/2.5 SWI tables for Folios `0..=5`, documents V24 additions to
  Kernel (`35..=42`, plus `sysstate.h` declaring `43` `SetSystemState` five
  days after `folio.c` Rev 1.167), and defines `NST_*` constants `6`, `7`, `8`,
  `10`, and `15` without shipping those folios in the tree.

## How it could be settled

Cross-check Portfolio 1.0–1.4 SDK headers and post-1994 Portfolio 2.5 SDK
headers (including optional DataStreamer/JetStream, Network, and Datacom SDK
add-ons) against live `f_MaxSwiFunctions` counts observed on retail discs.

## Current implementation choice

Use the pinned V24/2.5 canonical tables for Folios `0..=5`, bound-check every
lookup against the live guest `Folio::f_MaxSwiFunctions`, include `0x1002B`
(`SetSystemState`) only when live Kernel `f_MaxSwiFunctions >= 44`, and resolve
all other folios dynamically from `Folio::fn.n_Name` plus the live negative SWI
vector entry.
