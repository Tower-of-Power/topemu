// SPDX-License-Identifier: MPL-2.0
//! Canonical logical addresses, independent of the current bank or image.
//!
//! 1. BIOS slots name entry points only. Leave padding and return stubs
//!    unnamed. Calendar services require MVS. CD replaces several slots,
//!    and its upload parameters overlap the four-player BIOS variables.
//! 2. A read and a write at the same address may select different devices.
//!    In particular, cartridge bank selection uses Z80 **reads** at low
//!    ports 08–0B. The unknown high byte selects the bank. CD has flat RAM.
//! 3. Range names describe apertures only, never the active bank, a device
//!    side effect, or the contents of reserved BIOS RAM. Custom firmware
//!    may repurpose any software entry. `LOADFILEX` is a tentative name.
//!
//! References and confidence:
//! - Single-source, Neo Geo Development Wiki, [BIOS calls](https://wiki.neogeodev.org/index.php?oldid=9150),
//!   [header](https://wiki.neogeodev.org/index.php?oldid=9154),
//!   [BIOS RAM](https://wiki.neogeodev.org/index.php?oldid=9321).
//! - Board maps (consensus except as noted there): `crates/top-neogeo/src/board.rs:83-202`,
//!   `crates/top-lspc/src/lib.rs:90-97`. CD strobes and aliases (single-source):
//!   `crates/top-core/src/ngcd/board.rs:68-151,301-313`, DMA register locations
//!   (consensus): `crates/top-core/src/ngcd/dma.rs:22-37`.

use super::Board;

fn firmware(board: Board, address: u32) -> Option<&'static str> {
    Some(match address {
        0xc0_0402 => "BIOSF_ENTRY",
        0xc0_0438 => "BIOSF_SYSTEM_INT1",
        0xc0_043e if board != Board::Cd => "BIOSF_SYSTEM_INT2",
        0xc0_0444 => "BIOSF_SYSTEM_RETURN",
        0xc0_044a => "BIOSF_SYSTEM_IO",
        0xc0_0450 => "BIOSF_CREDIT_CHECK",
        0xc0_0456 => "BIOSF_CREDIT_DOWN",
        0xc0_045c if board == Board::Mvs => "BIOSF_READ_CALENDAR",
        0xc0_0462 if board == Board::Mvs => "BIOSF_SETUP_CALENDAR",
        0xc0_0468 => "BIOSF_CARD",
        0xc0_046e => "BIOSF_CARD_ERROR",
        0xc0_0474 if board != Board::Cd => "BIOSF_HOW_TO_PLAY",
        0xc0_04c2 => "BIOSF_FIX_CLEAR",
        0xc0_04c8 => "BIOSF_LSP_1ST",
        0xc0_04ce => "BIOSF_MESS_OUT",
        0xc0_04d4 => "BIOSF_CONTROLLER_SETUP",
        0xc0_04da if board == Board::Cd => "BIOSF_HBLANK",
        0xc0_0546 if board == Board::Cd => "BIOSF_UPLOAD",
        0xc0_0552 if board == Board::Cd => "BIOSF_LOADFILE",
        0xc0_055e if board == Board::Cd => "BIOSF_CDPLAYER",
        0xc0_0564 if board == Board::Cd => "BIOSF_LOADFILEX",
        _ => return None,
    })
}

fn header(board: Board, address: u32) -> Option<&'static str> {
    Some(match address {
        0x100 => "NEO-GEO",
        0x107 if board == Board::Cd => "CDDA_FLAG",
        0x107 => "SYSTEM_VERSION",
        0x108 => "NGH_NUMBER",
        0x10a => "PROGRAM_SIZE",
        0x10e => "BACKUP_RAM_POINTER",
        0x112 => "BACKUP_RAM_SIZE",
        0x114 => "EYE_CATCHER",
        0x115 => "EYE_CATCHER_BANK",
        0x116 => "SOFT_DIP_JP",
        0x11a => "SOFT_DIP_US",
        0x11e => "SOFT_DIP_EU",
        0x122 => "USER",
        0x128 if board != Board::Cd => "PLAYER_START",
        0x12e if board != Board::Cd => "DEMO_END",
        0x134 if board != Board::Cd => "COIN_SOUND",
        0x13a if board == Board::Cd => "CDDA_COMMAND_ADDRESS",
        0x182 if board != Board::Cd => "SECURITY_POINTER",
        _ => return None,
    })
}

