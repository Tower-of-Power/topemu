---
system: tdo
component: "Control Port (PBUS) topology"
question: "How do real PBUS chains behave on mid-frame hot-plug, near the 250 mA / 196-byte limits, and why do ALG gun titles read Player 2 before Player 1?"
impact: medium
impact_note: "affects hot-plug debounce, splitters, and mixed-device chains"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1071 — PBUS hot-plug mid-shift, pull-up noise, and mixed-chain physical limits

- System — `tdo`
- Component — Control Port (PBUS) topology
- Impact — **medium** — affects hot-plug handling, splitter chains, and multi-device ordering
- Source keys and contract — 3DO Control Port / PBUS specification (`crates/top-machine-tdo/src/pbus.rs`), S-3DO-IO #448, M-3DO epic #422

## Question

How do real PBUS chains behave when a peripheral is connected or disconnected mid-frame, when a mixed chain exceeds the 250 mA `+5 V` supply or approaches the 196-byte Portfolio payload limit, and why do American Laser Games arcade light-gun titles map Player 2 ahead of Player 1 in the PBUS stream?

## Why it matters

Mixed-device configurations (pads + mouse + light guns + flightsticks + splitters) and runtime device hot-swap are core user workflows on the desktop frontend (#796) and must remain deterministic and faithful to Event Broker's 10-frame login/logout debounce.

## What the references say

- **Panasonic FZ-1 Technical Guide §4-4-2 (p. 4-9) and Main Schematic Sheet 2** (`official`) — specifies up to 8 daisy-chained control pads and shows a 150 kohm pull-up (`R555`) on `PBDIN` producing `0xFF` bytes past the tail device.
- **Patent WO 94/10636 A1 p. 19** (`official`) — specifies a 250 mA maximum current budget on `PBVCC` and high-capacitance slew-rate-limited data lines.
- **Portfolio OS** (`bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/input/EventBroker.c:1630-1915`, `src/input/SplitterDriver.c:130-165`, `official (vendor source)`) — enforces a 10-frame `POD_LoginLogoutDelay`, reverts to 200-byte frames on any mismatch, and rejects a second splitter chained on arm 1 of an upstream splitter.
- **Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/pbus.txt:154-156`) and MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do.cpp:303,654`)** (`consensus` on symptom, root cause unverified on retail hardware) — ALG arcade gun titles read Player 2 before Player 1, and Opera notes a single light gun can appear as Player 2 in some titles.

## How it could be settled

Test mixed chains (pads, flightstick, mouse, retail GameGun, and a Control Port splitter) on real FZ-1/FZ-10 hardware with a PBUS sniffer, measuring current draw, hot-plug transient bytes, and 1-gun vs 2-gun enumeration in retail *Crime Patrol* and *Mad Dog II*. Blocked until real 3DO hardware is available (D13).

## Current implementation choice

Follow `crates/top-machine-tdo/src/pbus.rs` §3: allow arbitrary mixed chains up to the 256-byte staging buffer (keeping active chains within Portfolio's 196-byte payload window for OS compatibility), emit clean `0xFF` padding past the last attached device, and preserve deterministic slot ordering across hot-swap boundaries.
