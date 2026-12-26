// SPDX-License-Identifier: MPL-2.0
//! Clean-room high-level emulation (HLE) boot firmware alternative for the
//! Atari Lynx I and II (ADR-0005 §8.2, ADR-0027 §9.1, issue #446).
//!
//! ## Used in
//!
//! Optional boot-time `MachineAltering` alternative (`lynx.hle_boot`, off by
//! default) for standalone `System<Lynx>` and linked `System<LynxLink>` runs
//! when the player does not supply a verified 512-byte stock `lynx-boot` image.
//! Never overrides an available verified stock boot ROM and is unconditionally
//! refused under `Hardcore`, `Ranked`, and `Verify` claims. \[1]\[2]\[6]
//!
//! ## Overview
//!
//! On retail hardware, Mikey maps a 512-byte internal boot ROM at `$FE00–$FFFF`
//! (`MAPCTL = $00`) after cold reset. The stock ROM initializes `IODAT`/`IODIR`,
//! clears DRAM, configures Mikey's 60 Hz LCD timers (`Timer 0` / `Timer 2` /
//! `PBKUP`), display base (`$2000`), colour DMA (`DISPCTL = $0D`), palette pens
//! 0 and 15, and Suzy's completion acknowledge (`SDONEACK`), then reads and
//! RSA-decrypts the cartridge's first-stage loader into DRAM at `$0200` and
//! jumps to `$0200`. \[3]\[4]\[5]
//!
//! `TopEmu` embeds zero copyrighted boot ROM bytes (including zero bytes from
//! Atari's 51-byte RSA modulus). Instead, this clean-room HLE boot alternative:
//!
//! 1. Locates and strictly validates the cartridge's 8-byte `ROMDIR` executable
//!    directory entry in Bank 0 (`cc65` at `$00CB`, Epyx new header at `$019A`,
//!    or Epyx old header at `$0200`) before mutating any DRAM or register state.
//!    Epyx headerless development dumps (`410`/`512` leading `$00` bytes
//!    followed by an encrypted boot frame per `top_cart::lynx` / `U-2258`) are
//!    refused cleanly rather than misinterpreting ciphertext as a directory. \[3]\[4]\[7]
//! 2. Reproduces the documented post-boot Mikey, `MAPCTL`, DRAM, and 65SC02
//!    handoff state deterministically, loads the validated directory executable
//!    payload directly into DRAM at `entry.dest`, and starts the 65SC02 at
//!    `PC = entry.dest`.
//!
//! ## Register / directory map
//!
//! ### Cartridge `ROMDIR` entry layout (8 bytes, little-endian) \[3]\[7]
//!
//! ```text
//! Offset  Size  Field         Encoding
//! $00     1 B   block         Starting Bank 0 block/page index (0..blocks)
//! $01     2 B   offset        u16 LE; byte offset within starting block (< page_size)
//! $03     1 B   flag          u8; attribute/exec marker ($88 = executable in cc65/BLL)
//! $04     2 B   dest          u16 LE; target DRAM load address and entry PC ($0200..$FBFF)
//! $06     2 B   len           u16 LE; payload length in bytes (> 0, dest + len <= $FC00)
//! ```
//!
//! ### Synthesized post-boot Mikey / `MAPCTL` / CPU state \[3]\[4]\[5]
//!
//! ```text
//! Target       Address   Value   Purpose
//! IODAT        $FD8B     $02     Cartridge address data high, power active
//! IODIR        $FD8A     $03     Cartridge address strobe/data direction outputs
//! TIM0BKUP     $FD00     $9E     Horizontal line timer backup (158, ~60 Hz)
//! TIM0CTLA     $FD01     $18     Timer 0 reload + count, 1 us clock
//! TIM0CNT      $FD02     $9E     Timer 0 initial counter reload
//! GREEN0       $FDA0     $00     Pen 0 green = 0 (black)
//! BLUERED0     $FDB0     $00     Pen 0 blue/red = 0 (black)
//! GREENF       $FDAF     $00     Pen 15 green cleared after valid header check
//! BLUEREDF     $FDBF     $00     Pen 15 blue/red cleared after valid header check
//! TIM2BKUP     $FD08     $68     Vertical frame timer backup (104 lines)
//! TIM2CTLA     $FD09     $1F     Timer 2 reload + count, linked to Timer 0
//! TIM2CNT      $FD0A     $68     Timer 2 initial counter reload
//! PBKUP        $FD93     $29     LCD pixel clock backup (41)
//! DISPADRL     $FD94     $00     LCD framebuffer base low ($2000)
//! DISPADRH     $FD95     $20     LCD framebuffer base high ($2000)
//! DISPCTL      $FD92     $0D     4-bpp colour, LCD DMA enabled
//! SDONEACK     $FD90     $00     Clear Suzy power-on done latch
//! MAPCTL       $FFF9     $00     Overlays active, map_written = true (page mode on)
//! 65SC02       A/X/Y/S   0/0/2/FF  Clean handoff registers (PC = entry.dest, I=1, D=0, Z=1)
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Directory offset selection by cartridge boot header.**
//!    - `cc65` homebrew and test ROMs (`byte0 == $FF`, 1 encrypted 51-byte block
//!      plus 151-byte secondary loader) place directory entry 0 at `$00CB` (203),
//!      with `flag == $88` pointing directly to the main executable (`consensus`
//!      across `cc65` `bootldr.s` and `testroms/lynx/cart.cfg`). \[7]\[8]
//!    - Standard Epyx/Atari commercial cartridges (`byte0 == $FB` or `$FD`,
//!      410-byte new header or 512-byte old header) place `ROMDIR_FILE0` (title
//!      screen bitmap, typically `flag == $00`) at `$019A` (410) or `$0200` (512)
//!      and `ROMDIR_FILE1` (main program executable) at `dir_offset + 8`. When
//!      entry 0 does not carry the `$88` executable flag, HLE selects entry 1
//!      and refuses to execute a non-executable entry 0 if entry 1 is invalid. \[3]\[4]
//!    - Epyx headerless development dumps (`410` or `512` leading `$00` bytes
//!      followed by an encrypted boot frame, `U-2258`) do not place a plaintext
//!      directory at `$019A`/`$0200` and are refused with
//!      [`HleBootError::UnsupportedLayout`]. \[4]
//! 2. **Strict pre-mutation bounds validation.** Every candidate directory entry
//!    must satisfy `len > 0`, `block < blocks`, `offset < page_size`,
//!    `dest >= $0200`, `dest + len <= $FC00`, `rom_start >= dir_offset + 8`,
//!    and `rom_start + len <= bank0.len()` (within Bank 0 capacity). Cartridges
//!    without a recognized boot header or valid directory entry fail cleanly with
//!    [`HleBootError`] before any DRAM or register is touched.
//! 3. **Suzy untouched on the happy path.** The stock boot ROM only initializes
//!    Suzy on an error retry to draw the `"INSERT GAME"` sprite; on a valid boot
//!    Suzy remains in its cold power-on state (`official` / `consensus` \[3]\[5]).
//! 4. **Zero-page pointer handoff, DRAM clear, and parity scope.** All 64 KiB
//!    of DRAM are cleared to `$00`, `$0005..=$0006` receive
//!    `entry.dest.to_le_bytes()` (matching the boot ROM's zero-page destination
//!    pointer convention), and the validated payload is copied to `entry.dest`.
//!    Because HLE boot starts at `cut == 0` directly at `entry.dest` without
//!    executing the stock ROM's RSA decryption loop, exact cycle counts,
//!    prescaler phase elapsed during boot, and RSA scratchpad bytes differ from
//!    stock boot; parity holds for the documented architectural post-boot state
//!    (Mikey timers/LCD/palette/GPIO, `MAPCTL`, DRAM payload, and CPU handoff).
//!    The initial Mikey shared prescaler phase still comes from the session's
//!    durable seed so timing stays deterministic.
//! 5. **Known limits (visible in UI, logs, and `IntegrityReport`).** Because HLE
//!    skips RSA decryption of the cartridge's custom first-stage loader, titles
//!    that rely on non-standard directory offsets, custom first-stage hardware
//!    setup, or second-stage calls into Mikey ROM `$FE00`/`$FE4A` require the
//!    verified stock 512-byte `lynx-boot` image.
//!
//! ## Known unknowns
//!
//! - `U-2258` — Post-load CPU/Mikey state for BLL `.o` direct loads and Epyx
//!   headerless cartridges; HLE boot follows the documented stock Mikey table
//!   (`DISPCTL = $0D`, `DISPADR = $2000`, `MAPCTL = $00`) rather than BLL's
//!   `DISPCTL = $09` / `MAPCTL = $0C`.
//! - `U-2265` — Cold DRAM and undefined stack pointer values under stock boot
//!   ROM; HLE boot fixes DRAM to `$00` and `S = $FF` deterministically.
//!
//! ## References
//!
//! \[1\] `TopEmu`, [ADR-0005](../../docs/adr/0005-presentation-enhancement-integrity.md)
//! §8.2 (HLE BIOS / boot-ROM alternatives as boot-time `MachineAltering` options).
//!
//! \[2\] `TopEmu`, [ADR-0027](../../docs/adr/0027-atari-lynx-family.md)
//! §§8.1, 9.1, 11.3 (Atari Lynx identity, `lynx-boot` slot, optional HLE boot).
//!
//! \[3\] Alex Thissen, *Programming Atari Lynx*,
//! [Startup process](https://book.atarilynx.dev/045-startup.html) and
//! [Handy cartridge headers](https://book.atarilynx.dev/046-headers.html)
//! (`InitMikey` register table, `ROMDIR` 8-byte entry layout, 410-byte Epyx header).
//!
//! \[4\] Ignacio Sanchez, [Gearlynx at `29d44b8045`](https://github.com/drhelius/Gearlynx/tree/29d44b8045c45575d1b587188a3d3d2b8dc56ea9):
//! `src/media.cpp:1100-1160`, `src/gearlynx_core.cpp:1286-1348`.
//!
//! \[5\] laoo, [Felix at `f5a9cda3d0`](https://github.com/laoo/Felix/tree/f5a9cda3d056ac5484fc0a3600dae4d574c62dc9):
//! `libFelix/BootROMTraps.cpp:1-178` (`initMikeyRegisters` and post-decrypt CPU
//! register handoff; comparison reference only, no code copied).
//!
//! \[6\] `TopEmu`, [issue #446](https://github.com/Tower-of-Power/topemu/issues/446)
//! (Lynx optional HLE boot contract following `ngp.hle_bios`).
//!
//! \[7\] Karri Kaksonen, [cc65 Lynx target library at `555282497c`](https://github.com/cc65/cc65/tree/555282497c3ecf8b313d87d5973093af19c35bd5):
//! `libsrc/lynx/bootldr.s` (`$00CB` directory offset, 8-byte `_FileEntry`, `$88` exec flag).
//!
//! \[8\] `TopEmu`, `testroms/lynx/cart.cfg` and `testroms/lynx/mailbox.s`.

