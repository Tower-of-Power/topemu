---
system: cdi
component: "disc format"
question: "What are the exact disc label fields, the bridge and ready-disc layouts, the valid file and channel numbers, and the coding information of data and video sectors?"
impact: high
impact_note: "no disc can be identified or started, and real-time channel selection cannot be written, without these"
filed_from: "[CD-i sector format](../../crates/top-cdi/src/sector.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4695 — Disc label, bridge and ready layouts, file and channel ranges

## Question

What are the exact disc label fields, the bridge and ready-disc layouts, the valid file and
channel numbers, and the coding information of data and video sectors?

## Why it matters

Starting a disc means reading the label, finding the path table and the boot file. Real-time
play selects sectors by file and channel number, and the video and data decoders read their
coding information byte. None of this can be implemented from the sector layout alone.

## What the references say

*CD-i Full Functional Specification* (Green Book), chapter II, §4 gives the sector layout and
the submode bits (official) and points elsewhere for the rest: file numbers to chapter III §4.4
and appendix II.1, channel numbers to chapter VII §2.2 and appendix II.1, coding information to
chapter V §6.3.1 (video) and chapter VI §4.2 (program-related data). Those parts, the disc
label of chapter III, and the bridge and ready-disc rules were not read in this run. The
specification is public, so this is reading work, not a hardware question.

## Current behaviour

`top_cdi::sector` carries the file, channel and coding bytes as plain numbers with no range
check and no decode. No label reader exists.

## How to resolve

Read chapter III (label, directories, file numbers), chapter VII §2.2 (channels), chapter V
§6.3.1, chapter VI §4.2 and appendix II.1 of the Green Book, and the bridge specification, and
write the result into the disc module header.
