---
system: dc
component: "PowerVR2 video output"
question: "Which two bits of fb_concat extend the six bits of green in the 565 frame buffer format?"
impact: low
impact_note: "at most three steps of 255 in the green of a 565 picture, only with a non-zero fb_concat"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5242 — PowerVR2: `fb_concat` and the green component

- **Question** — When the display reads a 565 pixel, are the two low bits of green the bits 1:0 of `fb_concat` or its bits 2:1? What is the level of the CHROMA pin for formats without alpha?
- **Why it matters** — It changes the shown colours by up to three steps when a program sets `fb_concat`.
- **What the references say** — The `FB_R_CTRL` table of the system architecture document names `fb_concat[1:0]`, in a sentence that also lists green with three bits by mistake. The offline reference renderer adds `fb_concat` shifted right by one, which is bits 2:1. The document defines the chroma compare for the 32-bit format only.
- **How it could be settled** — A capture of the digital video output with a 565 picture and `fb_concat` of 1 and of 4.
- **Current implementation choice** — Bits 1:0, and a chroma level of 1 without alpha (`crates/top-pvr2/src/readout.rs`, quirks 3 and 4).