use core::fmt;

/// Standard `cc65` cartridge directory offset in Bank 0 (`203` bytes: 52-byte
/// 1-block encrypted header + 151-byte secondary loader).
pub const CC65_DIRECTORY_OFFSET: usize = 0x00cb;

/// Standard new Epyx/Atari commercial cartridge directory offset (`410` bytes).
pub const EPYX_DIRECTORY_OFFSET: usize = 0x019a;

/// Standard older Epyx/Atari cartridge directory offset (`512` bytes).
pub const EPYX_OLD_DIRECTORY_OFFSET: usize = 0x0200;

/// Lowest legal DRAM load address for HLE directory executables (above zero page
/// `$0000–$00FF` and 65SC02 stack `$0100–$01FF`).
pub const HLE_DRAM_MIN: u16 = 0x0200;

/// Exclusive upper DRAM bound for HLE directory executables (below Suzy `$FC00`,
/// Mikey `$FD00`, boot ROM `$FE00`, and `MAPCTL`/vectors).
pub const HLE_DRAM_LIMIT: usize = 0xfc00;

/// Size in bytes of one Atari Lynx `ROMDIR` entry.
pub const DIRECTORY_ENTRY_LEN: usize = 8;

/// Standard executable attribute flag in `cc65`/BLL cartridge directories.
pub const EXEC_FLAG: u8 = 0x88;

