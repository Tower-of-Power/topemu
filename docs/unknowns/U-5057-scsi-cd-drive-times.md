---
system: pippin
component: "SCSI CD drive"
question: "What are the seek, start-up and command times of the drives, and what does MODE SELECT do with fixed bits?"
impact: medium
impact_note: "loading times"
filed_from: "[SCSI CD drive specification](../../crates/top-scsi-cdrom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5057 — Times of a SCSI CD drive

- **Question** — How long do a seek, the start of a stopped disc and the handling of a command take? How long does a drive wait for the next sector after its buffer was full? Does MODE SELECT refuse a list that changes a fixed bit, or ignore the bit?
- **Why it matters** — Loading times, and software that plays from the disc while it reads. A refused MODE SELECT can stop a driver.
- **What the references say** — The SCSI-2 standard leaves times to the maker and asks for an error when a list changes a fixed bit. MAME `43299ee9` has no seek time and accepts every list (`src/devices/bus/nscsi/cd.cpp`).
- **How it could be settled** — The makers' manuals of the drives; a test program on a console that times reads at growing distances and sends lists with fixed bits changed.
- **Current implementation choice** — The profile sets the times. The plain profile has round values: 0.2 ms for a command, 20 ms for a short and 400 ms for the longest seek, one second to start. After a full buffer the next sector is there at once. Fixed bits are ignored.
