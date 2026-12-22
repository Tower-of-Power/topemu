---
system: all
component: achievements / integrity policy
question: "Partially settled (2026-12-18, #1230): single-button turbo explicitly allowed in Hardcore; 1-to-1 remap unstated in RA docs — confirm with RAdmin during approval."
impact: low
impact_note: "governs Hardcore input rules"
filed_from: "E10.1-R1 (#1230, [ADR-0022](../adr/0022-retroachievements.md)) per [ADR-0005](../adr/0005-presentation-enhancement-integrity.md) §15"
---
# U-3200 — RetroAchievements: frontend turbo and controller remap policy in Hardcore mode

- System: `all`
- Component: achievements / integrity policy
- Status: **Partially settled** (turbo allowed per official docs; remap unstated — confirm with RAdmin during approval)
- Impact: **low** — governs whether TopEmu permits frontend turbo/remap controls inside a Hardcore epoch

## Question

Does RetroAchievements treat frontend **turbo / rapid-fire** and **controller remapping** as fair local input under Hardcore mode?

## Why it matters

ADR-0005 §10.7 and §15 note that input transforms outside the emulated machine (frontend turbo and button remapping) need an explicit Hardcore claim rule.

## What the references say

- **Turbo / rapid-fire — ALLOWED (`official`):** `RetroAchievements/docs` (`378013658b66fa80239776edee0b09e72f7e2f2d`), `docs/guidelines/users/global-leaderboard-and-achievement-hunting-rules.md:179, 227–231` (*"Allowed — 6. Turbo is allowed"*): repeating a single held button quickly via controller hardware or emulator software is explicitly permitted, including in Hardcore mode. `docs/general/tutorials/turbo-button.md:12` reiterates this. Complex scripting or macros beyond repeating a single button remain forbidden (`global-leaderboard-and-achievement-hunting-rules.md:127–135`, *Not Allowed #7*).
- **Controller remapping — UNSTATED (`unknown`):** Neither `docs/general/hardcore-compliance-requirements.md` nor `docs/guidelines/users/global-leaderboard-and-achievement-hunting-rules.md` (at `37801365`) lists button remapping as prohibited or restricted. Single-button remapping is universal in approved frontends (e.g. RetroArch), so no conflict is expected, though explicit multi-button chord/macro remaps fall under *Not Allowed #7*.

## How it could be settled

Confirm explicitly in the RAdmin approval thread (`docs/retroachievements-approval.md`, ADR-0022 §6.2) that:
1. single-button turbo / rapid-fire remains permitted in Hardcore (consistent with published rules), and
2. 1-to-1 controller remapping (without multi-action macro scripting) is permitted in Hardcore.

## Current implementation choice

Per ADR-0022 §5: allow 1-to-1 controller remapping and single-button turbo as local device inputs in Hardcore; forbid multi-action macro scripting or TAS/bot input playback.