/// `MAPCTL` (`$FFF9`) value at the HLE boot handoff: overlays remain mapped
/// (`$00`), with `map_written = true` so DRAM page-mode timing is active.
pub const HLE_HANDOFF_MAPCTL: u8 = 0x00;

/// Initial 65SC02 registers at the HLE boot handoff (`PC = entry.dest`).
/// Matches the documented post-boot state (`A=0, X=0, Y=2, I=1, D=0, Z=1`,
/// with deterministic stack pointer `$FF`). \[3]\[5]
pub const HLE_HANDOFF_A: u8 = 0x00;
pub const HLE_HANDOFF_X: u8 = 0x00;
pub const HLE_HANDOFF_Y: u8 = 0x02;
pub const HLE_HANDOFF_S: u8 = 0xff;
pub const HLE_HANDOFF_P: u8 = 0x36;

/// Documented Mikey register writes applied by the HLE boot sequence in order
/// (`(offset_from_$FD00, value)`). \[3]\[5]
pub const HLE_HANDOFF_MIKEY: [(u8, u8); 17] = [
    (0x8b, 0x02), // IODAT: cartridge address data high
    (0x8a, 0x03), // IODIR: cartridge strobe/data outputs
    (0x00, 0x9e), // TIM0BKUP: horizontal line timing (158)
    (0x01, 0x18), // TIM0CTLA: reload + count, 1 us clock
    (0x02, 0x9e), // TIM0CNT: initial counter value
    (0xa0, 0x00), // GREEN0: pen 0 black
    (0xb0, 0x00), // BLUERED0: pen 0 black
    (0xaf, 0x00), // GREENF: pen 15 cleared after valid cartridge check
    (0xbf, 0x00), // BLUEREDF: pen 15 cleared after valid cartridge check
    (0x08, 0x68), // TIM2BKUP: vertical frame timing (104)
    (0x09, 0x1f), // TIM2CTLA: reload + count, linked to Timer 0
    (0x0a, 0x68), // TIM2CNT: initial counter value
    (0x93, 0x29), // PBKUP: LCD pixel clock backup (41)
    (0x94, 0x00), // DISPADRL: display framebuffer at $2000
    (0x95, 0x20), // DISPADRH: display framebuffer at $2000
    (0x92, 0x0d), // DISPCTL: 4-bpp colour + LCD DMA enabled
    (0x90, 0x00), // SDONEACK: clear power-on Suzy done latch
];

