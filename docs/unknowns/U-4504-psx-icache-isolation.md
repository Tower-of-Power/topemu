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

- **Question** — With `IsC` set: what a load returns (the cached word regardless of its tag, or a miss value), what a byte or halfword store does to the cached word and its valid bits, and what a store does in tag test mode beyond invalidating the line.
- **Why it matters** — The firmware flushes the cache this way at start-up and after loading code. A wrong model leaves stale instructions in the cache.
- **What the references say** — The community specification describes the flush sequence and the two cache control bits involved (`doc`); it does not give the full semantics.
- **How it could be settled** — A test program that isolates the cache, writes patterns, and executes from the written lines.
- **Current implementation choice** — A load returns the stored cache word for the address, shifted to the addressed byte. A store with tag test mode set clears the valid bits of the line; without it, it replaces the addressed bytes of the stored word and leaves the tag alone.
