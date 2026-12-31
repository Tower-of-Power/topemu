// SPDX-License-Identifier: MPL-2.0
//! # Open firmware for the Intellivision: boot stub and graphics ROM
//!
//! ## Overview
//!
//! Original work of this project, for homebrew that does not call the
//! Executive. [`EXECUTIVE`] is a small CP1610 program for the Executive's
//! socket at `$1000`. The processor fetches every word of it over the
//! ordinary bus. [`GROM`] is a character set and a set of shapes for the
//! graphics ROM's socket at `$3000`. The words and the pictures were written
//! here. No Executive image, graphics ROM image, disassembly or other
//! replacement firmware was read (`docs/process/CLEAN-ROOM.md`).
//!
//! The stub is not a high-level Executive (plan D9). Games of the original
//! era call Executive routines at fixed addresses and need the stock ROMs.
//!
//! ## Map
//!
//! ```text
//! $1000          reset
//! $1004          interrupt: save R0-R5 and the flags, set R5 to $1014 and
//!                jump to the handler named by $0100 (low) and $0101 (high)
//! $1014          interrupt return: restore them and resume
//! $1020-$10E8    helpers and start-up code, not an interface
//! elsewhere      0 (HLT)
//!
//! $5000          cartridge header, two words per pointer, low byte first
//!   +$04         program start
//!   +$0A         title: year minus 1900, characters, 0, optional code
//!   +$0C         flags; bit 7: run the code after the title
//!   +$0D         border extension, for STIC $32
//!   +$0E         bit 0: foreground/background mode
//!   +$0F..+$13   colour stack and border colour, for STIC $28-$2C
//! ```
//!
//! ## Behaviour
//!
//! 1. **Start-up.** Set R6 to `$02F1` and clear scratch RAM, system RAM and the
//!    sound chip. Then take the interrupts of two frames without writing
//!    `$20`, and clear the STIC registers and graphics RAM with interrupts off.
//!    After a picture the STIC takes no writes until the processor acknowledges
//!    an interrupt, and a reset can come in the middle of a game. Without a
//!    picture it takes writes at any time (`top-stic` note 1).
//! 2. **Boot ROM.** A program at `$7000` or else `$4800` starts at once, with
//!    interrupts off. The Executive looks there before its own start-up
//!    \[2]\[3]. What it accepts is not documented (U-4319). The stub accepts a
//!    first word from `$0001` to `$03FF`, which is every instruction but `HLT`.
//! 3. **Header.** Without boot ROM the stub reads the header \[1], sets the
//!    mode and the colours, and draws the title if flag bit 7 is set. It then
//!    enters the code after the title with interrupts off and a return address
//!    in R5. If that code returns, or if bit 7 is clear, the program start is
//!    entered the same way with interrupts on. The Executive would first wait
//!    for a key. The picture is off until interrupts are on, so a title whose
//!    code returns at once is never seen. A program that returns, and a console without a cartridge,
//!    end in a loop with interrupts on.
//! 4. **Interrupts.** The entry, the vector and the return address follow the
//!    interrupt interface that programs use \[4]. A handler returns through R5
//!    or jumps to `$1014`. The first handler only writes `$20`, which keeps
//!    the picture on.
//! 5. **Missing services.** The stub loads no pictures from the header, runs
//!    no processes, and has no routines for sound, input or arithmetic. A call
//!    to one finds `HLT`. [`starts_here`] looks for such calls.
//! 6. **Title in foreground/background mode.** That mode reaches cards 0 to 63
//!    only, so lower-case letters of the title come out wrong.
//!
//! ## Graphics ROM
//!
//! Cards 0 to 94 are the characters 32 to 126 \[5]. Their pictures are our
//! own, five pixels wide in a cell of eight. The stock ROM has shapes in cards
//! 95 to 212 and Executive code from card 213 on \[5]. Its order of shapes is
//! only published as a picture of the ROM, so ours is a different one, listed
//! at `shape`. Homebrew that uses stock shapes by number shows other shapes.
//! Cards 178 to 255 are blank.
//!
//! ## Known unknowns
//!
//! - [U-4319](../../../docs/unknowns/U-4319-intv-executive-boot-rom-check.md)
//!   — what the Executive accepts as boot ROM.
//!
//! ## References
//!
//! Facts are consensus unless marked. Pages read on 2026-12-30.
//!
//! - \[1] Intellivision Wiki, "Hello World Tutorial": header fields, flags,
//!   title string, code after the title (single source for the flags).
//! - \[2] Intellivision Wiki, "Executive ROM": boot ROM check (single source).
//! - \[3] Intellivision Wiki, "Memory Map": notes on `$4800` and `$7000`.
//! - \[4] Intellivision Wiki, "Introducing Interrupts": `$1004`, `$0100`,
//!   `$0101`, `$1014` and the saved registers.
//! - \[5] Intellivision Wiki, "Graphics ROM": characters, extent of the
//!   shapes and of the Executive code.
//!
//!   All at <http://wiki.intellivision.us/>.