/// Cartridge directory layout recognized by HLE boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HleCartLayout {
    /// `cc65` single-block encrypted header (`$FF`) with directory at `$00CB`.
    Cc65,
    /// Epyx/Atari new header (`410` bytes) with directory at `$019A`.
    EpyxNew,
    /// Epyx/Atari old header (`512` bytes) with directory at `$0200`.
    EpyxOld,
}

/// Validated executable directory entry selected by HLE boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HleDirectoryEntry {
    pub layout: HleCartLayout,
    pub dir_offset: usize,
    pub entry_index: u8,
    pub block: u8,
    pub offset: u16,
    pub flag: u8,
    pub dest: u16,
    pub len: u16,
    pub rom_start: usize,
}

/// Typed failure returned when HLE boot cannot resolve a safe executable entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HleBootError {
    /// Cartridge Bank 0 ROM is absent or has zero capacity.
    MissingBank0,
    /// Cartridge Bank 0 does not begin with a recognized Lynx boot header.
    UnsupportedLayout,
    /// Cartridge boot header matched a known layout, but no directory entry
    /// passed strict DRAM and ROM bounds validation.
    InvalidDirectoryEntry,
}

impl fmt::Display for HleBootError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingBank0 => {
                out.write_str("Lynx HLE boot requires a populated Bank 0 ROM cartridge")
            }
            Self::UnsupportedLayout => out.write_str(
                "Lynx HLE boot could not recognize a standard cartridge header; supply a verified stock lynx-boot image",
            ),
            Self::InvalidDirectoryEntry => out.write_str(
                "Lynx HLE boot found no valid executable directory entry; supply a verified stock lynx-boot image",
            ),
        }
    }
}

