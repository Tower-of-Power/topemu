# Atari 2600 timing fixtures

These project-authored fixtures use the same ca65 and ld65 V2.19 toolchain
as the NES fixtures. The expected results below come from the RIOT and
TIA specifications and ADR-0020. Run the tests on the core with:

```sh
export TOP_A2600_TESTROMS="$HOME/.cache/topemu-scratch/371"
make -C testroms/a2600 OUT="$TOP_A2600_TESTROMS"
(cd "$TOP_A2600_TESTROMS" && sha256sum -c "$OLDPWD/testroms/a2600/SHA256SUMS")
top-cargo test -p top-core --lib a2600_ca65 -- --ignored --nocapture
top-cargo test -p top-core --lib a2600_tier2_ca65 -- --ignored --nocapture
```

| Fixture | Image | Expected result |
| --- | --- | --- |
| `timer.s` | 4 KiB | RIOT RAM at $80–$87 is `00 80 FF 80 FE 00 80 4A`. INTIM reads immediately before, on and after a wrap. A reload on a wrap preserves the flag and free run. |
| `mirrors.s` | 2 KiB | RIOT RAM at $81–$87 is `5A 5A FF 5A 2E 8C 36`. Results cover the stack and A5/A6 I/O mirrors, port B direction, TIA read decode and residue, and the mirrored cartridge byte. |
| `sync.s` | 4 KiB | Qualified VSYNC fall at Md tick 31,455 (h=15). Both INC WSYNC writes occur before RDY holds the next read. An RSYNC tail shortens the following line. With VSYNC held high, the next boundaries are forced at ticks 6,947,640 and 13,873,140. |
| `eeprom.s` | 4 KiB | RAM at $80–$86 is `10 A5 FF 81 3C 7E 42`. The program checks SDA around the ninth clock, writes one byte and a wrapping page, polls for write completion, then reads both regions back. $87 counts NAKs while busy. |
| `keypad.s` | 4 KiB | RAM at $80–$83 is `03 05 06 03` for the supplied four-row matrix. Each value packs the two analog column levels and the digital column level. |
| `driving.s` | 4 KiB | RAM at $80–$84 is `30 10 00 20 30`. The host advances the wheel one detent between each guest sample. |
| `pointer.s` | 4 KiB | RAM at $80–$8B holds SWCHA D7–D4 with the pin-6 level in bit 0, one sample per line, for a pointing device in the left jack. Trak-Ball: `41 61 41 71 51 91 51 50 60 61 61 61`. Atari mouse: `01 11 31 21 31 71 F1 C1 81 80 81 81`. Amiga mouse: `01 81 A1 21 A1 E1 F1 51 11 10 11 11`. The host sends the motion scripts in `check_tier_b_roms` (spec §8 items 37 to 40). |
| `mindlink.s` | 4 KiB | RAM at $80–$93 holds SWCHA & $C0 before and after each of 19 SWCHA writes with pin 1 high. With the power-on word 0x2A00: `C0`, then bits 0 to 15 of the word on D7 with D6 low, then zeros (no wrap). With a host-reloaded word the first sample already shows bit 0 (spec §10 items 47 to 49). |
| `compumate.s` | 4 KiB | With the keyboard in both jacks, keys (column, row) 0,0 3,1 3,3 5,2 9,3 down and Function held: RAM $80–$89 is `0C 0C 0C 00 0C 0C 0C 0C 0C 04` (SWCHA D3/D2 = rows 3/1), $90–$99 is `40 C0 C0 C0 C0 80 C0 C0 C0 C0` (INPT4/INPT5 = rows 0/2) and $A0–$A3 is `80 80 80 00` (Function pressed reads high, Shift released reads low). The column counter is reset with D5 and clocked on D6 edges (spec §9 items 42 to 46). |
| `cells.s` | 4 KiB | VID2 `cfa01ce948e7674c`. PF2 written at x=46 reaches the x=48 sample. Code $27 occupies x=48–79 and 128–159. |
| `late.s` | 4 KiB | VID2 `c8824052ec5944a3`. RESBL lights x=2. HMOVE at h=219 starts at 225 and delivers eight pulses from h=0 without a bar. The next line lights x=154. |
| `audio.s` | 4 KiB | AUD1 `a4998ca86a0ca421` over the 249 frames of the first 833,145 ticks (80 lines and 12,345 ticks), from index 0. Channel 0 runs divide-by-two with AUDF stepping each line and a mid-line AUDV toggle. Channel 1 runs poly9 with an AUDV ramp. The expected PCM comes from a per-clock model written from `top-tia` §10, driven by the writes the CPU commits. |
| `beam.s` | 4 KiB | Event viewer fixture (#399). Nine kernel lines make the same five chip accesses at the same colour clocks: TIA write COLUBK at 18, COLUPF at 33, RIOT read SWCHB at 45, RIOT write TIM64T at 57 and TIA write WSYNC at 72. Each such line runs 24 of its 76 CPU cycles and WSYNC holds the other 52. The frame has three VSYNC lines, four blank lines, ten kernel lines and four overscan lines; the VSYNC fall at clock 15 ends the field. Checked by the `top-session` and `top-ui` event viewer tests, which include the assembled bytes from `beam_code.in`. |
| `bank4k.s` | 16–256 x 4 KiB | One copy per bank (`make` builds EF, DF, BF, F0, SB, X07, MDM, FC). RAM $80+ holds the identity byte of each visited bank: EF `01 07 0F 00`, DF `0F 14 1F 00`, BF `01 21 3F 00`, F0 `0F 00 01 02`, SB `1F 03 11 00`, X07 `00 05 0E 02`, MDM `00 02 05 07 02 02`, FC `00 03 06 01`. The first byte of SB, X07 and MDM is not checked: the cold 6507 fetches from a seeded PC during reset and may already have switched. |
| `bank3e.s` | 10 KiB (3E), 8 KiB (3E+) | 3E: `03 01 5A 5A 02` (ROM bank, ROM bank, RAM write then read, RAM bank survives a switch, ROM bank). 3E+: `05 06 5A 5A` (two ROM segments, then one RAM cell through the write port, the read port, and a second segment). |
| `multi2k.s` | 8 KiB (4IN1), 16 KiB (8IN1) | Each 2 KiB slice stores its game number at $80. After n host power cycles slice n modulo the game count boots. |
| `bank4k.s` (CM, FA2) | 16 KiB (CM), 28 KiB (FA2) | CM: `03 01 02 00 5A 5A` (boot bank 3, three SWCHA selections, then RAM write enabled, RAM read-only). FA2: `00 03 06 01 42 00` (bank walk, then a flash write and read-back of RAM offset 0 through the busy bit, command byte cleared). |
| `wd.s` | 8 KiB | `00 01 5A 01 02 04 5A 07`: layout 0 windows, RAM ports, layout 1 after three cycles, layout 3, RAM over window 0. |
| `fourafty.s` | 128 KiB | `00 FF 18 FA EF 97 31 00 97`: reset windows, low slice 3, high page 5, middle slice 2, low RAM, high RAM, and back. |
| `dpc.s` | 10 KiB | `FF FF FF 00 03 07 04`: fetcher 0 flag at low byte 5 (top), 4, 3 and 2 (bottom), the generator after a reseed, and the level of a gated music fetcher. The display ROM is zero. |
| `faults.s` | 4 KiB (8 KiB for 5 and 10) | Guest-fault detector fixtures (#409), one image per rule, assembled with `-D FAULT=n`. Each report is checked by the `faults` tests of the `top-session` A2600 tests, which hold the assembled code of each variant. 0: the idioms that must report nothing (clearing loop with TXS and PHA, BIT and LDA on a TIA input for bit 7 only, TXS and PHP to `$011D`, HMOVE then HMxx a line later, an INTIM wait). 1: a steady field of 263 lines. 2: a VSYNC pulse of two lines. 3: `LDA CXM0P` then `BEQ`. 4: `LDA $80` before any write. 5: `LDA $FFF8,X` on an F8 cartridge. 6: a KIL opcode. 7: three pushes from `$82`, the third taking the pointer to `$7F`. 8: INTIM read in the wrap cycle (`LDA #13`, `STA TIM1T`, five `NOP`, `LDA INTIM`). 9: HMP0 written five cycles after HMOVE. 10: a `NOP` at `$FFF7` whose dummy read is the F8 hotspot at `$FFF8`. 11: two nested `JSR` from `$82`; the second takes the pointer from `$80` to `$7E` through `$0180`. |

The VID2 checks use the second qualified field, from h=15 to h=15,
including the 675-tick opening offset and all horizontal blank clocks.
Both kernels draw 256 rows in a 262-line field. The oracle constructs the
expected rows from TIA §§2, 4, 6 and 7 independently of the chip model.
These are spec-derived expectations. The research-side black-box check
(#991) ran both images in Stella at `d3b63f664e7a9ea77f19bd7d568ac2fef88d0137`:
every row of the 228-row window it displays (rasters 23..250) matches, so
the PF2 edge at x=46 and the late HMOVE at h=219 stand. Rasters outside
that window are not observable there. Details: `top-tia` reference 31.

The tests also compare the uninterrupted and split traces, and replay
from Slot, Positional and File snapshots at the relevant Md edges.
The authored assembly and expected results are the repository fixtures.

The Cortex-M core tests (issue #1147) keep their own Thumb sources, images and
`SHA256SUMS` in `elf/core/`; see `elf/core/README.md`.
