| SPDX-License-Identifier: MPL-2.0
| Cartridge that checks the audio setup left by a boot ROM. It writes only
| LTXD/RTXD sample pairs, leaving SCLK, SMODE and JOYSTICK as the boot ROM
| set them. The output must be non-silent on both channels.

    .equ RESULT, 0x100000
    .equ LTXD,   0xF1A14A         | low word of $F1A148 (right DAC)
    .equ RTXD,   0xF1A14E         | low word of $F1A14C (left DAC)

    .text
base:
    .fill 0x400, 1, 0xFF          | no startup block
    .long 0x04040404              | 32-bit ROM
    .long 0x00802000              | entry
    .long 0x00000001              | short start
    .fill base+0x2000-., 1, 0xFF

    clr.l   RESULT+4
    move.l  #0x4A544F4B,RESULT    | "JTOK"
    move.w  #0x4000,%d0
    move.w  #0xC000,%d1
1:  move.w  %d0,LTXD
    move.w  %d1,RTXD
    move.w  #255,%d2
2:  dbra    %d2,2b
    neg.w   %d0
    neg.w   %d1
    bra.s   1b
