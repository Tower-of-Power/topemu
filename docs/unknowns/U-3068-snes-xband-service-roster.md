---
system: snes
component: "XBAND service roster"
question: "Which regions and revisions had original playable patches, including disputed title IDs?"
impact: medium
impact_note: "compatibility reporting and title-specific validation"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3068 — Which SNES XBAND game revisions received playable service patches?

- **System** — Super NES / Super Famicom XBAND.
- **Impact** — medium — compatibility reporting and title-specific validation.
- **Source keys and contract** — [S-SNES-XBAND](../../crates/top-core/src/snes/xband.rs).
  Reported title support, reconstructed region/revision IDs and separately documented revival results.

## Question

Which USA and Japanese revisions had a downloadable and playable service patch, and which IDs only triggered statistics, chat, built-in games or an unavailable patch?

## Why it matters

A recovered game ID proves recognition in that source and does not by itself prove patch distribution or gameplay compatibility.

## What the references say

Fullsnes and the NESdev investigation (single-source per report) distinguish recognizable game names and a USA Mario Kart patch from disputed game/region assignments. A historical list names additional Japan titles. The revival service separately reports Japanese Super Street Fighter II gameplay, with availability specific to that service.

## How it could be settled

Compare contemporaneous service bulletins and independently dated user-owned SRAM/database samples. Verify key matches and patch presence with hash-identified firmware and game revisions. Record observations and hashes without redistributing the content.

## Current implementation choice

Stage 1 only. Report support with its source and region and let the guest decide patch availability. Keep the host free of a hard-coded historical title allowlist.