fn bios_ram(board: Board, address: u32) -> &'static str {
    match address {
        0x10_fd80 => "BIOS_SYSTEM_MODE",
        0x10_fd81 => "BIOS_SYSRET_STATUS",
        0x10_fd82 => "BIOS_MVS_FLAG",
        0x10_fd83 => "BIOS_COUNTRY_CODE",
        0x10_fd84..=0x10_fd93 => "BIOS_GAME_DIP",
        0x10_fd94 => "BIOS_P1STATUS",
        0x10_fd95 => "BIOS_P1PREVIOUS",
        0x10_fd96 => "BIOS_P1CURRENT",
        0x10_fd97 => "BIOS_P1CHANGE",
        0x10_fd98 => "BIOS_P1REPEAT",
        0x10_fd99 => "BIOS_P1TIMER",
        0x10_fd9a => "BIOS_P2STATUS",
        0x10_fd9b => "BIOS_P2PREVIOUS",
        0x10_fd9c => "BIOS_P2CURRENT",
        0x10_fd9d => "BIOS_P2CHANGE",
        0x10_fd9e => "BIOS_P2REPEAT",
        0x10_fd9f => "BIOS_P2TIMER",
        0x10_fda0..=0x10_fda5 => "BIOS_P3_INPUT",
        0x10_fda6..=0x10_fdab => "BIOS_P4_INPUT",
        0x10_fdac => "BIOS_STATCURNT",
        0x10_fdad => "BIOS_STATCHANGE",
        0x10_fdae => "BIOS_USER_REQUEST",
        0x10_fdaf => "BIOS_USER_MODE",
        0x10_fdb0..=0x10_fdb3 => "BIOS_CREDIT_DEC",
        0x10_fdb4 => "BIOS_START_FLAG",
        0x10_fdb6 => "BIOS_PLAYER_MOD1",
        0x10_fdb7 => "BIOS_PLAYER_MOD2",
        0x10_fdb8 => "BIOS_PLAYER_MOD3",
        0x10_fdb9 => "BIOS_PLAYER_MOD4",
        0x10_fdbe => "BIOS_MESS_POINT",
        0x10_fdc2 => "BIOS_MESS_BUSY",
        0x10_fdc4 => "BIOS_CARD_COMMAND",
        0x10_fdc5 => "BIOS_CARD_MODE",
        0x10_fdc6 => "BIOS_CARD_ANSWER",
        0x10_fdc8 => "BIOS_CARD_START",
        0x10_fdcc => "BIOS_CARD_SIZE",
        0x10_fdce => "BIOS_CARD_FCB",
        0x10_fdd0 => "BIOS_CARD_SUB",
        0x10_fdd2 if board == Board::Mvs => "BIOS_YEAR",
        0x10_fdd3 if board == Board::Mvs => "BIOS_MONTH",
        0x10_fdd4 if board == Board::Mvs => "BIOS_DAY",
        0x10_fdd5 if board == Board::Mvs => "BIOS_WEEKDAY",
        0x10_fdd6 if board == Board::Mvs => "BIOS_HOUR",
        0x10_fdd7 if board == Board::Mvs => "BIOS_MINUTE",
        0x10_fdd8 if board == Board::Mvs => "BIOS_SECOND",
        0x10_fdda => "BIOS_COMPULSION_TIMER",
        0x10_fddb => "BIOS_COMPULSION_FRAME_TIMER",
        0x10_fe80 => "BIOS_DEVMODE",
        0x10_fe88 => "BIOS_FRAME_COUNTER",
        0x10_febf => "BIOS_BRAM_USED",
        0x10_fec5 => "BIOS_TITLE_MODE",
        0x10_feda if board == Board::Cd => "BIOS_UPZONE",
        0x10_fedb if board == Board::Cd => "BIOS_UPBANK",
        0x10_fedc => "BIOS_STATCURNT_RAW",
        0x10_fedd => "BIOS_STATCHANGE_RAW",
        0x10_fee1 => "BIOS_FRAME_SKIP",
        0x10_fee3 => "BIOS_INT1_SKIP",
        0x10_fee4 => "BIOS_INT1_FRAME_COUNTER",
        0x10_fef4 if board == Board::Cd => "BIOS_UPDEST",
        0x10_fef8 if board == Board::Cd => "BIOS_UPSRC",
        0x10_fefc if board == Board::Cd => "BIOS_UPSIZE",
        0x10_fef8 if board == Board::Mvs => "BIOS_4P_REQUESTED",
        0x10_fefa if board == Board::Mvs => "BIOS_4P_MODE",
        0x10_fefb if board == Board::Mvs => "BIOS_4P_PLUGGED",
        _ => "BIOS_RAM",
    }
}