use crate::profile::Model;

/// Words in the Executive's socket.
const EXECUTIVE_WORDS: usize = 0x1000;
/// Bytes in the graphics ROM's socket.
const GROM_BYTES: usize = 0x800;

const fn place(rom: &mut [u16; EXECUTIVE_WORDS], address: usize, code: &[u16]) {
    let mut i = 0;
    while i < code.len() {
        rom[address - 0x1000 + i] = code[i];
        i += 1;
    }
}

/// The boot stub, one instruction per line. `MVII` and `CMPI` after `SDBD`
/// take their constant from two words, low byte first.
#[rustfmt::skip]
pub static EXECUTIVE: [u16; EXECUTIVE_WORDS] = {
    let mut rom = [0; EXECUTIVE_WORDS];
    // Reset.
    place(&mut rom, 0x1000, &[
        0x0004, 0x0312, 0x0040,  // JD init
    ]);
    // Interrupt entry.
    place(&mut rom, 0x1004, &[
        0x0270,                  // PSHR R0
        0x0271,                  // PSHR R1
        0x0272,                  // PSHR R2
        0x0273,                  // PSHR R3
        0x0274,                  // PSHR R4
        0x0275,                  // PSHR R5
        0x0030,                  // GSWD R0
        0x0270,                  // PSHR R0
        0x02bc, 0x0100,          // MVII #$0100, R4 (the handler's address)
        0x0200, 0x0001,          // B call (skip a word, so that R5 is $1014)
        0x0000,                  // HLT
        0x0004, 0x0110, 0x0020,  // call: JSR R5, dispatch
    ]);
    // Interrupt return.
    place(&mut rom, 0x1014, &[
        0x02b0,                  // PULR R0
        0x0038,                  // RSWD R0
        0x02b5,                  // PULR R5
        0x02b4,                  // PULR R4
        0x02b3,                  // PULR R3
        0x02b2,                  // PULR R2
        0x02b1,                  // PULR R1
        0x02b0,                  // PULR R0
        0x02b7,                  // PULR R7
    ]);
    // Helpers.
    place(&mut rom, 0x1020, &[
        0x0001,                  // dispatch: SDBD
        0x02a7,                  // MVI@ R4, R7 (jump to the handler)
        0x0240, 0x0020,          // show: MVO R0, $0020 (the default handler: show the picture)
        0x00af,                  // MOVR R5, R7
        0x0260,                  // clear: MVO@ R0, R4 (R1 words of R0 from R4 on)
        0x0011,                  // DECR R1
        0x022c, 0x0003,          // BNEQ clear
        0x00af,                  // MOVR R5, R7
        0x028a,                  // probe: MVI@ R1, R2 (enter boot ROM at R1, if there is any)
        0x0092,                  // MOVR R2, R2
        0x0204, 0x0007,          // BEQ absent (HLT, or cleared RAM)
        0x0001,                  // SDBD
        0x037a, 0x0000, 0x0004,  // CMPI #$0400, R2 (wider than an instruction, or the floating bus)
        0x0201, 0x0001,          // BC absent
        0x008f,                  // MOVR R1, R7
        0x00af,                  // absent: MOVR R5, R7
    ]);
    // Init.
    place(&mut rom, 0x1040, &[
        0x02be, 0x02f1,          // init: MVII #$02F1, R6
        0x01c0,                  // XORR R0, R0
        0x02bc, 0x0100,          // MVII #$0100, R4 (scratch RAM and the sound chip)
        0x02b9, 0x00fe,          // MVII #$00FE, R1
        0x0004, 0x0110, 0x0025,  // JSR R5, clear
        0x02bc, 0x0200,          // MVII #$0200, R4 (system RAM)
        0x02b9, 0x0160,          // MVII #$0160, R1
        0x0004, 0x0110, 0x0025,  // JSR R5, clear
        0x02b9, 0x0038,          // MVII #$0038, R1 (tones on, noise off, ports are inputs)
        0x0241, 0x01f8,          // MVO R1, $01F8
        0x0001,                  // SDBD
        0x02b9, 0x0035, 0x0010,  // MVII #absent, R1 (a handler that only returns)
        0x0241, 0x0100,          // MVO R1, $0100
        0x0041,                  // SWAP R1
        0x0241, 0x0101,          // MVO R1, $0101
        0x0002,                  // EIS
        0x02b9, 0x000c,          // MVII #$000C, R1 (two frames without $20: the picture is off)
        0x0041,                  // SWAP R1
        0x0011,                  // wait: DECR R1
        0x022c, 0x0002,          // BNEQ wait
        0x0003,                  // DIS
        0x01e4,                  // XORR R4, R4 (objects)
        0x02b9, 0x0020,          // MVII #$0020, R1
        0x0004, 0x0110, 0x0025,  // JSR R5, clear
        0x02bc, 0x0028,          // MVII #$0028, R4 (colours, delays and border)
        0x02b9, 0x000b,          // MVII #$000B, R1
        0x0004, 0x0110, 0x0025,  // JSR R5, clear
        0x0001,                  // SDBD
        0x02bc, 0x0000, 0x0038,  // MVII #$3800, R4 (graphics RAM)
        0x02b9, 0x0200,          // MVII #$0200, R1
        0x0004, 0x0110, 0x0025,  // JSR R5, clear
        0x0001,                  // SDBD
        0x02b9, 0x0022, 0x0010,  // MVII #show, R1
        0x0241, 0x0100,          // MVO R1, $0100
        0x0041,                  // SWAP R1
        0x0241, 0x0101,          // MVO R1, $0101
        0x0281, 0x0021,          // MVI $0021, R1 (colour stack mode)
        0x0001,                  // SDBD
        0x02b9, 0x0000, 0x0070,  // MVII #$7000, R1
        0x0004, 0x0110, 0x002a,  // JSR R5, probe
        0x0001,                  // SDBD
        0x02b9, 0x0000, 0x0048,  // MVII #$4800, R1
        0x0004, 0x0110, 0x002a,  // JSR R5, probe
    ]);
    // Header.
    place(&mut rom, 0x1095, &[
        0x0001,                  // SDBD
        0x02bc, 0x000a, 0x0050,  // MVII #$500A, R4
        0x0001,                  // SDBD
        0x02a3,                  // MVI@ R4, R3 (title)
        0x02a2,                  // MVI@ R4, R2 (flags)
        0x0099,                  // MOVR R3, R1
        0x0009,                  // INCR R1
        0x0204, 0x0046,          // BEQ park (the floating bus: no cartridge)
        0x02a1,                  // MVI@ R4, R1
        0x0241, 0x0032,          // MVO R1, $0032 (border extension)
        0x02a1,                  // MVI@ R4, R1
        0x03b9, 0x0001,          // ANDI #$0001, R1
        0x0204, 0x0002,          // BEQ stack
        0x0241, 0x0021,          // MVO R1, $0021 (foreground and background mode)
        0x02bd, 0x0028,          // stack: MVII #$0028, R5 (colour stack and border colour)
        0x02b8, 0x0005,          // MVII #$0005, R0
        0x02a1,                  // colour: MVI@ R4, R1
        0x0269,                  // MVO@ R1, R5
        0x0010,                  // DECR R0
        0x022c, 0x0004,          // BNEQ colour
        0x03ba, 0x0080,          // ANDI #$0080, R2 (is there code after the title?)
        0x0204, 0x0023,          // BEQ start
    ]);
    // Title.
    place(&mut rom, 0x10b7, &[
        0x009c,                  // MOVR R3, R4
        0x000c,                  // INCR R4 (the year is not shown)
        0x02bd, 0x0264,          // MVII #$0264, R5 (row 5)
        0x02a0,                  // letter: MVI@ R4, R0
        0x0080,                  // MOVR R0, R0
        0x0204, 0x000d,          // BEQ run
        0x037d, 0x02f0,          // CMPI #$02F0, R5
        0x0221, 0x0007,          // BC letter (the picture is full)
        0x0338, 0x0020,          // SUBI #$0020, R0 (card 0 is the space)
        0x004c,                  // SLL R0, 2
        0x0048,                  // SLL R0, 1
        0x02f8, 0x0007,          // ADDI #$0007, R0 (white)
        0x0268,                  // MVO@ R0, R5
        0x0220, 0x0010,          // B letter
        0x0001,                  // run: SDBD
        0x02bd, 0x00d1, 0x0010,  // MVII #back, R5
        0x00a7,                  // MOVR R4, R7 (the code after the terminator)
        0x0003,                  // back: DIS
        0x01c0,                  // XORR R0, R0
        0x02bc, 0x0200,          // MVII #$0200, R4 (take the title away)
        0x02b9, 0x00f0,          // MVII #$00F0, R1
        0x0004, 0x0110, 0x0025,  // JSR R5, clear
    ]);
    // Start.
    place(&mut rom, 0x10da, &[
        0x0001,                  // start: SDBD
        0x02bc, 0x0004, 0x0050,  // MVII #$5004, R4
        0x0001,                  // SDBD
        0x02a1,                  // MVI@ R4, R1
        0x0001,                  // SDBD
        0x02bd, 0x00e6, 0x0010,  // MVII #park, R5
        0x0002,                  // EIS
        0x008f,                  // MOVR R1, R7
        0x0002,                  // park: EIS
        0x0220, 0x0001,          // here: B here
    ]);
    rom
};

