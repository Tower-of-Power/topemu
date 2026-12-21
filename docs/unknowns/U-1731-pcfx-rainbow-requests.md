# U-1731 — KING Rainbow transfer

**Question**

When are REQR, prefetch, block stop, and register relatch visible on the K-R bus?

**Why it matters**

Short blocks, split-screen playback and transfers crossing field boundaries can reveal stale stream bytes.

**What the references say**

Hudson requires a three-word guard because data can have been prefetched. Mednafen batches compressed reads, and PCFXemu's newer grant-based models describe emulator results rather than electrical captures. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Supply successive tagged blocks with distinct guard words, vary disable/restart around the block edge, and record KRAM accesses, REQR and HSYNC.

**Current implementation choice**

Preserve the documented 16-raster pipeline and continuous address within a run. Keep guard and in-flight request handling independent of the decoder's host execution timing.
