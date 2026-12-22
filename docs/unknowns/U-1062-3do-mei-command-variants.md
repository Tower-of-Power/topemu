---
system: tdo
component: "MEI transport"
question: "Which seek/read formats, reset replies and cancellation/sense semantics occur on original drives?"
impact: high
impact_note: correct read and recovery
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1062 — MEI addressing, command cancellation and sense

- **Question** — Which MEI mechanisms accept standalone seek or READ with an LBA selector? What are the exact count/address semantics, response tags, sense byte roles, and reset/abort/flush lengths and ordering?
- **Why it matters** — Guessing the meaning of byte 4 can turn a seek mode into a much larger transfer or make a read wait indefinitely. Failure recovery also relies on knowing which queued bytes are still valid.
- **What the references say** — Portfolio passes binary MSF and a three-byte read count (official, vendor source). The [FZ-1 Technical Guide](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_technical_guide_us.pdf) specifies two-byte abort/flush replies and no reset reply (official). The [3DO drive survey](https://3dodev.com/documentation/hardware/opera/cdrom#commands) gives different MSF/LBA framing (single-source). Opera and MAME disagree on seek, the read count/address split, cancellation and detailed sense (single-source for each). See drive notes 3 and 4.
- **How it could be settled** — Blocked on hardware. Capture command and reply bytes for ordinary seeks, count/address boundary cases, empty transfers and a controlled abort/reset during a multi-sector read. Compare representative mechanisms using authored diagnostic data and known-good discs.
- **Current implementation choice** — Use the Portfolio/Opera MSF baseline, the guide's reply framing for the documented FZ-1 profile, and cancel active transfers on `0x09` Mode Set except page `0x03` during CD-DA (`drive.rs` note 3, `U-1078`). LBA multiplexing and physical cancellation timing remain unqualified.