/// Whether the cartridge starts on [`EXECUTIVE`], judged by its contents.
/// `read` returns the word at an address the cartridge answers.
///
/// The cartridge needs boot ROM or a header with code after the title, and no
/// direct jump or call into the console's firmware ROMs other than to the
/// reset and the interrupt return. On an Intellivision II they include the
/// extension ROM at `$0400`, where other consoles can have cartridge code.
///
/// The search also covers data, so it can refuse a program by accident. It
/// does not see computed calls or pages that are not mapped at power-on.
#[must_use]
pub fn starts_here(model: Model, read: impl Fn(u16) -> Option<u16>) -> bool {
    let boot_rom = [0x7000, 0x4800]
        .into_iter()
        .any(|address| read(address).is_some_and(|word| (1..0x400).contains(&word)));
    // The processor decodes ten bits of a word.
    let decle = |address| read(address).map(|word| word & 0x3ff);
    let firmware = |target| match target {
        0x0400..=0x04ff => model.has_extension(),
        0x1001..=0x1013 | 0x1015..=0x1fff | 0x3000..=0x37ff => true,
        _ => false,
    };
    // Bits 9:8 of the second word choose the link register and bits 1:0 the
    // interrupt enable. Neither changes the target.
    let calls_firmware = (0..=0xfffd_u16).any(|address| {
        decle(address) == Some(0x0004)
            && decle(address + 1)
                .zip(decle(address + 2))
                .is_some_and(|(high, low)| firmware(((high & 0x00fc) << 8) | low))
    });
    let title_code = title_code(&read).is_some_and(|word| word & 0x3ff != 0);
    (boot_rom || title_code) && !calls_firmware
}

