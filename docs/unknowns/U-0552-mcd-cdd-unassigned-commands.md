---
system: mcd
component: "CDD commands"
question: "What does the drive do on TC0 = 5, B, E or F? G/B keep state, A reports an error."
impact: low
impact_note: only if software sends them
filed_from: "Mega CD disc-boot spec (`crates/top-core/src/mcd/mod.rs`) on 2026-12-10"
---
# U-0552 — Drive response to CDD commands 5, B, E and F

- System: `mcd`
- Component: CDD command set
- Impact: **low** — only if the BIOS or a game sends these commands
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What does the CDD do when TC0 is 5, B, E or F? Does it report a command error, keep its state, or run a function that no reference documents (track cue, test mode)?

## Why it matters

Today `cdd.rs` stops with `Unknown::Cdd` on these commands in both profiles. If the BIOS sends one while idle, the M1 boot stops there. The references disagree, so the non-strict profile needs a written choice.

## What the references say

- **`crates/top-core/src/mcd/cdd.rs` "Command and status space"** — 5 invalid in B, B named "track cue" by A and B, E and F unknown. Field meanings beyond those names are `unknown`.
- **G `cdd.c:2356–2361`** — Any unhandled command leaves the reported drive state unchanged and recomputes the checksum.
- **A `cdd.cpp:512–516`** — Track cue is commented out. Any unhandled command reports a command error.
- **B `cdd_mcu.c:584–586`** — An unimplemented command type does nothing, so the reported state is unchanged. B reports a command error only for a bad checksum or a nonzero TC1 (`cdd_mcu.c:397–405`).

G and B agree (`consensus`) against A.

## How it could be settled

On a Model 1 and a Model 2 with and without a disc, a Mode 1 test cartridge sends each of 5, B, E and F with zero arguments and with varied TC2..TC8, then logs RS0..RS9 for the next ten reports. Repeat during play and during pause.

## Current implementation choice

Spec [`crates/top-core/src/mcd/cdd.rs` §6](../../crates/top-core/src/mcd/cdd.rs) adopts the G/B consensus (state unchanged) for the non-strict Mode 2 profile, **only after** the M1 trace shows the BIOS sending one of these commands. Strict mode keeps the stop. No hack is registered.
