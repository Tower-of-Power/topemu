// SPDX-License-Identifier: MPL-2.0
//! # `TopEmu` cartridge OS for the Atari XEGS
//!
//! This is an original 6502 program. The const initializer places its routines
//! in a 16 KiB OS socket. SALLY fetches every instruction, including reset,
//! the cartridge calls and the interrupt handlers, through the ordinary bus.
//!
//! ## Boot contract
//!
//! 1. The board maps the reset vector at `$FFFC`. Set the stack, clear the OS
//!    workspace and prepare the PIA latch **before** driving PORTB so that the
//!    OS stays visible. TRIG3 reports the cartridge's upper window. High
//!    confidence from the board and cartridge specifications \[1]\[2].
//! 2. With RD5 asserted and `$BFFC` zero, call the initialization vector at
//!    `$BFFE`. On return, recheck RD5 and call the run vector at `$BFFA` if
//!    `$BFFD` bit 2 is set. Both vectors are little-endian. The autostart
//!    sequence follows the stock boot fixture \[3]. Parking after a return
//!    or with no runnable cartridge is a project choice.
//! 3. This OS provides the RAM interrupt vectors, vertical clock, display
//!    and two-stick shadows used below \[4]\[5]. `SETVBV` supports the immediate
//!    and deferred vertical blank vectors (6 and 7). Vector addresses and register
//!    assignments are documented interfaces. The reset defaults, order of
//!    shadow updates and cycle counts are specific to this implementation.
//!    Cartridges needing the stock font, editor, device handlers, math pack,
//!    timer services or private OS routines still need the Atari OS.
//!
//! ## References
//!
//! 1. `crates/top-machine-a8/src/lib.rs:21-100,151-168` (decode, RD5, reset).
//! 2. `crates/top-cart/src/a8/mod.rs:5-21,67-71` (cold cartridge windows).
//! 3. `crates/top-machine-a8/tests/stock_boot.rs:232-238` (autostart trailer).
//! 4. `crates/top-probe/src/a8/names.rs:16-45,66-151` (OS and chip equates),
//!    Atari System Reference Manual, Appendix B, "OS Equates".
//! 5. `crates/top-antic/src/lib.rs:25-39,527-532,544-546` (DMA, NMI and beam).

type Image = [u8; 0x4000];

const fn place(rom: &mut Image, address: usize, code: &[u8]) {
    let mut i = 0;
    while i < code.len() {
        rom[address - 0xc000 + i] = code[i];
        i += 1;
    }
}

