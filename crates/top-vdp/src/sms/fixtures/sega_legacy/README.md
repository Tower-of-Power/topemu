# I-SG0 Sega legacy baseline

Baseline commit `fef0410f0bcd60b434db42c29c8c3b5eaad81168` on `origin/main`.
The twelve cases were recorded with that commit's renderer, before extracting
any picture operations. They describe the emulator baseline for ADR 0015.
The stimuli in `../../tests/sega_legacy_golden.rs` are generated data uploaded
through the VDP ports. Each NTSC revision receives the same script for each mode.

Every script enters its legacy mode from Mode 4 near the line latch, crosses
a field boundary and returns to Mode 4. At field 1, line 72, dot 57 (zero-based),
the script saves a File image at an exclusive cut after issuing a VRAM prefetch.
The image includes the original SVDP chunk, VRAM and CRAM. The test compares
every byte, loads the original into a fresh matching VDP, checks exact File
compatibility and reruns the suffix with the same captured prefix.

Each text file contains the schema and state digests at that cut, XXH64 of
the emitted sample stream, and XXH64 of each caller-owned capture, including
the uncaptured suffix of field 2. Sample records are tick (LE u64), line and
x (LE u16), then a signal tag and LE u16 colour. Captures contain the same
three-byte signal encoding in raster order, with tag zero for absent pixels.
The remaining lines log readable status and IRQ changes and actual port reads.
The five read bytes are status, status again, data, V counter and H latch.
