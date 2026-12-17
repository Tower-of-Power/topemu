# Atari 2600 timing fixtures

These project-authored fixtures use the same ca65 and ld65 V2.19 toolchain
as the NES fixtures. The expected results below come from the RIOT and
TIA specifications and ADR-0020. Run the tests on the core with:

```sh
make -C testroms/a2600
(cd "$HOME/.cache/topemu-scratch/369" && sha256sum -c "$OLDPWD/testroms/a2600/SHA256SUMS")
TOP_A2600_TESTROMS="$HOME/.cache/topemu-scratch/369" \
  top-cargo test -p top-core --lib a2600_ca65_roms -- --ignored --nocapture
```

| Fixture | Image | Expected result |
| --- | --- | --- |
| `timer.s` | 4 KiB | RIOT RAM at $80–$87 is `00 80 FF 80 FE 00 80 4A`. INTIM reads immediately before, on and after a wrap. A reload on a wrap preserves the flag and free run. |
| `mirrors.s` | 2 KiB | RIOT RAM at $81–$87 is `5A 5A FF 5A 2E 8C 36`. Results cover the stack and A5/A6 I/O mirrors, port B direction, TIA read decode and residue, and the mirrored cartridge byte. |
| `sync.s` | 4 KiB | Qualified VSYNC fall at Md tick 31,455 (h=15). Both INC WSYNC writes occur before RDY holds the next read. An RSYNC tail shortens the following line. With VSYNC held high, the next boundaries are forced at ticks 6,947,640 and 13,873,140. |

The tests also compare the uninterrupted and split traces, and replay
from Slot, Positional and File snapshots at the relevant Md edges.
The authored assembly and expected results are the repository fixtures.
