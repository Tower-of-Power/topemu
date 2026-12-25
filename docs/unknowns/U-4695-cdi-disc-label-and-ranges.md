---
system: cdi
component: "disc format"
question: "How is a bridge disc laid out, and how does a player recognise it?"
impact: medium
impact_note: "ordinary and ready discs are covered; a bridge disc cannot be identified"
filed_from: "[CD-i sector format](../../crates/top-cdi/src/sector.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4695 — Bridge disc layout

## Question

How is a bridge disc laid out, and how does a player recognise it?

## Why it matters

A bridge disc carries an ISO 9660 label next to the CD-i application. An importer that knows
only the plain CD-i label takes it for something else.

## What the references say

*CD-i Full Functional Specification* (Green Book), chapter III and appendix II.1, settles the
other parts of the first form of this question (official): the label, path table and directory
records, the file and channel numbers, and the coding information bytes. They are in
`top_cdi::label` and `top_cdi::sector`. The text does not describe a bridge disc.

The *CD-i Ready* application note (Philips and Sony, October 1991, marked tentative;
<https://icdia.co.uk/docs/>) settles the ready disc. Its layout and the player's test are in
the header of `top_cdi::sector`.

psx-spx says the table of contents of a bridge disc has disc type `$20`, as for CD-ROM XA.

## Current behaviour

`LabelRecord::parse` accepts only the `CD-I` identifier. Nothing recognises a bridge disc.

## How to resolve

Read the bridge specification (White Book or the CD-ROM XA specification) and write the result
into the label module.
