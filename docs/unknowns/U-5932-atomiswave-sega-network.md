---
system: arcade
component: "Atomiswave Sega communication board startup"
question: "What reset, mailbox and interrupt sequence does 837-14508R expose before an offline cabinet becomes ready?"
impact: high
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5932 — Sega communication board startup

## Question

What reset, mailbox and interrupt sequence does 837-14508R expose before an
offline cabinet becomes ready?

## Why it matters

Extreme Hunting 2 reportedly requires a functioning board even without a
network.

## What the references say

M 323–367,558–600,634–640 distinguishes the SH-3 board from SAMLAN. Its
implementation uses substitutions, so ready timing remains unverified.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Trace the two sides of the shared memory and interrupt pins during normal
offline power-up with the original module. Compare an absent module and a
disconnected cable.

## Current implementation choice

No driver yet. Keep the module a separate required device and report unsupported operation
until the real handshake is modelled.
