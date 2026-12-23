---
system: md
component: "Lock-on and J-Cart"
question: "What drives an empty lock-on slot, which byte lane sets J-Cart TH, and what maps do Game Genie and Action Replay use?"
impact: medium
impact_note: "Sonic 3 saves, extra pads, cheat carts"
---
# U-0164 — Lock-on residue, J-Cart lanes, Game Genie and Action Replay

- System: `md`
- Component: Lock-on and J-Cart
- Impact: **medium** — Sonic 3 saves, J-Cart pads and cheat carts
- Source keys: Plutiedev lock-on page (`single-source`); Genesis-Plus-GX lock-on and `jcart_write` (`single-source`); PicoDrive J-Cart (`single-source`).

## Question

What drives an empty lock-on slot, which strobes are forwarded to the top cart, and what is the J-Cart TH lane on an even-byte write? What register map, enable switch and patch window do retail Game Genie and Action Replay boards use?

## Why it matters

Plutiedev describes D0 clear as the locked cart's upper 2 MiB at `$200000–$3FFFFF`, and D0 set as a 256 KiB patch only at `$300000–$3FFFFF`. The emulator model overlays a patch image and does not apply that physical offset itself. J-Cart TH is bit 0 of the value the handler receives: D0 on a word or odd-byte write, D8 on an even-byte write. Game Genie and Action Replay are separate lock-on-class devices and have no behaviour in the cartridge spec. Genesis Plus GX resets them. Their handlers were not used as a behaviour source in this review.

## What the references say

- **Plutiedev** — upper-half forwarding, patch mirror, and pass-through of the save register (`single-source`).
- **Genesis Plus GX `jcart_write`** — masks bit 0 and drives both extra pads' TH. Byte and word handlers share that function (`single-source`).
- **PicoDrive** — word and byte J-Cart paths disagree with each other and with Genesis Plus GX (`single-source`). See the cartridge spec divergence D6.
- **Game Genie and Action Replay** — present as reset hooks only in the files inspected. Retail maps were not re-derived (`unknown`).

## How it could be settled

Trace an original lock-on adapter with and without a top cart, with two different pad inputs, and with SRAM D0 both ways. Capture even-byte, odd-byte and word writes at `$38FFFE`. For the cheat devices, compare two public references and then a PCB trace where they disagree.

## Current implementation choice

An empty lock-on edge drives nothing, so the bus keeps its residue. `$A130F1` writes reach both units (`crates/top-cart/src/lock_on.rs`). J-Cart TH takes bit 0 of the value the handler receives. Game Genie and Action Replay boards are not modelled. No hack is registered for this behaviour.