impl core::error::Error for HleBootError {}

/// Decode one raw 8-byte Atari Lynx `ROMDIR` entry into
/// `(block, offset, flag, dest, len)`.
#[must_use]
pub const fn parse_directory_entry(raw: [u8; DIRECTORY_ENTRY_LEN]) -> (u8, u16, u8, u16, u16) {
    let block = raw[0];
    let offset = u16::from_le_bytes([raw[1], raw[2]]);
    let flag = raw[3];
    let dest = u16::from_le_bytes([raw[4], raw[5]]);
    let len = u16::from_le_bytes([raw[6], raw[7]]);
    (block, offset, flag, dest, len)
}

/// Locate and strictly validate the bootable directory entry for an Atari Lynx
/// cartridge Bank 0 ROM without mutating any machine state.
///
/// # Errors
/// Returns [`HleBootError`] if Bank 0 is empty, the leading boot header is
/// unrecognized, or no candidate directory entry fits safely in usable DRAM
/// (`$0200..$FC00`) and within Bank 0's ROM bytes.
pub fn resolve_hle_boot(
    bank0: &[u8],
    blocks: u16,
    page_size: u16,
) -> Result<HleDirectoryEntry, HleBootError> {
    if bank0.is_empty() || blocks == 0 || page_size == 0 {
        return Err(HleBootError::MissingBank0);
    }
    let capacity = usize::from(blocks).saturating_mul(usize::from(page_size));
    let rom_len = bank0.len().min(capacity);
    if rom_len == 0 {
        return Err(HleBootError::MissingBank0);
    }
    let bank0 = &bank0[..rom_len];

    // Standard encrypted Lynx cartridges begin with two's-complement block count
    // $FB..=$FF (1..=5 encrypted 51-byte blocks). Epyx headerless development
    // dumps (410/512 leading $00 bytes followed by an encrypted frame, U-2258)
    // and unrecognized headers start outside $FB..=$FF and are refused cleanly.
    let first = bank0[0];
    if !(0xfb..=0xff).contains(&first) {
        return Err(HleBootError::UnsupportedLayout);
    }

    resolve_encrypted_header(bank0, blocks, page_size, first)
        .ok_or(HleBootError::InvalidDirectoryEntry)
}

fn resolve_encrypted_header(
    bank0: &[u8],
    blocks: u16,
    page_size: u16,
    first: u8,
) -> Option<HleDirectoryEntry> {
    let cc65 = || {
        validate_entry(
            bank0,
            blocks,
            page_size,
            CC65_DIRECTORY_OFFSET,
            0,
            HleCartLayout::Cc65,
        )
    };
    let epyx_new = || {
        pick_epyx_entry(
            bank0,
            blocks,
            page_size,
            EPYX_DIRECTORY_OFFSET,
            HleCartLayout::EpyxNew,
        )
    };
    let epyx_old = || {
        pick_epyx_entry(
            bank0,
            blocks,
            page_size,
            EPYX_OLD_DIRECTORY_OFFSET,
            HleCartLayout::EpyxOld,
        )
    };
    match first {
        // 5-block or 3-block encrypted headers: standard Epyx commercial layouts first.
        0xfb | 0xfd => epyx_new().or_else(epyx_old).or_else(cc65),
        // 1-, 2-, or 4-block encrypted headers: cc65 standard layout ($00CB) first.
        _ => cc65().or_else(epyx_new).or_else(epyx_old),
    }
}

