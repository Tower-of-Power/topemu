---
system: a8
component: "6520 C2 mode-change edge history on silicon"
question: "How long does the CA2 or CB2 output history survive before a switch to input can set the corresponding IRQ flag? Does that lifetime vary between 6520 revisions or with the loading on C2?"
impact: unrated
---
# U-3315 — 6520 C2 mode-change edge history on silicon

## Question

How long does the CA2 or CB2 output history survive before a switch to input
can set the corresponding IRQ flag? Does that lifetime vary between 6520
revisions or with the loading on C2?

## Why it matters

Software may leave the line driven high for many cycles before selecting input.
A pending bit 6 can assert IRQ as soon as the relevant enable is set, even with
the external control lines idle.

## What the references say

- The [Altirra Hardware Reference Manual, 2026-01-02, §2.5, p. 36](https://virtualdub.org/downloads/Altirra%20Hardware%20Reference%20Manual.pdf)
  describes a recent forced-low state for CA2's rising-edge input case and
  specifies a driven low-to-high sequence for CB2. It gives no cycle limit.
  Single-source (Altirra manual).
- [Altirra 4.40](https://virtualdub.org/downloads/Altirra-4.40-src.7z),
  `src/Altirra/source/pia.cpp:629–735`, retains the history until a qualifying
  control write consumes or discards it. Elapsed time alone has no effect.
  Single-source (Altirra implementation).
- The [Rockwell 1987 Controller Products Databook, R6520, Figure 4](https://ftpmirror.your.org/pub/misc/bitsavers/components/rockwell/_dataBooks/1987_Rockwell_Controller_Products_Databook.pdf#page=168)
  defines C2 edge selection and flags, with no description of this history.
  Official for the normal control modes.

## How it could be settled

Hold C1 high and attach a known pull-up to C2. On CB2, write CRB = `34` then
`3C`, wait a swept number of Φ2 cycles, and write `0C`. Read CRB bit 6
without first reading PB, and capture CB2 and IRQB on a logic analyser.
Run the same sweep with CRA = `34` then `1C` for CA2. Record the chip
marking and supply and repeat with different pull-ups. Include controls
that skip the initial forced-low write.

## Current implementation choice

Follow the Altirra 4.40 control-write history with no elapsed-cycle timeout.
