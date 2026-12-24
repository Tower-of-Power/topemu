---
system: cdi
component: "disc format"
question: "How are bridge discs and CD-i Ready discs laid out, and how does a player recognise each?"
impact: medium
impact_note: "ordinary CD-i discs are covered; bridge and ready discs cannot be identified"
filed_from: "[CD-i sector format](../../crates/top-cdi/src/sector.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4695 — Bridge and ready-disc layouts

## Question

How are bridge discs and CD-i Ready discs laid out, and how does a player recognise each?

## Why it matters

A bridge disc carries an ISO 9660 label next to the CD-i application, and a ready disc looks
like an audio disc. An importer that knows only the plain CD-i label takes both for something
else.

## What the references say

*CD-i Full Functional Specification* (Green Book), chapter III and appendix II.1, settles the
other parts of the first form of this question (official): the label, path table and directory
records, the file and channel numbers, and the coding information bytes. They are in
`top_cdi::label` and `top_cdi::sector`. Neither text describes a bridge or a ready disc. The
technical note on ready discs is listed at <https://icdia.co.uk/docs/>; it was not read because
the site did not answer on 2026-12-24.

## Current behaviour

`LabelRecord::parse` accepts only the `CD-I` identifier. Nothing recognises the two other
kinds.

## How to resolve

Read the ready-disc note and the bridge specification, and write the result into the label
module.