/// The complete OS socket, including the unused self-test window.
/// Keep the instruction boundaries and operands together.
#[rustfmt::skip]
pub static OPEN_OS: Image = {
    let mut rom = [0xff; 0x4000];
    place(&mut rom, 0xc000, &[
        0x78, 0xd8,             // SEI, CLD
        0xa2, 0xff, 0x9a,       // LDX #$FF, TXS
        0xe8, 0x8a,             // INX, TXA (X = A = 0)
        0x8d, 0x0e, 0xd4,       // STA NMIEN
        0x8d, 0x00, 0xd4,       // STA DMACTL
        0x8d, 0x0e, 0xd2,       // STA IRQEN
        0x8d, 0x0f, 0xd2,       // STA SKCTL
        0x8d, 0x1d, 0xd0,       // STA GRACTL (release trigger latches)
        0x8d, 0x1f, 0xd0,       // STA CONSOL
        0x95, 0x00,             // clear: STA $00,X
        0x9d, 0x00, 0x02,       // STA $0200,X
        0x9d, 0x00, 0x03,       // STA $0300,X
        0xe8, 0xd0, 0xf5,       // INX, BNE clear
        0xa9, 0x3c,             // LDA #$3C (select port registers)
        0x8d, 0x02, 0xd3,       // STA PACTL (PORTA stays input)
        0x8d, 0x03, 0xd3,       // STA PBCTL
        0xa2, 0xff,             // LDX #$FF
        0x8e, 0x01, 0xd3,       // STX PORTB (OS on, BASIC and game off)
        0xa0, 0x38,             // LDY #$38
        0x8c, 0x03, 0xd3,       // STY PBCTL (select DDR)
        0x8e, 0x01, 0xd3,       // STX DDRB
        0x8d, 0x03, 0xd3,       // STA PBCTL (select port)
        0x8e, 0xfc, 0x02,       // STX CH (no key)
        0x86, 0x11,             // STX BRKKEY
        0xa9, 0x03,             // LDA #3
        0x8d, 0x32, 0x02,       // STA SSKCTL
        0x8d, 0x0f, 0xd2,       // STA SKCTL (leave POKEY initialization)
        0xa9, 0x80,             // LDA #$80 (reserve both cartridge windows)
        0x85, 0x6a,             // STA RAMTOP
        0x8d, 0xe4, 0x02,       // STA RAMSIZ
        0x8d, 0xe6, 0x02,       // STA MEMTOP+1
        0xa9, 0x07,             // LDA #7
        0x8d, 0xe8, 0x02,       // STA MEMLO+1
        0xa9, 0x30,             // LDA #<$C130 (RTI)
        0x8d, 0x00, 0x02,       // STA VDSLST
        0x8d, 0x16, 0x02,       // STA VIMIRQ
        0xa9, 0xc1,             // LDA #>$C130
        0x8d, 0x01, 0x02,       // STA VDSLST+1
        0x8d, 0x17, 0x02,       // STA VIMIRQ+1
        0xa9, 0x5f,             // LDA #<SYSVBV
        0x8d, 0x22, 0x02,       // STA VVBLKI
        0xa9, 0x62,             // LDA #<XITVBV
        0x8d, 0x24, 0x02,       // STA VVBLKD
        0xa9, 0xe4,             // LDA #>SYSVBV
        0x8d, 0x23, 0x02,       // STA VVBLKI+1
        0x8d, 0x25, 0x02,       // STA VVBLKD+1
        0xa9, 0x40,             // LDA #$40
        0x8d, 0x0e, 0xd4,       // STA NMIEN (vertical blank)
        0x58,                   // CLI
        0xad, 0x13, 0xd0,       // LDA TRIG3
        0xf0, 0x17,             // BEQ idle
        0xad, 0xfc, 0xbf,       // LDA $BFFC
        0xd0, 0x12,             // BNE idle
        0x20, 0xc0, 0xc0,       // JSR init
        0xad, 0x13, 0xd0,       // LDA TRIG3
        0xf0, 0x0a,             // BEQ idle
        0xad, 0xfd, 0xbf,       // LDA $BFFD
        0x29, 0x04,             // AND #4
        0xf0, 0x03,             // BEQ idle
        0x20, 0xc3, 0xc0,       // JSR run
        0x4c, 0xc6, 0xc0,       // idle: JMP park
    ]);
    place(&mut rom, 0xc0c0, &[
        0x6c, 0xfe, 0xbf,       // init: JMP ($BFFE)
        0x6c, 0xfa, 0xbf,       // run:  JMP ($BFFA)
        0x4c, 0xc6, 0xc0,       // park: JMP park
    ]);

    place(&mut rom, 0xc100, &[
        0x2c, 0x0f, 0xd4,       // BIT NMIST
        0x10, 0x03,             // BPL vertical
        0x6c, 0x00, 0x02,       // JMP (VDSLST)
        0x48, 0x8a, 0x48,       // vertical: PHA, TXA, PHA
        0x98, 0x48, 0xd8,       // TYA, PHA, CLD
        0x8d, 0x0f, 0xd4,       // STA NMIRES
        0x6c, 0x22, 0x02,       // JMP (VVBLKI)
    ]);
    place(&mut rom, 0xc120, &[0x6c, 0x16, 0x02]); // JMP (VIMIRQ)
    place(&mut rom, 0xc130, &[0x40]);             // RTI
    place(&mut rom, 0xc140, &[
        0xe6, 0x14, 0xd0, 0x06, // INC RTCLOK+2, BNE display
        0xe6, 0x13, 0xd0, 0x02, // INC RTCLOK+1, BNE display
        0xe6, 0x12,             // INC RTCLOK
        0xa2, 0x08,             // display: LDX #8
        0xbd, 0xc0, 0x02,       // colours: LDA PCOLR0,X
        0x9d, 0x12, 0xd0,       // STA COLPM0,X
        0xca, 0x10, 0xf7,       // DEX, BPL colours
        0xad, 0x6f, 0x02,       // LDA GPRIOR
        0x8d, 0x1b, 0xd0,       // STA PRIOR
        0xad, 0xf3, 0x02,       // LDA CHACT
        0x8d, 0x01, 0xd4,       // STA CHACTL
        0xad, 0xf4, 0x02,       // LDA CHBAS
        0x8d, 0x09, 0xd4,       // STA CHBASE
        0xad, 0x30, 0x02,       // LDA SDLSTL
        0x8d, 0x02, 0xd4,       // STA DLISTL
        0xad, 0x31, 0x02,       // LDA SDLSTH
        0x8d, 0x03, 0xd4,       // STA DLISTH
        0xad, 0x2f, 0x02,       // LDA SDMCTL
        0x8d, 0x00, 0xd4,       // STA DMACTL
        0xad, 0x00, 0xd3,       // LDA PORTA
        0xaa, 0x29, 0x0f,       // TAX, AND #$0F
        0x8d, 0x78, 0x02,       // STA STICK0
        0x8a, 0x4a, 0x4a,       // TXA, LSR, LSR
        0x4a, 0x4a,             // LSR, LSR
        0x8d, 0x79, 0x02,       // STA STICK1
        0xad, 0x10, 0xd0,       // LDA TRIG0
        0x8d, 0x84, 0x02,       // STA STRIG0
        0xad, 0x11, 0xd0,       // LDA TRIG1
        0x8d, 0x85, 0x02,       // STA STRIG1
        0x6c, 0x24, 0x02,       // JMP (VVBLKD)
    ]);

    // Keep the two vector stores away from the start of VBI at line 248.
    place(&mut rom, 0xc1b0, &[
        0x48,                   // PHA
        0xad, 0x0b, 0xd4,       // wait: LDA VCOUNT
        0xc9, 0x7b, 0x90, 0x04, // CMP #123, BCC ready
        0xc9, 0x7d, 0x90, 0xf5, // CMP #125, BCC wait
        0x68,                   // ready: PLA
        0xc9, 0x06, 0xd0, 0x07, // CMP #6, BNE deferred
        0x8c, 0x22, 0x02,       // STY VVBLKI
        0x8e, 0x23, 0x02, 0x60, // STX VVBLKI+1, RTS
        0xc9, 0x07, 0xd0, 0x06, // deferred: CMP #7, BNE done
        0x8c, 0x24, 0x02,       // STY VVBLKD
        0x8e, 0x25, 0x02,       // STX VVBLKD+1
        0x60,                   // done: RTS
    ]);
    place(&mut rom, 0xc1e0, &[
        0x68, 0xa8, 0x68, 0xaa, // PLA, TAY, PLA, TAX
        0x68, 0x40,             // PLA, RTI
    ]);
    place(&mut rom, 0xe45c, &[
        0x4c, 0xb0, 0xc1,       // SETVBV
        0x4c, 0x40, 0xc1,       // SYSVBV
        0x4c, 0xe0, 0xc1,       // XITVBV
    ]);
    place(&mut rom, 0xe474, &[
        0x4c, 0x00, 0xc0,       // WARMSV: restart the cartridge
        0x4c, 0x00, 0xc0,       // COLDSV
    ]);
    place(&mut rom, 0xfffa, &[
        0x00, 0xc1,             // NMI
        0x00, 0xc0,             // RESET
        0x20, 0xc1,             // IRQ/BRK
    ]);
    rom
};