/// For Epyx directory layouts (`$019A` / `$0200`), entry 0 is commonly a title
/// screen bitmap (`flag == $00`) and entry 1 is the main executable. Select
/// entry 0 only when explicitly marked executable (`flag == $88`), otherwise
/// require a valid entry 1 so a non-executable title bitmap is never executed.
fn pick_epyx_entry(
    bank0: &[u8],
    blocks: u16,
    page_size: u16,
    dir_offset: usize,
    layout: HleCartLayout,
) -> Option<HleDirectoryEntry> {
    if let Some(entry) = validate_entry(bank0, blocks, page_size, dir_offset, 0, layout)
        && entry.flag == EXEC_FLAG
    {
        return Some(entry);
    }
    validate_entry(bank0, blocks, page_size, dir_offset, 1, layout)
}

fn validate_entry(
    bank0: &[u8],
    blocks: u16,
    page_size: u16,
    dir_offset: usize,
    entry_index: u8,
    layout: HleCartLayout,
) -> Option<HleDirectoryEntry> {
    let entry_pos = dir_offset.checked_add(usize::from(entry_index) * DIRECTORY_ENTRY_LEN)?;
    let end_pos = entry_pos.checked_add(DIRECTORY_ENTRY_LEN)?;
    let raw: [u8; DIRECTORY_ENTRY_LEN] = bank0.get(entry_pos..end_pos)?.try_into().ok()?;
    let (block, offset, flag, dest, len) = parse_directory_entry(raw);
    if len == 0
        || u16::from(block) >= blocks
        || offset >= page_size
        || dest < HLE_DRAM_MIN
        || usize::from(dest).checked_add(usize::from(len))? > HLE_DRAM_LIMIT
    {
        return None;
    }
    let rom_start = usize::from(block)
        .checked_mul(usize::from(page_size))?
        .checked_add(usize::from(offset))?;
    if rom_start < end_pos {
        return None;
    }
    let rom_end = rom_start.checked_add(usize::from(len))?;
    if rom_end > bank0.len() {
        return None;
    }
    Some(HleDirectoryEntry {
        layout,
        dir_offset,
        entry_index,
        block,
        offset,
        flag,
        dest,
        len,
        rom_start,
    })
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn write_entry(
        buf: &mut [u8],
        pos: usize,
        block: u8,
        offset: u16,
        flag: u8,
        dest: u16,
        len: u16,
    ) {
        buf[pos] = block;
        buf[pos + 1..pos + 3].copy_from_slice(&offset.to_le_bytes());
        buf[pos + 3] = flag;
        buf[pos + 4..pos + 6].copy_from_slice(&dest.to_le_bytes());
        buf[pos + 6..pos + 8].copy_from_slice(&len.to_le_bytes());
    }

    #[test]
    fn resolves_cc65_directory_entry_at_00cb() {
        let mut rom = vec![0u8; 1024];
        rom[0] = 0xff;
        write_entry(
            &mut rom,
            CC65_DIRECTORY_OFFSET,
            0,
            0x00d3,
            EXEC_FLAG,
            0x0200,
            32,
        );
        let entry = resolve_hle_boot(&rom, 256, 1024).unwrap();
        assert_eq!(entry.layout, HleCartLayout::Cc65);
        assert_eq!(entry.dir_offset, CC65_DIRECTORY_OFFSET);
        assert_eq!(entry.entry_index, 0);
        assert_eq!(entry.block, 0);
        assert_eq!(entry.offset, 0x00d3);
        assert_eq!(entry.flag, EXEC_FLAG);
        assert_eq!(entry.dest, 0x0200);
        assert_eq!(entry.len, 32);
        assert_eq!(entry.rom_start, 0x00d3);
    }

    #[test]
    fn resolves_epyx_commercial_entry1_skipping_title_entry0() {
        let mut rom = vec![0u8; 4096];
        rom[0] = 0xfb;
        // Entry 0: title bitmap (flag = $00) at block 0, offset $0200 -> $A000.
        write_entry(
            &mut rom,
            EPYX_DIRECTORY_OFFSET,
            0,
            0x0200,
            0x00,
            0xa000,
            512,
        );
        // Entry 1: main executable at block 1, offset $0010 -> $0400.
        write_entry(
            &mut rom,
            EPYX_DIRECTORY_OFFSET + 8,
            1,
            0x0010,
            0x00,
            0x0400,
            256,
        );

        let entry = resolve_hle_boot(&rom, 256, 1024).unwrap();
        assert_eq!(entry.layout, HleCartLayout::EpyxNew);
        assert_eq!(entry.dir_offset, EPYX_DIRECTORY_OFFSET);
        assert_eq!(entry.entry_index, 1);
        assert_eq!(entry.block, 1);
        assert_eq!(entry.offset, 0x0010);
        assert_eq!(entry.dest, 0x0400);
        assert_eq!(entry.len, 256);
        assert_eq!(entry.rom_start, 1024 + 0x0010);
    }

    #[test]
    fn resolves_epyx_old_cross_page_and_exact_fc00_bounds() {
        // Old 512-byte Epyx header with $FB marker and explicit $88 entry 0.
        let mut old = vec![0u8; 2048];
        old[0] = 0xfb;
        write_entry(
            &mut old,
            EPYX_OLD_DIRECTORY_OFFSET,
            1,
            0x0010,
            EXEC_FLAG,
            0x0300,
            64,
        );
        let entry = resolve_hle_boot(&old, 256, 512).unwrap();
        assert_eq!(entry.layout, HleCartLayout::EpyxOld);
        assert_eq!(entry.dir_offset, EPYX_OLD_DIRECTORY_OFFSET);
        assert_eq!(entry.dest, 0x0300);
        assert_eq!(entry.rom_start, 512 + 0x0010);

        // Multi-block cross-page payload: starts at block 1 offset 500 (page_size 512),
        // spans 40 bytes across the block 1 -> block 2 boundary, ending at exact $FC00.
        let mut cross = vec![0u8; 2048];
        cross[0] = 0xff;
        write_entry(
            &mut cross,
            CC65_DIRECTORY_OFFSET,
            1,
            500,
            EXEC_FLAG,
            0xfbd8,
            0x0028,
        );
        let entry = resolve_hle_boot(&cross, 4, 512).unwrap();
        assert_eq!(entry.block, 1);
        assert_eq!(entry.offset, 500);
        assert_eq!(entry.rom_start, 512 + 500);
        assert_eq!(
            usize::from(entry.dest) + usize::from(entry.len),
            HLE_DRAM_LIMIT
        );

        // One byte past $FC00 is rejected.
        write_entry(
            &mut cross,
            CC65_DIRECTORY_OFFSET,
            1,
            500,
            EXEC_FLAG,
            0xfbd8,
            0x0029,
        );
        assert_eq!(
            resolve_hle_boot(&cross, 4, 512),
            Err(HleBootError::InvalidDirectoryEntry)
        );
    }

    #[test]
    fn refuses_epyx_headerless_and_title_only_entries() {
        // Epyx headerless dumps (410 or 512 leading zeros followed by an encrypted frame)
        // must be refused cleanly rather than parsing ciphertext as ROMDIR.
        for leading in [EPYX_DIRECTORY_OFFSET, EPYX_OLD_DIRECTORY_OFFSET] {
            let mut hdr = vec![0u8; 2048];
            hdr[leading] = 0xfe;
            assert_eq!(
                resolve_hle_boot(&hdr, 256, 512),
                Err(HleBootError::UnsupportedLayout)
            );
        }

        // Epyx commercial layout with non-$88 title entry 0 and invalid entry 1
        // must be rejected instead of executing the title bitmap.
        let mut title_only = vec![0u8; 2048];
        title_only[0] = 0xfb;
        write_entry(
            &mut title_only,
            EPYX_DIRECTORY_OFFSET,
            0,
            0x0200,
            0x00,
            0xa000,
            64,
        );
        assert_eq!(
            resolve_hle_boot(&title_only, 256, 1024),
            Err(HleBootError::InvalidDirectoryEntry)
        );
    }

    #[test]
    fn rejects_empty_unrecognized_and_out_of_bounds_entries() {
        assert_eq!(
            resolve_hle_boot(&[], 256, 512),
            Err(HleBootError::MissingBank0)
        );
        assert_eq!(
            resolve_hle_boot(&[0xff; 64], 0, 512),
            Err(HleBootError::MissingBank0)
        );

        // Unrecognized leading byte (e.g. $EA dummy ROM).
        assert_eq!(
            resolve_hle_boot(&vec![0xea; 65_536], 256, 256),
            Err(HleBootError::UnsupportedLayout)
        );

        // Valid $FF marker but dest < $0200 (zero page / stack overlap).
        let mut low_dest = vec![0u8; 1024];
        low_dest[0] = 0xff;
        write_entry(
            &mut low_dest,
            CC65_DIRECTORY_OFFSET,
            0,
            0x00d3,
            EXEC_FLAG,
            0x01ff,
            16,
        );
        assert_eq!(
            resolve_hle_boot(&low_dest, 256, 1024),
            Err(HleBootError::InvalidDirectoryEntry)
        );

        // Valid $FF marker with dest + len > $FC00 and 16-bit wraparound.
        let mut high_dest = vec![0u8; 2048];
        high_dest[0] = 0xff;
        write_entry(
            &mut high_dest,
            CC65_DIRECTORY_OFFSET,
            0,
            0x00d3,
            EXEC_FLAG,
            0xfbf0,
            32,
        );
        assert_eq!(
            resolve_hle_boot(&high_dest, 256, 1024),
            Err(HleBootError::InvalidDirectoryEntry)
        );
        write_entry(
            &mut high_dest,
            CC65_DIRECTORY_OFFSET,
            0,
            0x00d3,
            EXEC_FLAG,
            0xff00,
            0x0200,
        );
        assert_eq!(
            resolve_hle_boot(&high_dest, 256, 1024),
            Err(HleBootError::InvalidDirectoryEntry)
        );

        // Offset >= page_size rejected.
        let mut bad_offset = vec![0u8; 1024];
        bad_offset[0] = 0xff;
        write_entry(
            &mut bad_offset,
            CC65_DIRECTORY_OFFSET,
            0,
            512,
            EXEC_FLAG,
            0x0200,
            16,
        );
        assert_eq!(
            resolve_hle_boot(&bad_offset, 256, 512),
            Err(HleBootError::InvalidDirectoryEntry)
        );

        // Payload extends past actual ROM slice length.
        let mut truncated = vec![0u8; 256];
        truncated[0] = 0xff;
        write_entry(
            &mut truncated,
            CC65_DIRECTORY_OFFSET,
            0,
            0x00d3,
            EXEC_FLAG,
            0x0200,
            100,
        );
        assert_eq!(
            resolve_hle_boot(&truncated, 256, 1024),
            Err(HleBootError::InvalidDirectoryEntry)
        );

        // Payload overlaps header / directory itself.
        let mut overlap_hdr = vec![0u8; 1024];
        overlap_hdr[0] = 0xff;
        write_entry(
            &mut overlap_hdr,
            CC65_DIRECTORY_OFFSET,
            0,
            0x0010,
            EXEC_FLAG,
            0x0200,
            16,
        );
        assert_eq!(
            resolve_hle_boot(&overlap_hdr, 256, 1024),
            Err(HleBootError::InvalidDirectoryEntry)
        );
    }
}
