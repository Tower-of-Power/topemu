---
system: neogeo
component: "Link games without a partner"
question: "What does the real communications MCU return on 200000 and 200001 with nothing on the cable? The three games poll the same two bytes and the stub suffices (#1064, 2026-12-18); the real answer is open"
impact: medium
impact_note: "single-cabinet AES profiles of the three linkable titles"
filed_from: "link-cable section of the [Neo Geo MVS specification](../../crates/top-neogeo/src/mvs.rs) (issue #974) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2428 — Link games without a partner

- System — `neogeo`
- Impact — medium
- Source keys and contract — S-NG-MVS `crates/top-neogeo/src/mvs.rs` quirk 26, issue #974, M-NG plan

## Question

What does the real communications MCU return on `200000` and `200001` when nothing is on the cable, and do League Bowling and Thrash Rally poll the same two bytes as Riding Hero?

**Trace answer, 2026-12-18 (#1064), for the stub question.** The no-partner stub (status bit 3 toggled on every read, `200001` reads 0, writes ignored) is sufficient for all three games to run at full speed on the MVS and the AES (`single-source (game trace)`, quirk 26): Riding Hero skips its negotiation and runs its per-frame packet; League Bowling and Thrash Rally poll the same two bytes and carry on after at most about a dozen frames. League Bowling and Thrash Rally poll the same two bytes as Riding Hero but with their own command sets and, for Thrash Rally, a nibble-change completion rule. Without any stub each unanswered transaction costs a whole frame (4,097 reads), which is the slow motion MAME reports; with the MVS link switch off only Riding Hero is spared, Thrash Rally still burns about 100 frames. Still open: what the real MCU returns on an unconnected cartridge. Thrash Rally's `D0` handshake accepts only `4F` then `4B` ("OK"; read from the routine, and the answers tried were none, 0, `80` and `4F` then `4B`, and only the last gets past it), so a real MCU might answer that with nothing on the cable; the stub does not, and Thrash Rally then abandons the window after the retries. What a game does with an answer of `80` is also settled: Riding Hero then sends the identifier query and announcement every pass; Thrash Rally treats it as a failed handshake; League Bowling's behaviour did not change (its inactive flag was set regardless).

## Why it matters

On the AES, which has no DIP switches, the game always talks to the MCU. Without an answer Riding Hero runs in slow motion, so every single-cabinet AES profile of the three titles depends on this. A stub that is right for Riding Hero and wrong for the other two would stall them.

## What the references say

- MAME's AES driver says Riding Hero runs in slow motion because the MCU is not emulated, and that enabling link play on the MVS (switch 6) gives the same slow motion (`mame@7713cf71:src/mame/snk/neogeo.cpp:544-548`).
- FBNeo makes Riding Hero run correctly by flipping bit 3 of the value read from `200000`, returning 0 from `200001` and ignoring writes, and notes that returning `80` from the second byte "gives us more" (`FBNeo@c6e0c699:src/burn/drv/neogeo/d_neogeo.cpp:2766-2785`). It installs this for Riding Hero only (`d_neogeo.cpp:2829-2845,2877-2885`; League Bowling and Thrash Rally use the plain initialiser at `3442-3452` and `11902-11912`).
- **Game traces (#1064, `single-source (game trace)`).** Timings, retry counts, which games gate on the link switch and what answers each game accepts are in quirk 26 and reference 15. League Bowling's start-up marks link play inactive in a RAM flag after a failed handshake and did not start the link in any run; where its second input to that flag comes from was not traced.
- Geolith applies the same stub to the three NGH numbers 006, 019 and 038 (`Geolith@b165a0df:src/geo_neo.c:142-147`, `src/geo_m68k.c:226-236`) and starts the flipped value from the reset state of a shared cartridge register.

## How it could be settled

The oracle trace is done (#1064). What the real MCU answers with nothing on the cable needs hardware (a bus capture on one real cartridge with the cable unplugged) or an MCU image (U-2429). A Thrash Rally run in which the stub answers `4F` and `4B` and the set-up commands are answered plausibly would show whether the game then runs normally, but it would be a guess about the MCU.

## Current implementation choice

The FBNeo stub on all three titles, always installed on both boards (quirk 28; this revises the earlier "enabled on the MVS by the link-enable switch"), tagged `single-source (FBNeo)`; the test that covers it says so. Thrash Rally's `D0` handshake is not answered "OK" because the answer to its later set-up commands is unknown.

Implemented (I-NG-LINK1, #1063): `top_neogeo::cart_link::CartLink` serves `$200000`/`$200001` whenever `top_cart::neogeo::LinkProfile::Linkable` is selected (by program header NGH `0x0006`/`0x0019`/`0x0038` or catalogue row), active on both AES and MVS regardless of `DIP_LINK_ENABLE`, with its one-byte status persisted in `NGCR` v2 (behaviour epoch 4) and reset to 0 on host/watchdog reset. Tests are tagged `single-source (FBNeo)`.

The MCU model of I-NG-LINK2 (#1065, U-2427) is used only on a link cable. It could also answer a single Riding Hero or League Bowling cartridge, as the real part does, but that would change every single-cabinet run and state, so the stub stays. The model says nothing about Thrash Rally.
