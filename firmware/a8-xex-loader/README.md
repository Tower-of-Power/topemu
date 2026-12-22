<!-- SPDX-License-Identifier: MPL-2.0 -->

# Atari 8-bit XEX loader

Recipe `a8-xex-atr`, version 1. This project-authored loader occupies the
first three 128-byte sectors of a write-protected 720-sector ATR on D1.
The stock OS boots the three sectors to $0600 and reaches the loader
through DOSINI. The loader reads the remaining sectors through SIOV
($E459), using $0780–$07FF as its sector buffer.

Sector 4 starts an ordered stream of records. Each record contains the
little-endian start and inclusive end addresses, a byte that is 1 on the
last record and 0 otherwise, and the payload. Zero padding fills the rest
of the disk. The guest checks the RUNAD fallback before each copy and
checks INITAD after it, following [media rules 30–31][media]. A failed SIO read
returns to the OS without transferring control through RUNAD.

Version 1 accepts writes to $0800–$BFFF and $02E0–$02E3. Launch requires
writable RAM at the selected destinations. Disable BASIC when its mapping
would cover the payload. Stock OS boot and the guest load/INIT/RUN traces
are tracked in #1828.

## Reproduce the boot bytes

Run `./build.sh OUTPUT.bin` with ca65 and ld65 on PATH. The checked-in
Rust byte array represents the complete 384-byte output, including linker
padding. Check the output with `sha256sum OUTPUT.bin` against `sha256`.
To refresh `boot_bytes.rs`, retain its header and render the binary as
hexadecimal Rust array entries in groups of 16 bytes per line. Update the
recipe version when the guest loader or disk layout changes.

The source and generated ATR digests, recipe and version, and loader
binary digest are exposed by `XexDisk::identity` for ADR-0039 §6.

[media]: ../../crates/top-sio/src/media.rs
