---
system: vb
component: "VIP drawing"
question: "Which frame-buffer pair is displayed first after reset, and when does the toggle happen?"
impact: medium
impact_note: "first frames after boot"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4129 — Frame buffer selection after reset

**Question** — Which pair is shown first after reset, and does the toggle happen exactly when the game frame starts?

**Why it matters** — The first pictures after boot, and software that draws into the frame buffer itself.

**What the references say** — Sacred Tech Scroll, read in full on 2026-12-24 (doc-verified): both points need research; the toggle "may occur when FCLK goes high". Mednafen 1.32.1 (`src/vb/vip.cpp:1435-1455`): the pairs toggle when a game frame starts with drawing enabled, and a drawing reset toggles them too (single-source).

**How it could be settled** — A test program that reads the busy flags of DPSTTS and XPSTTS after reset and after XPRST.

**Current implementation choice** — Pair 0 first; toggle at GAMESTART when drawing is enabled; XPRST does not toggle.
