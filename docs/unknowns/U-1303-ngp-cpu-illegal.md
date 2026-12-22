---
system: ngp
component: "TLCS-900/H synchronous exceptions"
question: "What do dummy encodings save and how does software entry affect INTNEST?"
impact: medium
impact_note: affects trap handlers and diagnostics
---
# U-1303 — TLCS-900/H synchronous exceptions

## Question

What do dummy encodings save and how does software entry affect INTNEST?

## Why it matters

Trap handlers inspect the stacked PC and the nesting depth before resuming execution.

## What the references say

Official CPU900H pp.148,168–171 distinguish dummies and blanks. TMP95C061 pp.11–13 assign INTUNDEF to SWI 2. ares [8] uses software entry and counts it. MAME [10] logs illegal slots, leaves SWI uncounted and clamps RETI underflow.

Numbers refer to the [CPU spec and pinned references](../../crates/top-tlcs900/src/lib.rs).

## How it could be settled

Install a synthetic vector handler on a programmable evaluation device. Compare dummy, blank, malformed extended and SWI 2 encodings. Inspect stack bytes, timing, IFF and nesting before and after RETI.

## Current implementation choice

Spec only. Use §6 software entry after the last consumed byte, including dummy slots. Increment the word counter and allow wrapping on RETI (single-source ares).
