---
system: snes
component: "MSU-1 busy observability"
question: "What guest-visible busy windows and data-port values occur on FXPAK around a seek, including fast cached seeks and EOF?"
impact: medium
impact_note: "Polling programs can distinguish request order and read side effects even with immutable media."
---
# U-1580 — MSU-1 busy observability

## Question

What guest-visible busy windows and data-port values occur on FXPAK around a
seek, including fast cached seeks and EOF?

## Why it matters

Polling programs can distinguish request order and read side effects even with
immutable media.

## What the references say

The FXPAK v1.12.0 logic asserts busy at commit and firmware clears it after
preparation (official device source). The sampled physical data port reads
from a buffer. Mesen2, ares and bsnes expose immediate readiness and return
zero at EOF (consensus emulator behavior).

## How it could be settled

Log CPU read/write strobes and status on named FXPAK hardware from seek commit
through ready. Repeat across cache hits, misses, empty data, EOF and storage
media.

## Current implementation choice

Complete synchronously at the writing emulated transaction and return zero
without consumption when no valid data is available. Host latency never enters
the guest timeline.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
