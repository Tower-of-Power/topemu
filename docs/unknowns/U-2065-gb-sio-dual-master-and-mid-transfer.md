---
system: gb
component: "SIO link cable"
question: "What happens on DMG/MGB/CGB silicon when both linked consoles set `SC.0 = 1`, when `SC` is written mid-transfer (including zombie slave clocking), when a slave has `SC.7 = 0`, and what is the DMG external `SCK` ceiling at 524,288 Hz?"
impact: medium
impact_note: "Link-cable handshakes, role switches and mixed DMG/CGB links depend on collision and disabled-slave behaviour"
filed_from: "[Game Boy link, pair, IR and printer spec](../../crates/top-core/src/gb/pair.rs) (issue #769) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2065 — SIO dual-master contention, mid-transfer SC writes and DMG external clock ceiling

- System — `gb`
- Impact — medium
- Source keys and contract — Game Boy link, pair, IR and printer specification (`crates/top-core/src/gb/pair.rs`), R-LINK #769, M-GB epic #742

## Question

On real DMG, MGB and CGB silicon: what happens electrically and logically when both linked consoles assert `SC.0 = 1` (internal clock) simultaneously, what occurs when software writes `SC` mid-transfer or while the internal master-clock flip-flop is high (including "zombie" slave clocking when a cable is attached), what level does `SOUT` present while a slave has `SC.7 = 0`, and what is the maximum reliable external `SCK` frequency on a DMG/MGB slave linked to a CGB master at 524,288 Hz?

## Why it matters

Link-cable handshakes (including games that probe for a peer by switching master/slave roles, abort stalled transfers by rewriting `SC`, or run mixed DMG/CGB links) depend on how collisions, disabled-slave reads and mid-byte `SC` rewrites resolve.

## What the references say

SameBoy ignores incoming external clock edges and returns `1` (`$FF` across 8 bits) when both consoles use internal clock (`Core/gb.c:1357–1361,1372–1376`), returns `0` without shifting when an externally clocked slave has `SC.7 = 0` (`Core/gb.c:1352–1355,1367–1370`), resets the bit counter and clocks a pending high master-clock flip-flop on `SC` writes (`Core/memory.c:1747–1763`), and explicitly marks mid-transfer `SC` writes and zombie slave clocking as unverified (`Core/memory.c:1745–1746`). mGBA uses an atomic master claim that lets only the first internal-clock writer own a lockstep byte (`src/gb/sio/lockstep.c:259–280`). Gambatte broadcasts link clock events and gates reception on an armed flag (`libgambatte/libretro/link_serial.cpp:150–199`). Pan Docs notes that DMG hardware has been reported to accept external clocks up to roughly 500 kHz (`src/Serial_Data_Transfer_(Link_Cable).md:69–71`), leaving CGB double-speed fast mode (524,288 Hz) into a DMG unverified. Single-source (SameBoy) for each mechanism.

## How it could be settled

A two-console hardware test ROM with a logic analyser on `SCK`, `SOUT` and `SIN` across DMG-CPU-B, MGB and CGB-E: drive simultaneous `SC = $81` at matched and mismatched rates, rewrite `SC` at each bit offset `1..7`, clock an idle slave (`SC = $00` and `$01`), and sweep a CGB master at 262,144 Hz and 524,288 Hz into a DMG slave.

## Current implementation choice

SameBoy's deterministic baseline per `crates/top-core/src/gb/pair.rs` §1–§2: dual-master seats self-clock and shift in `1` bits (`$FF`) while ignoring peer edges, disabled slaves (`SC.7 = 0`) output `0` without shifting or raising `IF.3`, `SC` writes follow §1.3, and DMG slaves accept all CGB master clock rates.
