---
system: jaguar
component: "OP malformed lists"
question: "How do invalid type/depth, null or cyclic links, and misaligned headers behave?"
impact: medium
impact_note: "observe the last fetched phrase, writes and IRQ on synthetic malformed lists."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2836 — Jaguar OP malformed lists and addressing

- System — `jaguar`
- Impact — medium
- Source and contract — [OP spec](../../crates/top-tom/src/op.rs), quirks 1 and 7

## Question

How does Tom handle a null or cyclic list, reserved object types and depths,
misaligned headers, and transfers outside fitted memory?

## Current implementation choice

Align OLP to a phrase, retain address bits 23:22 on LINK and leave physical
address mapping to the board. Terminate on a null cursor, fall through reserved
types and bound cycles by HDB or a 30,000-object limit if HDB does not recur. Skip an active misaligned fixed
header or reserved depth without row writeback and expose its address through
the OP diagnostic. An IWIDTH of zero selects one phrase. In RGB24 mode
discard a clipped pair as a unit at either line-buffer edge.

## How it could be settled

Issue malformed and high-address lists on a resettable fixture and watch the
last fetch and write strobes, OB, IRQ pins and native line-buffer words.
