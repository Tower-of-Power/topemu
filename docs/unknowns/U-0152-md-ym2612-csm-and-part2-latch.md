---
system: md
component: "YM2612 / YM3438 CSM"
question: "Does a discrete part key CSM on the Timer A load edge, share the Part II pitch latch, and inject TL the way the die does?"
impact: medium
impact_note: "CSM speech and channel-3 pitch"
filed_from: "YM2612 spec review on 2026-11-30"
---
# U-0152 — Load-edge CSM, the Part II pitch latch, and TL injection on a discrete part

- System: `md`
- Component: YM2612 / YM3438 CSM and channel-3 pitch
- Impact: **medium** — CSM speech and channel-3 special-mode pitch depend on the first key edge
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On a discrete YM2612, does CSM key on Timer A overflow only, or also on the load/run 0→1 edge? Do Part II writes to `$AC`–`$AE` update the shared special-frequency high latch the way the die does? When CSM marks an operator whose manual key is already high, does the part OR TL×8 into the raw envelope and then omit TL on the channel-3 output, as the die model does? Which of those answers change on a discrete YM3438 or in FC1004-class and later integrated FM?

## Why it matters

The die model and the FC1004 gate model key channel 3 on Timer A overflow or on the load edge, and they OR that flag with the manual key. Nemesis, on one PAL MD1600, keyed on overflow only. Both accounts OR the two key flags: a manual key masks new CSM edges, and a Timer A preload of `0x3FF` can hold the operator after the manual key drops. The open part is the load edge, the cross-bank latch, and the TL injection. Treating the die TL-omit as universal changes channel-3 CSM loudness if a discrete part does not inject TL. This refines [U-0008](U-0008-md-ym2612-vs-ym3438-digital-differences.md). Mode `11` is not CSM on either account. The key-flag OR is not the open question.

## What the references say

- **Nuked-OPN2 `335747d78cb0` and Nuked-MD `594ca2a49410`** — `hw-measured` for those dies. At the slot-2 sample, CSM mode (channel-3 mode 2 only) pulses on overflow or on a load 0→1 edge. The pulse is OR'd into each channel-3 operator. The CSM marker ORs TL×8 into the raw level even when the manual key is already high, and the channel-3 output then omits a second TL add. A drive of Nuked-OPN2 reproduced the load edge, the overflow pulse, the TL OR at manual level 0, and the absence of a pulse in mode 3. Part II `$AE` updated the shared high latch that the next Part I `$A8` commits.
- **Nemesis, SpritesMind thread 386, page 6 and the correction on page 28** — `hw-measured`, one PAL MD1600, not phase-resolved. CSM is mode `10` only. The trigger he states is Timer A overflow. Page 28 does not add a load-edge trigger. Manual `$28` and CSM are separate flags OR'd together, including the handover at Timer A `0x3FF`. His posts do not confirm or deny the TL×8 OR. Exodus implements overflow-only CSM and says it follows hardware tests; that is a core, not a second measurement.
- **TmEE, same thread** — CSM "works" on an MD2 PAL VA1. That does not identify the load edge or the TL path. Do not grade the die trigger as measured NMOS behaviour from that remark.

## How it could be settled

On a discrete YM2612, with channel-3 mode 2 and a very slow Timer A, arm the load bit and record whether the operators key before the first overflow. Repeat with Timer A at `0x3FF` while a manual key is raised and then lowered. With the manual key held and a nonzero TL, compare the raw level (diagnostic read, or a pin level that can only move if TL was injected) against the die OR. Separately, write the special high byte from Part II and the low byte from Part I and read the phase diagnostic to see whether the high latch is shared. Repeat the load-edge and TL captures on one FC1004 board. A discrete YM3438 is a third part if it is available.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
