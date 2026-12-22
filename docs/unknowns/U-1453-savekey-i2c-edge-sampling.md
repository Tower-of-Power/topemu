---
system: a2600
component: "SaveKey / AtariVox EEPROM"
question: "Falling-edge (Stella) vs rising-edge (Gopher2600) I²C sampling on simultaneous SDA+SCL writes: which do drivers/hardware require?"
impact: medium
impact_note: "lost EEPROM transactions corrupt saves"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1453 — SaveKey/AtariVox I²C sampling edge on simultaneous SWCHA writes

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

When a guest changes SDA and SCL in the same SWCHA write (the normal bit-bang pattern), which sampling edge and ordering does real 24LC256 hardware require — Stella's falling-edge sample with same-cycle clock-then-data pairing, or Gopher2600's rising-edge sample — and is the datasheet rising-edge behaviour distinguishable by any real driver?

## Why it matters

A wrong edge pairing turns legal START/STOP sequences into spurious bits for guests that change both lines together, corrupting EEPROM transactions (lost saves) in SaveKey/AtariVox homebrew.

## What the references say

Stella: bits sampled on SCL falling edge; simultaneous SDA+SCL writes detected by equal cycle stamps and applied clock-then-data (MicroChip24LC.hxx). Gopher2600: bits sampled on SCL rising edge from SWCHA traces (savekey.go Step). The 24LC256 datasheet describes standard I²C (data valid during SCL high). All three agree for guests that change SDA only while SCL is low.

## How it could be settled

Test ROM: bit-bang transactions using (a) compliant SDA-while-low pattern, (b) simultaneous-change pattern, (c) SDA change exactly on the SCL edge, against a real SaveKey on hardware; compare ACK/data. Or find driver source for shipped SaveKey games and check their phase ordering.

## Current implementation choice

Contract is Stella's model meanwhile (io.rs §11 items 52/55: same-cycle pairing clock-then-data, bits sampled and device drive changes only on SCL falling edges), tagged single-source (Stella). The write-cycle timer is separately fixed at the datasheet bound (ceil(5 ms × f_CPU), io.rs item 60) rather than Stella's fixed 5,965 cycles.
