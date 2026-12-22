---
system: lynx
component: "Media headers / SD carts"
question: "Are `\"LNX2\"` and LNX byte `$3F` SD-API stable standards, and how should GameDrive/ElCheapoSD APIs stay deterministic without host FS I/O in `top-core`?"
impact: low
impact_note: "SD-API homebrew only; Gearlynx header parsing, `.e2p` supported, SD-card command APIs deferred"
filed_from: "[Atari Lynx cartridge hardware](../../crates/top-core/src/lynx/cart.rs) and [cartridge media/catalogue](../../crates/top-cart/src/lynx/mod.rs) specifications (issue #384) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2257 — Extended LNX/LNX2 SD-API bytes and deterministic virtual-SD boundary

- System — `lynx`
- Impact — low
- Source keys and contract — Atari Lynx cartridge boundary (`crates/top-core/src/lynx/cart.rs`) and media resolver (`crates/top-cart/src/lynx/mod.rs`), S-LYNX-CART #384, M-LYNX epic #370

## Question

Are Gearlynx's `"LNX2"` 64-byte header variant and LNX v1 byte `$3F` SD-API selector (`0 = GameDrive`, `1 = ElCheapoSD` when `$3C` bit 6 is set) stable community standards, and how should SD-card command APIs (RetroHQ GameDrive/LynxSD and BennVenn ElCheapoSD) be bounded without violating `top-core`'s prohibition on host filesystem I/O?

## Why it matters

Standard cartridges using transparent LynxSD `.e2p` save redirection speak only the normal `93Cxx` Microwire protocol and work deterministically with TopEmu's save layer. In contrast, homebrew invoking GameDrive (`RCART1` command stream / `RCART0` response stream) or ElCheapoSD (`A8` mailbox / `LOAD`/`SAVE`/audio stream) APIs expects a FAT directory tree on an SD card, which cannot read host directories directly inside `top-core`.

## What the references say

Gearlynx (`29d44b8045`, `src/types.h:136-178`, `src/media.cpp:1049-1116,1254-1270`, `src/game_drive.cpp`, `src/el_cheapo_sd.cpp`) is the sole reference implementing `"LNX2"` headers, byte `$3F` SD-API selection, and ElCheapoSD serial mailbox/SRAM/audio emulation; both Gearlynx and Felix (`f5a9cda3d0`, `libFelix/ImageProperties.cpp:74-108`, `libFelix/GameDrive.cpp`) recognize LNX v1 `$3C` bit 6 (`SD`) and model RetroHQ GameDrive commands against a host directory. Holani (`7871f5cc6a`), MAME (`043dda967f`), and Mednafen (`1.32.1`) do not implement `"LNX2"`, `$3F`, GameDrive, or ElCheapoSD.

## How it could be settled

Confirming community adoption of `"LNX2"` and `$3F` across RetroHQ/cc65/homebrew tools, and—if GameDrive or ElCheapoSD homebrew becomes a target workload—specifying a deterministic in-memory virtual FAT/SD image passed into `top-core` at session creation.

## Current implementation choice

Follow Gearlynx for parsing LNX v1 extended bytes (`$3B`, `$3C`, `$3F`) and `"LNX2"` bank descriptors; support physical/transparent `.e2p` EEPROM saves directly; report GameDrive/ElCheapoSD SD-card command APIs (`$3C` bit 6 with SD-API hardware) as explicitly unsupported/deferred rather than allowing host filesystem access inside `top-core`.
