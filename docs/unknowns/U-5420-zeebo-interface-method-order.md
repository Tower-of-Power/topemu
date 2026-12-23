---
system: zeebo
component: "BREW interfaces"
question: "What is the exact method order and class identifier of each BREW interface a game can call (shell, file manager, file, display, bitmap, media, sound, HID, EGL, GL, thread, signal, sockets and the rest of the supported list)?"
impact: high
impact_note: "a wrong slot calls the wrong function; every interface table depends on it"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5420 — BREW interfaces: interface method order

- **Question** — What is the exact method order and class identifier of each BREW interface a game can call (shell, file manager, file, display, bitmap, media, sound, HID, EGL, GL, thread, signal, sockets and the rest of the supported list)?
- **Why it matters** — A wrong slot calls the wrong function; every interface table depends on it.
- **What the references say** — The developer guide lists about 130 supported interfaces by name. The public API reference lists methods per interface; the binary slot order is fixed by the public SDK headers. Only the three base tables (base, module, applet) are recalled with confidence.
- **How it could be settled** — Transcribe each table from the public API reference and SDK header, one interface per ticket, and check the result with a probe applet built with a free toolchain.
- **Current implementation choice** — Tables exist as data only for the interfaces whose order is sourced; a call through a table that is not yet transcribed stops the session with the interface and slot in the diagnostic.
