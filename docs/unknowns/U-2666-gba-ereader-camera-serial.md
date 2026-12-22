---
system: gba
component: "e-Reader camera serial edge cases and revisions"
question: "What are the camera's power-on values, ACK and retry timing during capture, undocumented register aliases, and production Type 2 behaviour?"
impact: unrated
filed_from: "e-Reader spec (#475)"
---
# U-2666 — e-Reader camera serial edge cases and revisions

**Question.** What are the camera's power-on values, ACK and retry timing during capture, undocumented register aliases, and production Type 2 behaviour?

**Why it matters.** Firmware may adjust exposure through undocumented measurements or retry a transaction while scanning. Camera register initialization can differ across revisions.

**What the references say.** GBATEK documents the Type 1 transactions and reports unstable register reads. It documents Type 2 firmware settings without confirming a production device. The pinned mGBA source implements a partial direction and ACK model and a subset of Type 1 registers.

**How it could be settled.** Capture SDA and SCL through setup and active scan on several boards. For Type 2, identify a physical unit or compatible module and record its power-on map and responses.

**Current implementation choice.** Model the documented indexed read/write transactions and the named register latches, with stable digital signalling and default zero for unresolved measurements.
