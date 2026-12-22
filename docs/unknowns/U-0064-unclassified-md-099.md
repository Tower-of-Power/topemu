---
system: md
component: "Unclassified (known-bugs MD-099)"
question: "What hardware behaviour (if any) explains this symptom, and in which subsystem does the divergence live? Symptom: Character selection screen corrup..."
impact: low
impact_note: single title, no subsystem hypothesis yet
---
# U-0064 — Undiagnosed divergence: Dragon Ball: Final Bout (unlicensed) [MD-099]

- System: `md`
- Component: Unclassified (known-bugs MD-099)
- Impact: **low** — single title, no subsystem hypothesis yet
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What hardware behaviour (if any) explains this symptom, and in which subsystem does the divergence live? Symptom: Character selection screen corrupt in PicoDrive v1.98; Kega Fusion/Genesis Plus GX reported working.

## Why it matters

Title: Dragon Ball: Final Bout (unlicensed). Recorded here because known-bugs lists the suspected hardware feature as Unknown; assigning a subsystem now would be a guess. It matters as a regression case and as a possible pointer to an unmodelled hardware behaviour; it must not be used as evidence for any specific mechanism until classified.

## What the references say

- **docs/research/known-bugs.md, row MD-099 (mirrored in docs/research/known-bugs.csv)** — symptom as above; emulators-correct comparator and suspected feature recorded there; confidence `single-source` for the observation. No hardware mechanism is asserted by the source.

## How it could be settled

Classification first, hardware second: (1) reproduce with a differential trace across two independent cores (E1.4 oracle bridge) and bisect to the first diverging bus/device event; (2) only then design a targeted E1.7 self-measuring ROM for the implicated subsystem (results in save RAM / Mega CD backup RAM). A console comparison with owner-supplied media (hash-referenced only) is required only for the hw-measured rows or when emulators agree against the report. Do not write a timing ROM before step (1) names a subsystem.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
