---
system: cdi
component: "MCD212 visual effects"
question: "Do the colour key and the transparency bit follow a held pixel, and does a write to the cursor control register restart the blink period?"
impact: low
impact_note: "edges of keyed pictures under a mosaic effect, and the first blink of a cursor"
filed_from: "[MCD212 line renderer](../../crates/top-mcd212/src/render.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4625 — Pixel hold against the colour key, and the phase of the cursor blink

## Question

Do the colour key and the transparency bit follow a held pixel, and does a write to the cursor
control register restart the blink period?

## Why it matters

A keyed picture shown with a pixel hold has either full-resolution edges or edges as coarse as the
picture. The blink phase decides whether a cursor that a program has just enabled shows at once.

## What the references say

Motorola, *MCD212 Video Decoder and System Controller*, MCD212/D rev 0, 1995, §8.2 holds "the pixel
RGB value" and §8.4 compares every decoded pixel with the key (official); neither gives the order.
The Green Book, V.5.11.1.1, has the same wording. MAME at commit `6d6de13e5f38`,
`src/mame/philips/mcd212.cpp:690`, holds the colour and keeps the transparency of each original
pixel, and its blink counter runs on when the register is written. No measurement was found.

## Current behaviour

As in MAME for both points. The blink periods are counted in fields, as the datasheet writes them.

## How to resolve

A keyed test picture with a hold factor on a real player, and a program that enables a blinking
cursor at different fields.
