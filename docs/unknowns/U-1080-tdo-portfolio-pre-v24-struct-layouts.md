---
system: tdo
component: "Portfolio OS kernel structs"
question: "What are the exact struct sizes and private field offsets of `KernelBase`, `Task`, `Folio`, `MsgPort`, `Message`, `IOReq`, and `MemList` in Portfolio 1.0–1.4 (V20–V23) and stock ROM-app kernels vs V24/2.5?"
impact: medium
impact_note: "affects passive OS inspection of early retail 3DO titles and ROM-app mode"
filed_from: "[Portfolio OS debugging spec](../specs/3do-portfolio-os-debug.md) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1080 — Pre-V24 Portfolio (1.0–1.4 / V20–V23) and ROM-app kernel struct layout deltas

- System — `tdo`
- Component — Portfolio OS debugger (`KernelBase`, `Task`, `Folio`, `MsgPort`, `Message`, `IOReq`, `MemList`)
- Impact — **medium** — affects passive OS inspection of early retail 3DO titles shipping Portfolio 1.0–1.4 kernels and stock ROM-app mode
- Source keys and contract — [`docs/specs/3do-portfolio-os-debug.md`](../specs/3do-portfolio-os-debug.md), `T-3DO-DBG3` (`#898`), M-3DO epic `#422`

## Question

What are the exact struct sizes and private field offsets of `KernelBase`,
`Task`, `Folio`, `MsgPort`, `Message`, `IOReq`, and `MemList` in shipped
Portfolio 1.0–1.4 (`DiscOs` V20.1–V23.10) disc kernels and stock FZ-1/FZ-10
ROM-app (`sherry.rom`) builds compared with pinned Portfolio V24/2.5?

## Why it matters

Many retail 3DO titles boot their own disc-bundled Portfolio kernel (V20–V23)
rather than V24/2.5. While public `ItemNode`/`Node`/`List` prefixes and early
`KernelBase` list pointers remained binary-compatible for applications,
trailing and private fields evolved across releases (`kb_Tasks`, `kb_MemEnd`,
`t_TasksLinkNode`, `t_ExitMessage`/`t_ExitStatus`/`t_Killer`, `f_DemandLoad`,
`io_SigItem`, and `meml_AlignedTrackSize`). Reading shifted private offsets on
an older kernel could misreport tasks, stacks, or memory pools.

## What the references say

- **Portfolio OS V24/2.5 vendor source** (`trapexit/portfolio_os@bee7b0c8e4287083c73cb5497b658880c9e7af8e`,
  `src/kernel/includes/kernel.h:24-106`, `task.h:64-137`, `folio.h:50-85`,
  `mem.h:127-139`, `mem.i:71-81`, `io.h:119-133`, `sherryvers.h:57-79`,
  `KernelChangeLog.doc:1-400`, `KernelReleaseNotes.doc:214-379`,
  `official (vendor source)`) — settles every exact V24/2.5 byte offset,
  documents the V24 additions (`f_DemandLoad` inside `Folio` reserved space,
  `meml_AlignedTrackSize` appended to `MemList` on Oct 31, 1994, demand-loading
  and exit-message fields), and lists prior `DiscOs` release numbers (`20.1`,
  `20.7`, `20.15`, `20.20`, `20.21`, `21.10`, `23.10`). It does not contain the
  earlier V20–V23 headers themselves.
- **Public 3DO Portfolio 2.5 SDK documentation** (`official`) — documents only
  the public `EXTERNAL_RELEASE` subsets (where private fields are opaque
  `*_Private` arrays) for Portfolio 2.5.

## How it could be settled

Inspect archived Portfolio 1.0–1.4 SDK headers (`kernel.h`, `task.h`, `mem.h`,
`io.h`, `msgport.h`, `folio.h`) or passively capture `n_Size` and cross-checked
list structures from owner-supplied retail V20–V23 disc boots and stock FZ-1
ROM-app boots in TopEmu's debugger.

## Current implementation choice

Gate all trailing fields on each node's recorded `n_Size`, report
`LayoutConfidence::PreV24Partial` when `kb.fn.n_Version < 24`, and fall back to
enumerating tasks from `{ kb_CurrentTask } ∪ kb_TaskReadyQ ∪ kb_TaskWaitQ`
whenever `kb_Tasks` is outside `kb.fn.n_Size` or fails list validation.