fn cd_register(address: u32) -> &'static str {
    match address {
        0xff_0000 => "NGCD_DRIVE_STOP",
        0xff_0002 => "NGCD_IRQ_MASK",
        0xff_0004 => "NGCD_VBLANK_MASK",
        0xff_000e | 0xff_000f => "NGCD_IRQ_STATUS_ACK",
        0xff_0060 | 0xff_0061 => "NGCD_DMA_CONTROL",
        0xff_0064..=0xff_0067 => "NGCD_DMA_A1",
        0xff_0068..=0xff_006b => "NGCD_DMA_A2",
        0xff_006c..=0xff_006f => "NGCD_DMA_FILL",
        0xff_0070..=0xff_0073 => "NGCD_DMA_COUNT",
        0xff_007e..=0xff_008f => "NGCD_DMA_PROGRAM",
        0xff_0100 | 0xff_0101 => "NGCD_DECODER_SELECT",
        0xff_0102 | 0xff_0103 => "NGCD_DECODER_DATA",
        0xff_0105 => "NGCD_UPLOAD_TARGET",
        0xff_0111 => "NGCD_SPRITE_DISABLE",
        0xff_0115 => "NGCD_FIX_DISABLE",
        0xff_0119 => "NGCD_OUTPUT_ENABLE",
        0xff_011c => "NGCD_CONFIGURATION",
        0xff_0121 => "NGCD_REQUEST_SPRITE",
        0xff_0123 => "NGCD_REQUEST_PCM",
        0xff_0127 => "NGCD_REQUEST_Z80",
        0xff_0129 => "NGCD_REQUEST_FIX",
        0xff_0131 | 0xff_0141 => "NGCD_RELEASE_SPRITE",
        0xff_0133 | 0xff_0143 => "NGCD_RELEASE_PCM",
        0xff_0147 => "NGCD_RELEASE_Z80",
        0xff_0149 => "NGCD_RELEASE_FIX",
        0xff_0161 => "NGCD_DRIVE_RESPONSE",
        0xff_0163 => "NGCD_DRIVE_COMMAND",
        0xff_0165 => "NGCD_DRIVE_CONTROL",
        0xff_0167 => "NGCD_DRIVE_STATUS",
        0xff_016f => "NGCD_WATCHDOG_CONTROL",
        0xff_0181 => "NGCD_COMMUNICATION_IRQ",
        0xff_0183 => "NGCD_SOUND_RESET",
        0xff_0188 => "NGCD_CDDA_LEFT",
        0xff_018a => "NGCD_CDDA_RIGHT",
        0xff_01a1 => "NGCD_SPRITE_BANK",
        0xff_01a3 => "NGCD_PCM_BANK",
        _ => "NGCD_REGISTERS",
    }
}

fn latch(board: Board, address: u32) -> Option<&'static str> {
    Some(match address {
        0x3a_0001 => "SHADOW_OFF",
        0x3a_0011 => "SHADOW_ON",
        0x3a_0003 => "BIOS_VECTORS",
        0x3a_0013 if board == Board::Cd => "RAM_VECTORS",
        0x3a_0013 => "CART_VECTORS",
        0x3a_0005 if board != Board::Cd => "CARD_UNLOCK_1",
        0x3a_0015 if board != Board::Cd => "CARD_LOCK_1",
        0x3a_0007 if board != Board::Cd => "CARD_LOCK_2",
        0x3a_0017 if board != Board::Cd => "CARD_UNLOCK_2",
        0x3a_0009 if board != Board::Cd => "CARD_REGISTER",
        0x3a_0019 if board != Board::Cd => "CARD_NORMAL",
        0x3a_000b if board == Board::Mvs => "BOARD_FIX_SOUND",
        0x3a_001b if board == Board::Mvs => "CART_FIX_SOUND",
        0x3a_000d if board != Board::Aes => "SRAM_LOCK",
        0x3a_001d if board != Board::Aes => "SRAM_UNLOCK",
        0x3a_000f => "PALETTE_BANK_1",
        0x3a_001f => "PALETTE_BANK_0",
        _ => return None,
    })
}

