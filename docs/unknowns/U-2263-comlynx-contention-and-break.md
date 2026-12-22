---
system: lynx
component: "ComLynx receive contention"
question: "Which bytes and receive flags result from overlapped frames and different break lengths?"
impact: medium
impact_note: collision recovery and receiver timing
filed_from: "[Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs) (issue #386) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2263 — ComLynx collision sampling and break threshold

- System — `lynx`
- Impact — medium
- Source keys and contract — [Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs), S-LYNX-IO #386, M-LYNX epic #370

## Question

Which byte and UART status appear at each seat when starts overlap with different phases, a stop bit is suppressed or a break spans 11 to 24 bit periods?

## Why it matters

Link code uses the byte, parity, framing and break observations to recover from contention. Some corrupt frames may pass normal status checks.

## What the references say

The Epyx UART chapter §§11.1 and 11.4–11.6 documents open collector, a 24-bit-period break threshold and the usual receive errors. Gearlynx receives the resolved bits and supplies framing on a low stop and break on a zero frame with a low stop (`src/mikey_inline.h:1822–1914`, pin 29d44b8). Felix resolves a low wire but uses coarse byte transfer and can flag multiple drivers as framing (`libFelix/ComLynxWire.hpp:6–26`, `libFelix/ComLynx.cpp:210–251`, pin f5a9cda). The `uart3`/`uart4` release tests are same-author evidence with no verified hash-linked capture.

## How it could be settled

Run matching and mismatched frames with swept start separation on two named boards, with a third observer when available. Scope the data line and time guest reads of SERCTL/SERDAT. Sweep pulses across the short zero-frame and documented break thresholds and verify recovery on a clean byte.

## Current implementation choice

Resolve the open-collector wire before sampling, then follow Gearlynx's bit-level reception including the low-stop and zero-frame conditions. There is no collision-specific status flag.
