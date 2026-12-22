---
system: snes
component: "XBAND modem idle"
question: "Which reset and configuration responses are needed beyond the translated HACK-0022 bits?"
impact: high
impact_note: offline boot and dial timeout
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3064 — Which disconnected Rockwell responses let SNES firmware boot?

- **System** — Super NES / Super Famicom XBAND.
- **Impact** — high — offline boot and dial timeout.
- **Source keys and contract** — [S-SNES-XBAND](../../crates/top-core/src/snes/xband.rs).
  Rockwell register semantics and the SNES even-byte port map. Translate HACK-0022 by pump register index.

## Question

Are settled TX-empty and no-tone bits sufficient on either BIOS, and how do reset, configuration completion, self-test and X-RAM reads affect boot?

## Why it matters

A high transmit-empty bit can let initialization progress while a later configuration or diagnostic read still stalls. False tone energy can send the guest down the dialing path.

## What the references say

Rockwell (official) defines index $1E D3 as TX empty and $0B D7 as tone detector energy. Fullsnes (single-source, nocash) maps them to $FB:C1BC and $FB:C196 and documents BIOS polling and index $1F configuration acknowledgment. The development wiki (single-source) gives whole-byte observations including $FB:C1B2=$46. The headless offline run behind HACK-0022 covers the two-mask approximation on MD only.

## How it could be settled

Cold-boot both inventory images against real disconnected boards and capture the even/odd accesses, data, drive masks, IRQ, configuration writes and self-test response through the first attempted dial. Compare the same sequence with a controlled dial-tone source and with the two settled status masks alone.

## Current implementation choice

The SNES adapter applies HACK-0022 through `top_cart::xband_asic`. The offline masks are $08/$08 at $FB:C1BC and $00/$80 at $FB:C196 for selected pump reads. The other responses and sufficiency of the masks remain open.
