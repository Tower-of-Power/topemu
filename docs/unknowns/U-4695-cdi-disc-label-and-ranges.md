---
system: cdi
component: "disc format"
question: "How is a bridge disc laid out, and how does a player recognise it?"
impact: medium
impact_note: "bridge layouts without an explicit system identifier and player application discovery"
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

[DICOM PS3.12 F.2.2.1](https://dicom.nema.org/medical/Dicom/2015c/output/chtml/part12/sect_F.2.2.html)
specifies the ISO 9660 primary volume's system identifier `CD-RTOS CD-BRIDGE` for
a disc with a CD-i application (official for that profile).
[psx-spx, CDROM Subchannels](https://psx-spx.consoledev.net/cdromformat/)
gives bridge discs the same table of contents type as CD-ROM XA, `$20`.

## Current behaviour

`LabelRecord::parse` handles native CD-i records. The
[importer](../../crates/top-content/src/disc/family/cdi.rs) recognises an
explicit bridge identifier in a validated primary volume. For a CD-i mount
it supplies type `$20` when track one has that label. It does not infer a
bridge from XA data alone or check whether the player can start the application.

## How to resolve

Read the bridge specification (White Book or the CD-ROM XA specification) and write the result
into the label module.
