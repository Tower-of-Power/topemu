---
system: psx
component: "CPU instruction cache"
question: "What exactly do loads and stores do while the cache is isolated?"
impact: medium
impact_note: "firmware cache flush; programs that inspect the cache"
filed_from: "[CPU specification](../../crates/top-r3000/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4504 — Data accesses with the cache isolated

- **Question** — With `IsC` set, what do byte and halfword loads and stores do to the cached words and to the tag, and what do the lock and invalidation mode bits of the cache control word change?
- **Why it matters** — The firmware flushes the cache this way at start-up and after loading code. A wrong model leaves stale instructions in the cache.
- **What the references say** — The community specification gives the word forms: without the tag bit the cached words are read and written, with it a store writes the address and the valid bits of the tag and a load returns the valid bits and a match bit (`doc`). It does not describe narrow accesses or the lock and invalidation modes.
- **How it could be settled** — A test program that isolates the cache, writes patterns, and executes from the written lines.
- **Current implementation choice** — Word accesses follow the specification. A narrow load returns the addressed bytes of the word a word load would return. A narrow store without the tag bit replaces the addressed bytes; with it, the valid bits come from the low bits of the shifted data. The other mode bits have no effect.