/// The first word of the code after the title, if the header asks to run it.
fn title_code(read: impl Fn(u16) -> Option<u16>) -> Option<u16> {
    if read(0x500c)? & 0x80 == 0 {
        return None;
    }
    let mut address = (read(0x500a)? & 0xff) | ((read(0x500b)? & 0xff) << 8);
    // The year comes first, and a zero ends the characters.
    loop {
        address = address.checked_add(1)?;
        if read(address)? == 0 {
            return read(address.checked_add(1)?);
        }
    }
}

/// Cards 0 to 95 in rows of eight cards: the characters 32 to 126, then a
/// full card.
const CHARACTERS: [&str; 96] = [
    // Cards 0 to 7.
    "........ ...#.... ..#.#... ..#.#... ...#.... .##..#.. ..##.... ...#....",
    "........ ...#.... ..#.#... .#####.. ..####.. .##..#.. .#..#... ...#....",
    "........ ...#.... ........ ..#.#... .#.#.... ....#... .#.#.... ........",
    "........ ...#.... ........ ..#.#... ..###... ...#.... ..#..... ........",
    "........ ...#.... ........ ..#.#... ...#.#.. ..#..... .#.#.#.. ........",
    "........ ........ ........ .#####.. .####... .#..##.. .#..#... ........",
    "........ ...#.... ........ ..#.#... ...#.... .#..##.. ..##.#.. ........",
    "........ ........ ........ ........ ........ ........ ........ ........",
    // Cards 8 to 15.
    "....#... ..#..... ........ ........ ........ ........ ........ ........",
    "...#.... ...#.... .#.#.#.. ...#.... ........ ........ ........ .....#..",
    "..#..... ....#... ..###... ...#.... ........ ........ ........ ....#...",
    "..#..... ....#... .#####.. .#####.. ........ .#####.. ........ ...#....",
    "..#..... ....#... ..###... ...#.... ........ ........ ........ ..#.....",
    "...#.... ...#.... .#.#.#.. ...#.... ...##... ........ ..##.... .#......",
    "....#... ..#..... ........ ........ ...##... ........ ..##.... ........",
    "........ ........ ........ ........ ..##.... ........ ........ ........",
    // Cards 16 to 23.
    "..###... ...#.... ..###... .####... .#..#... .#####.. ...##... .#####..",
    ".#..##.. ..##.... .#...#.. .....#.. .#..#... .#...... ..#..... .....#..",
    ".#.#.#.. ...#.... .....#.. .....#.. .#..#... .####... .#...... ....#...",
    ".#.#.#.. ...#.... ...##... ..###... .#####.. .....#.. .####... ....#...",
    ".#.#.#.. ...#.... ..#..... .....#.. ....#... .....#.. .#...#.. ...#....",
    ".##..#.. ...#.... .#...... .....#.. ....#... .#...#.. .#...#.. ...#....",
    "..###... ..###... .#####.. .####... ....#... ..###... ..###... ...#....",
    "........ ........ ........ ........ ........ ........ ........ ........",
    // Cards 24 to 31.
    "..###... ..###... ........ ........ .....#.. ........ .#...... ..###...",
    ".#...#.. .#...#.. ..##.... ...##... ....#... ........ ..#..... .#...#..",
    ".#...#.. .#...#.. ..##.... ...##... ...#.... .#####.. ...#.... .....#..",
    "..###... ..####.. ........ ........ ..#..... ........ ....#... ...##...",
    ".#...#.. .....#.. ..##.... ...##... ...#.... .#####.. ...#.... ...#....",
    ".#...#.. ....#... ..##.... ...##... ....#... ........ ..#..... ........",
    "..###... ..##.... ........ ..##.... .....#.. ........ .#...... ...#....",
    "........ ........ ........ ........ ........ ........ ........ ........",
    // Cards 32 to 39.
    "..###... ...#.... .####... ..###... .###.... .#####.. .#####.. ..###...",
    ".#...#.. ..#.#... .#...#.. .#...#.. .#..#... .#...... .#...... .#...#..",
    ".#.###.. .#...#.. .#...#.. .#...... .#...#.. .#...... .#...... .#......",
    ".#.#.#.. .#...#.. .####... .#...... .#...#.. .####... .####... .#..##..",
    ".#.###.. .#####.. .#...#.. .#...... .#...#.. .#...... .#...... .#...#..",
    ".#...... .#...#.. .#...#.. .#...#.. .#..#... .#...... .#...... .#...#..",
    "..###... .#...#.. .####... ..###... .###.... .#####.. .#...... ..####..",
    "........ ........ ........ ........ ........ ........ ........ ........",
    // Cards 40 to 47.
    ".#...#.. ..###... ...###.. .#...#.. .#...... .#...#.. .#...#.. ..###...",
    ".#...#.. ...#.... ....#... .#..#... .#...... .##.##.. .##..#.. .#...#..",
    ".#...#.. ...#.... ....#... .#.#.... .#...... .#.#.#.. .#.#.#.. .#...#..",
    ".#####.. ...#.... ....#... .##..... .#...... .#.#.#.. .#.#.#.. .#...#..",
    ".#...#.. ...#.... ....#... .#.#.... .#...... .#...#.. .#..##.. .#...#..",
    ".#...#.. ...#.... .#..#... .#..#... .#...... .#...#.. .#...#.. .#...#..",
    ".#...#.. ..###... ..##.... .#...#.. .#####.. .#...#.. .#...#.. ..###...",
    "........ ........ ........ ........ ........ ........ ........ ........",
    // Cards 48 to 55.
    ".####... ..###... .####... ..####.. .#####.. .#...#.. .#...#.. .#...#..",
    ".#...#.. .#...#.. .#...#.. .#...... ...#.... .#...#.. .#...#.. .#...#..",
    ".#...#.. .#...#.. .#...#.. .#...... ...#.... .#...#.. .#...#.. .#...#..",
    ".####... .#...#.. .####... ..###... ...#.... .#...#.. .#...#.. .#.#.#..",
    ".#...... .#.#.#.. .#.#.... .....#.. ...#.... .#...#.. ..#.#... .#.#.#..",
    ".#...... .#..#... .#..#... .....#.. ...#.... .#...#.. ..#.#... .##.##..",
    ".#...... ..##.#.. .#...#.. .####... ...#.... ..###... ...#.... .#...#..",
    "........ ........ ........ ........ ........ ........ ........ ........",
    // Cards 56 to 63.
    ".#...#.. .#...#.. .#####.. ..###... ........ ..###... ...#.... ........",
    ".#...#.. .#...#.. .....#.. ..#..... .#...... ....#... ..#.#... ........",
    "..#.#... ..#.#... ....#... ..#..... ..#..... ....#... .#...#.. ........",
    "...#.... ...#.... ...#.... ..#..... ...#.... ....#... ........ ........",
    "..#.#... ...#.... ..#..... ..#..... ....#... ....#... ........ ........",
    ".#...#.. ...#.... .#...... ..#..... .....#.. ....#... ........ ........",
    ".#...#.. ...#.... .#####.. ..###... ........ ..###... ........ ........",
    "........ ........ ........ ........ ........ ........ ........ .#####..",
    // Cards 64 to 71.
    "..#..... ........ .#...... ........ .....#.. ........ ...##... ........",
    "...#.... ........ .#...... ........ .....#.. ........ ..#..... ........",
    "....#... ..###... .####... ..####.. ..####.. ..###... .####... ..####..",
    "........ .....#.. .#...#.. .#...... .#...#.. .#...#.. ..#..... .#...#..",
    "........ ..####.. .#...#.. .#...... .#...#.. .#####.. ..#..... .#...#..",
    "........ .#...#.. .#...#.. .#...... .#...#.. .#...... ..#..... ..####..",
    "........ ..####.. .####... ..####.. ..####.. ..###... ..#..... .....#..",
    "........ ........ ........ ........ ........ ........ ........ ..###...",
    // Cards 72 to 79.
    ".#...... ...#.... ....#... .#...... ..##.... ........ ........ ........",
    ".#...... ........ ........ .#...... ...#.... ........ ........ ........",
    ".####... ..##.... ...##... .#..#... ...#.... .##.#... .####... ..###...",
    ".#...#.. ...#.... ....#... .#.#.... ...#.... .#.#.#.. .#...#.. .#...#..",
    ".#...#.. ...#.... ....#... .##..... ...#.... .#.#.#.. .#...#.. .#...#..",
    ".#...#.. ...#.... ....#... .#.#.... ...#.... .#.#.#.. .#...#.. .#...#..",
    ".#...#.. ..###... ....#... .#..#... ..###... .#.#.#.. .#...#.. ..###...",
    "........ ........ ..##.... ........ ........ ........ ........ ........",
    // Cards 80 to 87.
    "........ ........ ........ ........ ..#..... ........ ........ ........",
    "........ ........ ........ ........ ..#..... ........ ........ ........",
    ".####... ..####.. .#.##... ..####.. .####... .#...#.. .#...#.. .#...#..",
    ".#...#.. .#...#.. .##..... .#...... ..#..... .#...#.. .#...#.. .#.#.#..",
    ".#...#.. .#...#.. .#...... ..###... ..#..... .#...#.. .#...#.. .#.#.#..",
    ".####... ..####.. .#...... .....#.. ..#..... .#...#.. ..#.#... .#.#.#..",
    ".#...... .....#.. .#...... .####... ...##... ..####.. ...#.... ..#.#...",
    ".#...... .....#.. ........ ........ ........ ........ ........ ........",
    // Cards 88 to 95.
    "........ ........ ........ ....##.. ...#.... .##..... ........ .#####..",
    "........ ........ ........ ...#.... ...#.... ...#.... ........ .#####..",
    ".#...#.. .#...#.. .#####.. ...#.... ...#.... ...#.... ..#..#.. .#####..",
    "..#.#... .#...#.. ....#... .##..... ...#.... ....##.. .#.##... .#####..",
    "...#.... .#...#.. ...#.... ...#.... ...#.... ...#.... ........ .#####..",
    "..#.#... ..####.. ..#..... ...#.... ...#.... ...#.... ........ .#####..",
    ".#...#.. .....#.. .#####.. ....##.. ...#.... .##..... ........ .#####..",
    "........ ..###... ........ ........ ........ ........ ........ .#####..",
];

