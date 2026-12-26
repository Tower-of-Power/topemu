---
system: arcade
component: "Model 1 NetMerc tracker"
question: "How do Polhemus samples reach the mailbox and drive the headset view?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5765 — NetMerc tracker

## Question

How do Polhemus samples reach the mailbox and drive the headset view?

## Why it matters

A constant orientation can hide an absent tracker while preventing play.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 970–982, 1801–1806, 1967–1992] describes a 386SX and initial pose but no measured live
packet path or display cadence.

## How it could be settled

Compare tracker serial traffic, dual-port writes and video sync at rest and during known
single-axis motions. Record reset, loss and reacquisition.

## Current implementation choice

No driver yet. Keep the tracker a separate device. A fixed synthetic pose is a test
stimulus only.
