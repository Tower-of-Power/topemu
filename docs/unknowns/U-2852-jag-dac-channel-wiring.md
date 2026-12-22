---
system: jaguar
component: "Jerry: audio output"
question: "On a retail console, is the word written to `$F1A148` heard on the left or the right?"
impact: high
impact_note: a wrong choice swaps stereo in every game
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2852 — Which speaker `$F1A148` drives

- System — `jaguar`
- Impact — high — a wrong choice swaps stereo in every game
- Source keys and contract — `crates/top-jerry/src/lib.rs`

## Question

On a retail console, is the word written to `$F1A148` heard on the left or the right?

## Why it matters

Stereo placement in all audio.

## What the references say

The Software Reference Manual v2.4 p.72 says `$F1A148` is the right DAC, swapped on purpose; MAME agrees. Virtual Jaguar puts it on the left.

## How it could be settled

A console ROM that writes a tone to `$F1A148` only, recorded from the line outputs.

## Current implementation choice

`$F1A148` is right, `$F1A14C` is left (official).