/// Pixel `x`, `y` of the shapes in cards 96 to 177.
const fn shape(card: usize, x: usize, y: usize) -> bool {
    // Distances from the centre of the card, in half pixels: 1, 3, 5 or 7.
    let (across, down) = ((2 * x).abs_diff(7), (2 * y).abs_diff(7));
    let square = across * across + down * down;
    match card {
        // One to seven rows from the bottom, one to seven columns from the left.
        96..=102 => y + card >= 103,
        103..=109 => x + 102 < card,
        // One row, one column.
        110..=117 => y == card - 110,
        118..=125 => x == card - 118,
        // Quarters: 1 top left, 2 top right, 4 bottom left, 8 bottom right.
        126..=141 => ((card - 126) >> (y / 4 * 2 + x / 4)) & 1 != 0,
        // Lines from the centre: 1 up, 2 right, 4 down, 8 left.
        142..=157 => {
            let arms = card - 142;
            (across == 1 && down == 1)
                || (across == 1 && y < 3 && arms & 1 != 0)
                || (down == 1 && x > 4 && arms & 2 != 0)
                || (across == 1 && y > 4 && arms & 4 != 0)
                || (down == 1 && x < 3 && arms & 8 != 0)
        }
        // Half cards with the corner at the bottom left, bottom right, top
        // left and top right.
        158 => x <= y,
        159 => x + y >= 7,
        160 => x + y <= 7,
        161 => x >= y,
        // Diagonals.
        162 => x == y,
        163 => x + y == 7,
        164 => x == y || x + y == 7,
        // Triangles that point up, right, down and left.
        165 => across <= y + 1,
        166 => down <= 8 - x,
        167 => across <= 8 - y,
        168 => down <= x + 1,
        // Disc, ring, frame, diamond.
        169 => square <= 58,
        170 => square > 26 && square <= 58,
        171 => across == 7 || down == 7,
        172 => across + down <= 8,
        // Fine and coarse chequers, rows, columns, dots.
        173 => (x + y) & 1 == 0,
        174 => (x / 2 + y / 2) & 1 == 0,
        175 => y & 1 == 0,
        176 => x & 1 == 0,
        177 => x % 4 == 1 && y % 4 == 1,
        _ => false,
    }
}

/// The graphics ROM, eight bytes per card from the top row down. The most
/// significant bit is the leftmost pixel.
pub static GROM: [u8; GROM_BYTES] = {
    let mut rom = [0; GROM_BYTES];
    let mut at = 0;
    while at < GROM_BYTES {
        let (card, y) = (at / 8, at % 8);
        let mut x = 0;
        while x < 8 {
            let lit = if card < 96 {
                CHARACTERS[card / 8 * 8 + y].as_bytes()[card % 8 * 9 + x] == b'#'
            } else {
                shape(card, x, y)
            };
            if lit {
                rom[at] |= 0x80 >> x;
            }
            x += 1;
        }
        at += 1;
    }
    rom
};
