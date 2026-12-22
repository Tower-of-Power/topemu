---
system: snes
component: "Retail title attribution"
question: "Which additional retail board specimens establish part-level DSP-1 revisions or ambiguous Super FX package revisions?"
impact: medium
impact_note: "Catalogue counts and legal firmware selection depend on physical parts. Region/revision records can reuse PRG while changing silicon."
---
# U-1575 — Retail title attribution

## Question

Which additional retail board specimens establish part-level DSP-1 revisions
or ambiguous Super FX package revisions?

## Why it matters

Catalogue counts and legal firmware selection depend on physical parts.
Region/revision records can reuse PRG while changing silicon.

## What the references say

MAME parent/clone records, ares preservation entries and Snes Central
specimens cover overlapping sets. MAME groups MARIO-labelled Star Fox with the
first Super FX slot class, which does not establish a GSU-1 marking. DSP part
markings and appended firmware labels are incomplete.

## How it could be settled

Collect PCB photos and component identity by normalized program digest.
Deduplicate under the retail parent title and retain different specimens as
evidence.

## Current implementation choice

Keep documented counts scoped to evidenced retail titles. Require independent
silicon evidence for selecting DSP firmware.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
