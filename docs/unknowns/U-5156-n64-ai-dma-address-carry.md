---
system: n64
component: Audio interface
question: "Under which exact condition does the audio DMA address carry defect occur, and what address is used afterwards?"
impact: medium
impact_note: "audio corruption that some software works around; without the defect the workaround itself could misbehave"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs) (family plan, ticket S0-FAM)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5156 — Audio DMA address carry defect

## What is known

The documentation describes a hardware defect in how the audio DMA address carries across a boundary and says the homebrew library works around it. The exact condition was not recorded in the research session.

## Current code path

`top-n64` holds the audio registers and no DMA.

## How to settle

Ticket R-SPEC-IO re-reads the audio interface page and writes the rule in the crate header.
