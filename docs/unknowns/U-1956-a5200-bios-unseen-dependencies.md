---
system: a5200
component: "BIOS dependencies a static scan cannot see"
question: "Which other monitor addresses does software reach through computed pointers or data reads?"
impact: medium
impact_note: "a miss breaks a title on the open BIOS"
filed_from: "[open BIOS contract](../../firmware/a5200-open/README.md) (#469)"
---
# U-1956 — 5200 BIOS dependencies a static scan cannot see

## Question

Which other BIOS addresses or bytes does cartridge software use, through computed
pointers, relocated tables or data reads?

## Why it matters

The open BIOS keeps only the addresses its
[contract](../../firmware/a5200-open/README.md) names. A missed one breaks a title only
when the original image is absent.

## What the references say

A static scan of 185 No-Intro payloads (2026-12) traced code, immediate vector stores and
embedded vector tables. It found the dependencies listed in the contract. It cannot follow
addresses computed at run time. Some prototype dumps, such as SHA-1
`cba8f03becc2e1dd0d18c6afc0e04d18096f7f5e` and `0eced0435503`, contain jumps or reads into
`$F000–$F7FF` or the middle of the monitor that have no explained target (`unknown`).
Altirra 4.40's replacement ROM names a few title dependencies of its own
(`src/Kernel/source/SuperKernel/main.xasm`, `single-source`).

## How it could be settled

Trace CPU fetches and data reads in `$F000–$FFFF` while running each title with the
original image, and compare the set with the contract.

## Current implementation choice

Keep the listed addresses. Add an address when a run shows a title needs it.