/// Canonical 68000 byte address. The write side also names address anchors
/// for registers with distinct read and write functions.
#[must_use]
pub fn m68k(board: Board, address: u32, write: bool) -> Option<&'static str> {
    Some(match address {
        0x100..=0x182 => return header(board, address),
        0xc0_0402..=0xc0_0564 => return firmware(board, address),
        0x10_fd80..=0x10_ffff => bios_ram(board, address),
        0x2f_fff0..=0x2f_ffff if write && board != Board::Cd => "P_BANK_SELECT",
        0x30_0000 if !write => "P1_INPUT",
        0x30_0001 if write => "WATCHDOG",
        0x30_0001 if board != Board::Aes => "DIP_SWITCHES",
        0x30_0081 if !write && board != Board::Aes => "TEST_STATUS",
        0x32_0000 if write => "SOUND_COMMAND",
        0x32_0000 => "SOUND_REPLY",
        0x32_0001 if !write => "STATUS_A",
        0x34_0000 if !write => "P2_INPUT",
        0x38_0000 if !write => "STATUS_B",
        0x38_0001 if write && board == Board::Mvs => "CONTROLLER_SELECT",
        0x38_0021 if write && board == Board::Mvs => "SLOT_SELECT",
        0x38_0051 if write && board == Board::Mvs => "CALENDAR_CONTROL",
        0x3a_0001..=0x3a_001f if write => return latch(board, address),
        0x3c_0000 | 0x3c_0008 | 0x3c_000a if !write => "REG_VRAMRW",
        0x3c_0000 => "REG_VRAMADDR",
        0x3c_0002 => "REG_VRAMRW",
        0x3c_000c if !write => "REG_VRAMMOD",
        0x3c_0004 => "REG_VRAMMOD",
        0x3c_000e if !write => "REG_LSPCMODE",
        0x3c_0006 => "REG_LSPCMODE",
        0x3c_0008 => "REG_TIMERHIGH",
        0x3c_000a => "REG_TIMERLOW",
        0x3c_000c => "REG_IRQACK",
        0x3c_000e => "REG_TIMERSTOP",
        0x40_0000..=0x40_1fff => "PALETTE_RAM",
        0x80_0000..=0x80_3fff => "MEMORY_CARD",
        0xff_0000..=0xff_01ff if board == Board::Cd => cd_register(address),
        _ => return None,
    })
}

/// Immediate I/O selects by low byte. Z80 memory labels do not name ports.
#[must_use]
pub fn port(board: Board, low: u8, write: bool) -> Option<&'static str> {
    Some(match (low, write) {
        (0, false) => "SOUND_COMMAND",
        (0, true) if board == Board::Cd => "CLEAR_COMMAND",
        (0, true) => "NMI_ACK",
        (4, false) => "YM2610_STATUS_A",
        (4, true) => "YM2610_A0",
        (5, _) => "YM2610_D0",
        (6, false) => "YM2610_STATUS_B",
        (6, true) => "YM2610_A1",
        (7, _) => "YM2610_D1",
        (8, true) => "NMI_ENABLE",
        (9..=11, true) if board == Board::Cd => "NMI_ENABLE",
        (8, false) if board != Board::Cd => "BANK_F000",
        (9, false) if board != Board::Cd => "BANK_E000",
        (10, false) if board != Board::Cd => "BANK_C000",
        (11, false) if board != Board::Cd => "BANK_8000",
        (12, true) => "SOUND_REPLY",
        (0x18, true) => "NMI_DISABLE",
        _ => return None,
    })
}
