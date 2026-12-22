---
system: all
component: achievements / integrity policy
question: "Does RetroAchievements permit run-ahead or preemptive frames in Hardcore mode? Kept OFF under Hardcore until written RAdmin confirmation."
impact: medium
impact_note: "gates latency-reduction drivers in Hardcore"
filed_from: "E10.1-R1 (#1230, [ADR-0022](../adr/0022-retroachievements.md)) per [ADR-0005](../adr/0005-presentation-enhancement-integrity.md) §15"
---
# U-3201 — RetroAchievements: run-ahead and preemptive frames policy in Hardcore mode

- System: `all`
- Component: achievements / integrity policy
- Status: **Open** (unsettled in official RetroAchievements docs as of `37801365`)
- Impact: **medium** — gates whether latency-reduction rollback drivers may run inside a Hardcore epoch

## Question

Does RetroAchievements permit **run-ahead** (single- or second-instance) or **preemptive frames** in Hardcore mode, when achievement evaluation is strictly restricted to confirmed (non-speculative) frame cuts?

## Why it matters

ADR-0005 §10.3–§10.4 separates private recovery loads (run-ahead / rollback drivers) from user save-state loads, and keeps run-ahead and preemptive frames **OFF** under Hardcore until E10.1 receives explicit RA approval. ADR-0005 §15 requests tracking this as an unknown.

## What the references say

- **`RetroAchievements/docs` (`378013658b66fa80239776edee0b09e72f7e2f2d`)**:
  - `docs/general/hardcore-compliance-requirements.md` §B (lines 26–42) and §G (lines 92–104) forbid loading save states, rewind, slowdown, frame advance, cheats, debuggers, and scripting/TAS playback — they do **not** explicitly name run-ahead or preemptive frames (`unknown`).
  - `docs/guidelines/users/global-leaderboard-and-achievement-hunting-rules.md` (lines 35–42, 55–232) likewise does **not** explicitly name run-ahead or preemptive frames (`unknown`).
- **ADR-0005 §10.3** (`docs/adr/0005-presentation-enhancement-integrity.md:899–900`): requires keeping run-ahead and preemptive frames **off** under Hardcore until E10.1 approves the driver.

## How it could be settled

Obtain an explicit written ruling from `RAdmin` during TopEmu's Hardcore verification submission (`docs/retroachievements-approval.md`, ADR-0022 §6.2), documenting that TopEmu evaluates `rcheevos` exclusively at confirmed frame cuts and never exposes private recovery slots to the user.

## Current implementation choice

Per ADR-0005 §10.3 and ADR-0022 §5: **run-ahead and preemptive frames remain forcibly disabled inside a Hardcore epoch.** Casual mode may enable them freely.
