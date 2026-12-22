---
system: a2600
component: "Console models"
question: "Did four-switch/Jr. consolidation change anything electrically observable at the jacks?"
impact: low
impact_note: would make model a machine config
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1458 — Observable electrical differences between 2600 models

- System — `a2600`
- Impact — low
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

Does the four-switch/Jr. board consolidation (single board, removal of discrete buffers noted in secondary sources) change anything electrically observable at the controller jacks or switches — drive strength, switch settling, INPT thresholds — compared with six-switch boards?

## Why it matters

If it did, model selection would be machine configuration, not presentation. Secondary surveys disagree even on shielding weight, so their electrical claims need primary confirmation.

## What the references say

No reference (Stella/Gopher2600/MAME) models any per-model difference. ConsoleMods/secondary surveys describe mechanical changes and, in one case, buffer removal on four-switch boards — single-source survey, confidence medium for placement, low for electrical consequences.

## How it could be settled

Hardware-lab comparison: same test ROM + controller measurement harness on heavy sixer, light sixer, four-switch and Jr. boards; compare INPT crossing times, SWCHA drive levels and SWCHB readings.

## Current implementation choice

Adopted contract meanwhile: no observable difference; one switch/port model for all models, model choice is presentation only (io.rs §12.4).
