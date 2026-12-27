---
system: psx
component: Firmware TTY
question: "Which firmware-internal console writes pass through a public dispatch vector on each retail revision?"
impact: low
impact_note: "Coverage of debugger output from the firmware itself"
filed_from: "[PlayStation firmware console observer](../../crates/top-machine-psx/src/debug/tty.rs) (#2805)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4590 — Firmware TTY dispatch paths

## Question

When formatting text, expanding control characters or reporting boot errors,
which revisions call a public vector again and which call a routine directly?

## Why it matters

A vector trace can miss private calls or show both a request and its nested
writes. A terminal transcript cannot be inferred from vector names alone.

## What the references say

[psx-spx, BIOS TTY Console](https://psx-spx.consoledev.net/kernelbios/)
documents the path from printf through putchar to write and the default
dummy driver (high confidence for the interface). It does not specify each
intermediate jump for every revision. DuckStation at
`224e2867eb1b8c936b643050f3a00ec72d432bc7:src/core/cpu_core.cpp:744-806`
observes A0 and B0 output functions (single-source debugger convention).

## How it could be settled

Run a synthetic program that prints distinct markers through each function
on each user-supplied firmware revision, identified by hash. Compare vector
order and nesting with the executed call paths, including a tab and a newline.

## Current implementation choice

Report one attributed request per observed output vector. Preserve the raw
bytes, even for nested calls. Never patch the driver or format strings on the host.
