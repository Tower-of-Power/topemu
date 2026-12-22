# Atari 5200 boot smoke fixture

Build with ca65 and ld65 using `make -C testroms/a5200 OUT=/absolute/output/path`.
The generated objects and images stay in the output directory.

`hello.a52` is a raw 4 KiB type-20 payload. The last 25 bytes contain an
NTSC indicator, a 20-character ANTIC mode 7 title, two year digits and
the entry vector to `$B000`. The trailer requests the ordinary stock BIOS
logo path. Both that path and the explicit test monitor reach the same
entry point. The cartridge writes `$A5` to RAM at `$0080` and loops.

`reset.bin` is a separate, opt-in 2 KiB monitor for test harnesses. A
boot witness must observe the cartridge's mailbox write. It must not
treat the initial RAM value as success. The test monitor clears the
mailbox before jumping to the cartridge.

## Core acceptance

The synthetic reset test uses the instruction bytes and layout above. The
stock comparison in `top-core` is enabled by `TOPEMU_A5200_BIOS`, which must
point to the C019156 revision used by ORACLE0. When enabled,
`TOPEMU_A5200_ORACLE_DIR` must contain the research-side `probe.a52` and
`reset.csv` described in [ORACLE0](../../corpus/oracles/A5200.md). The test
checks the published identities before comparing the instruction-entry trace.
It also boots `hello` separately through the ordinary logo path.
