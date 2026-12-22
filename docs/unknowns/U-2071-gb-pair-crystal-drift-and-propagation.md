---
system: gb
component: "Pair timing (`System<GbPair>`)"
question: "Does any linked title or symmetric 2-player IR handshake rely on crystal drift (±20–50 ppm) to break exact-step symmetry, and is the 1-tick causal propagation delay observable?"
impact: low
impact_note: "Deterministic replay and tight 2-player-init IR handshakes"
filed_from: "[Game Boy link, pair, IR and printer spec](../../crates/top-core/src/gb/pair.rs) (issue #769) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2071 — Two-console crystal drift, symmetric IR lockstep and 1-tick causal wire delay

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy link, pair, IR and printer specification (`crates/top-core/src/gb/pair.rs`), R-LINK #769, M-GB epic #742

## Question

On two physically linked consoles driven by independent 4.194304 MHz quartz crystals (typically ±20–50 ppm tolerance, so the clocks are never phase- or frequency-locked), does any licensed Game Boy / Game Boy Color title or symmetric 2-player IR handshake (such as Pokémon TCG 1/2 Card Pop or Bomberman Max) break when both seats share one exact deterministic `2^24 Hz` clock, and can any software observe `System<GbPair>`'s `1`-tick (~59.6 ns) causal wire/optical propagation delay?

## Why it matters

Deterministic replay, split-invariance and traversal-order symmetry in `System<GbPair>` require a single shared clock domain and causal wire delivery without non-deterministic host jitter; if a title relies on asymmetric boot phase or input offset, that must be handled cleanly at the session/user level rather than by breaking core determinism.

## What the references say

`gb-ctr` observes that two physically linked Game Boys never share exact clock phase or frequency (`chapter/console/clocks.typ:10`). Pan Docs notes that 2-player-init IR handshakes (Pokémon TCG 1/2, Bomberman Max) fail if both players press the initiate button within the same few microseconds because both sides transmit and listen in exact lockstep (`src/IR.md:27–29`). Gambatte's IR link code similarly notes that two machines stepped identically frame-for-frame hit interrupts at the same instant, making fixed bus delays visible against tight polling loops like Super Mario Bros. Deluxe (56 µs flashes, 57 µs poll interval) (`libgambatte/libretro/link_infrared.cpp:17–28`). SameBoy alternates steps on nominal frequencies (`Cocoa/Document.m:547–555`, `libretro/libretro.c:1484–1493`). TopEmu's Game Gear pair (`crates/top-sms/src/link.rs:25–27`) uses a 1-tick causal delivery step (~6.2 ns in MD ticks) to guarantee traversal-order invariance.

## How it could be settled

Run the priority linked-play and IR test matrix (Tetris, Pokémon Red/Blue/Gold/Silver/Crystal, Pokémon TCG Card Pop, Super Mario Bros. Deluxe, Bomberman Max, Pokémon Pinball) under `System<GbPair>` with both synchronized and staggered inputs, and verify whether any title requires a deterministic user-configurable boot phase offset or fails under `LINK_DELAY_TICKS = 1`.

## Current implementation choice

Both seats share exact `DomainId::Gb` (`2^24 Hz`) time with `PAIR_DELIVERY_TICKS = 280,896` and `LINK_DELAY_TICKS = 1` (~59.6 ns) per `crates/top-core/src/gb/pair.rs` §3.2 and §4, preserving determinism and split-invariance; human or scripted input timing breaks symmetric 2-player IR ties.
