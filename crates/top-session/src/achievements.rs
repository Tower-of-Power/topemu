// SPDX-License-Identifier: MPL-2.0
//! `RetroAchievements` memory maps for every native session in `top-session`
//! (ADR-0022 §4, ADR-0005 §9, `U-0082`, `U-0083`, `U-0084`).
//!
//! # Overview
//!
//! Each supported session implements [`AchievementMemory`] over its read-only,
//! zero-allocation `top-core` getters without modifying guest `MemBlock`
//! storage, execution cuts, debugger state, or active integrity claims.
//!
//! # Memory maps (`rcheevos` `v12.5.0`)
//!
//! ```text
//! Session                              Console ID   RA range            Backing / byte order
//! NativeSession<Md> (MD)               1            $000000..=$00FFFF   68K Work RAM (offset ^ 1)
//!                                                   $010000..=$01FFFF   Cartridge Save RAM (linear)
//! NativeSession<Md> (PBC)              11           $000000..=$001FFF   Z80 WRAM (linear)
//!                                                   $002000..=$009FFF   Cart/Extended RAM (linear)
//! NativeSession<MdCd>                  9            $000000..=$00FFFF   68K Work RAM (offset ^ 1)
//!                                                   $010000..=$08FFFF   512 KiB PRG RAM (offset ^ 1)
//!                                                   $090000..=$0AFFFF   128 KiB Word RAM window (offset ^ 1)
//! NativeSession<S32xProfile<false,     10           $000000..=$00FFFF   68K Work RAM (offset ^ 1)
//!               true, PEER>>                        $010000..=$04FFFF   256 KiB SH-2 SDRAM (offset ^ 1)*
//!                                                   $050000..=$05FFFF   Cartridge RAM (linear)
//! NativeSession<S32xCd>                9            (same 3 regions as Sega CD; U-0084)
//! SmsSession (SMS / GG)                11 / 15      $000000..=$001FFF   System RAM (linear)
//!                                                   $002000..=$009FFF   Cart/Extended RAM (linear)
//! SmsSession (SG-1000 / SC-3000)       33           $000000..=$0003FF   System RAM ($C000, linear)
//!                                                   $000400..=$001FFF   Exp B / upper WRAM ($C400, linear)
//!                                                   $002000..=$003FFF   Exp A ($2000, linear)
//!                                                   $004000..=$005FFF   Cart RAM ($8000, linear)
//! GgPairSession                        15           (delegates to seat A)
//! A2600Session                         25           $000000..=$00007F   RIOT RAM $80..=$FF (linear)
//! Odyssey2Session                      23           $000000..=$00003F   8048 RAM (linear; odyssey2/cheats.rs)
//!                                                   $000040..=$0000BF   External RAM (linear; U-4205)
//! NgcdSession                          56           $000000..=$00F2FF   68K Work RAM $100000.. (linear)
//!                                                   $00F300..=$00FFFF   Reserved RAM $10F300.. (linear)
//! NgpSession                           14           $000000..=$003FFF   Work + Shared RAM (linear; ngp/achievements.rs)
//! PsxSession (memory map only)          12           $000000..=$1FFFFF   Main RAM (linear; psx/cheats.rs)
//!                                                   $200000..=$2003FF   Scratchpad $1F800000 (linear)
//! IntvSession (memory map only)         45           $000000..=$00007F   Compatibility padding (zeros; intv/cheats.rs)
//!                                                   $000080..=$04007F   CP1610 bus $0000..=$FFFF (4 B LE per word)
//! MldSession                           None         (unmapped; always returns 0)
//! GbaSession                           5            $000000..=$007FFF   IWRAM $03000000 (linear)
//!                                                   $008000..=$047FFF   EWRAM $02000000 (linear)
//!                                                   $048000..=$057FFF   SRAM / Flash $0E000000 (linear)
//! VbSession                            28           $000000..=$00FFFF   Work RAM $05000000 (linear; vb/cheats.rs)
//!                                                   $010000..=$01FFFF   Cartridge RAM $06000000 (linear)
//! ChannelFSession                      57           $000000..=$00003F   3850 scratchpad (channelf/cheats.rs)
//!                                                   $000040..=$00083F   Video cells (pin levels)
//!                                                   $000840..=$01083F   Program bus
//!                                                   $010840..=$010C3F   Optional 2102, one byte per bit
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **16-bit word-swap (`offset ^ 1`).** Mega Drive, Sega CD, 32X, and
//!    32X CD 68000 Work RAM, CD PRG RAM, CD Word RAM, and 32X SH-2 SDRAM are
//!    stored in native big-endian order inside `top-core` and adapted with
//!    `offset ^ 1` here to match published `RetroAchievements` sets (`U-0082`).
//!    Cartridge Save RAM remains linear / unswapped (`U-0082`).
//! 2. **Sega CD / 32X CD Word RAM (`U-0083`, `U-0084`).** Exposes the lower
//!    128 KiB Main-CPU `$200000..$21FFFF` window. In 2M mode, reads physical
//!    bytes `0..0x20000` regardless of Main/Sub ownership (avoiding spurious
//!    unmapped reads on frames where the Sub CPU holds 2M RAM). In 1M mode,
//!    reads the active 128 KiB Main-CPU bank selected by `RET`.
//! 3. **32X SH-2 SDRAM caveat (`*`).** Uses `offset ^ 1` per the binding
//!    `rcheevos#302` / `PicoDrive` 2-byte swizzle decision for MD/CD/32X.
//!    `U-0082` notes that live verification against a published 32X set reading
//!    `$06000000` remains pending in conformance testing.
//! 4. **Neo Geo CD byte order.** Exposed linearly from guest
//!    `$100000..$10FFFF` (no `offset ^ 1` swap), matching `neocd_libretro`
//!    (`m68k_read_memory_8` indexes `readBase[address]` linearly over the
//!    2 MiB RAM region starting at `0x00000000`).
//! 5. **SG-1000 / SC-3000 holes.** Stops cleanly at unmapped gaps rather than
//!    mirroring 1 KiB or 2 KiB internal WRAM into Exp B when no Exp B board
//!    is attached. `DahjeeB` disables internal WRAM and owns `$000000..=$001FFF`.
//! 6. **NGP partial reads.** `NgpSession::read_achievement_memory` refuses
//!    reads that cross `$4000` whole; the [`AchievementMemory`] implementation
//!    clamps to remaining bytes so it satisfies the partial-read trait contract
//!    without altering the inherent method.
//! 7. **Authority.** Every read is side-effect free, requires no debugger
//!    authority, and leaves `cut()` and `active_integrity_claim()` unchanged
//!    (ADR-0005 §9).
//! 8. **GBA save window.** The third region holds the first 64 KiB of the
//!    battery image. A 32 KiB SRAM stops at its end, a 128 KiB Flash shows
//!    its first bank whatever bank the game has selected, and an EEPROM,
//!    which the console reaches serially, is unmapped.
//!
//! # Known unknowns
//!
//! - `U-0082` — live-set confirmation of 32X SH-2 SDRAM (`$010000..=$04FFFF`)
//!   byte order remains pending conformance testing.
//! - `U-0083` — Sega CD Word RAM upper 128 KiB in `rcheevos` `v12.5.0`.
//! - `U-0084` — 32X CD maps to `RC_CONSOLE_SEGA_CD` (`9`) without 32X SDRAM.
//! - Neo Geo CD (`$000000..=$00FFFF`) linear big-endian order is verified
//!   against `neocd_libretro`; live-set conformance remains pending per
//!   ADR-0022 §4.
//!
//! # References
//!
//! 1. `docs/adr/0022-retroachievements.md:101-120` (console IDs and maps).
//! 2. `docs/unknowns/U-0082-ra-md-achievement-byte-order.md:12-62`.
//! 3. `docs/unknowns/U-0083-ra-mcd-word-ram-region-size.md:12-54`.
//! 4. `docs/unknowns/U-0084-ra-32xcd-console-id.md:12-48`.
//! 5. `crates/top-session/src/ngp/achievements.rs:1-139`.
//! 6. `crates/top-mcd/src/word.rs`, `Mode::peek_main_window` (2M/1M Word RAM mapping).
//! 7. `crates/top-core/src/ngcd/board.rs:1003-1012` (2 MiB Program RAM block).
//! 8. `crates/top-cart/src/sms/mod.rs:150-172` (`SgWiring::ram` decode).

use top_core::a2600::A2600Ext;
use top_core::ngcd::prelude::*;
use top_core::snes::{SnesDebugExt, SnesExt};
use top_core::{
    Md, MdCd, MdMemoryRegion, S32xCd, S32xProfile,
    cartridge::sms::Mapper,
    sms::{GgPairExt, GgSeat, SmsExt},
};
use top_host_api::{AchievementConsole, AchievementMemory, MemoryMap};

use crate::{
    A2600Session, GgPairSession, LynxSession, MldSession, NGP_ACHIEVEMENT_LEN, NativeSession,
    NgcdSession, NgpSession, SmsSession, SnesSession, gba::GbaSession,
};

const SNES_WRAM_LEN: u32 = 0x2_0000;
const SNES_SRAM_BASE: u32 = 0x2_0000;
const SNES_SRAM_LEN: u32 = 0x8_0000;
const SNES_END: u32 = 0xA_0000;

const MD_WORK_RAM_LEN: u32 = 0x1_0000;
const MD_SAVE_RAM_BASE: u32 = 0x1_0000;
const MD_SAVE_RAM_LEN: u32 = 0x1_0000;
const MD_END: u32 = 0x2_0000;

const MCD_PRG_RAM_BASE: u32 = 0x1_0000;
const MCD_PRG_RAM_LEN: u32 = 0x8_0000;
const MCD_WORD_RAM_BASE: u32 = 0x9_0000;
const MCD_WORD_RAM_LEN: u32 = 0x2_0000;
const MCD_END: u32 = 0xB_0000;

const S32X_SDRAM_BASE: u32 = 0x1_0000;
const S32X_SDRAM_LEN: u32 = 0x4_0000;
const S32X_SAVE_RAM_BASE: u32 = 0x5_0000;
const S32X_SAVE_RAM_LEN: u32 = 0x1_0000;
const S32X_END: u32 = 0x6_0000;

const SMS_WRAM_LEN: u32 = 0x2000;
const SMS_CART_RAM_BASE: u32 = 0x2000;
const SMS_CART_RAM_LEN: u32 = 0x8000;
const SMS_END: u32 = 0xA000;

const SG_EXP_A_BASE: u32 = 0x2000;
const SG_EXP_LEN: u32 = 0x2000;
const SG_CART_RAM_BASE: u32 = 0x4000;
const SG_END: u32 = 0x6000;

const A2600_RIOT_RAM_BASE: u16 = 0x0080;
const A2600_RIOT_RAM_LEN: u32 = 0x0080;

const NGCD_WORK_RAM_GUEST_BASE: usize = 0x10_0000;
const NGCD_WORK_RAM_LEN: usize = 0x1_0000;
const NGCD_WORK_RAM_LEN_U32: u32 = 0x1_0000;

fn read_with(address: u32, out: &mut [u8], read_byte: impl Fn(u32) -> Option<u8>) -> usize {
    let mut copied = 0;
    for slot in out.iter_mut() {
        let Some(cur) = u32::try_from(copied)
            .ok()
            .and_then(|delta| address.checked_add(delta))
        else {
            break;
        };
        let Some(byte) = read_byte(cur) else {
            break;
        };
        *slot = byte;
        copied += 1;
    }
    copied
}

fn read_swapped_slice(slice: &[u8], offset: u32, max_len: u32) -> Option<u8> {
    if offset >= max_len {
        return None;
    }
    let index = usize::try_from(offset ^ 1).ok()?;
    slice.get(index).copied()
}

fn read_linear_slice(slice: &[u8], offset: u32, max_len: u32) -> Option<u8> {
    if offset >= max_len {
        return None;
    }
    let index = usize::try_from(offset).ok()?;
    slice.get(index).copied()
}

fn read_md_byte(work_ram: &[u8], save_ram: &[u8], address: u32) -> Option<u8> {
    match address {
        0..MD_SAVE_RAM_BASE => read_swapped_slice(work_ram, address, MD_WORK_RAM_LEN),
        MD_SAVE_RAM_BASE..MD_END => {
            read_linear_slice(save_ram, address - MD_SAVE_RAM_BASE, MD_SAVE_RAM_LEN)
        }
        _ => None,
    }
}

fn read_sega_cd_byte(
    work_ram: &[u8],
    prg_ram: &[u8],
    read_word_byte: impl Fn(u32) -> Option<u8>,
    address: u32,
) -> Option<u8> {
    match address {
        0..MCD_PRG_RAM_BASE => read_swapped_slice(work_ram, address, MD_WORK_RAM_LEN),
        MCD_PRG_RAM_BASE..MCD_WORD_RAM_BASE => {
            read_swapped_slice(prg_ram, address - MCD_PRG_RAM_BASE, MCD_PRG_RAM_LEN)
        }
        MCD_WORD_RAM_BASE..MCD_END => {
            let offset = address - MCD_WORD_RAM_BASE;
            if offset >= MCD_WORD_RAM_LEN {
                return None;
            }
            read_word_byte(offset ^ 1)
        }
        _ => None,
    }
}

fn read_s32x_byte(work_ram: &[u8], sdram: &[u8], save_ram: &[u8], address: u32) -> Option<u8> {
    match address {
        0..S32X_SDRAM_BASE => read_swapped_slice(work_ram, address, MD_WORK_RAM_LEN),
        S32X_SDRAM_BASE..S32X_SAVE_RAM_BASE => {
            read_swapped_slice(sdram, address - S32X_SDRAM_BASE, S32X_SDRAM_LEN)
        }
        S32X_SAVE_RAM_BASE..S32X_END => {
            read_linear_slice(save_ram, address - S32X_SAVE_RAM_BASE, S32X_SAVE_RAM_LEN)
        }
        _ => None,
    }
}

fn read_sms_gg_byte(wram: &[u8], cart_ram: &[u8], address: u32) -> Option<u8> {
    match address {
        0..SMS_CART_RAM_BASE => read_linear_slice(wram, address, SMS_WRAM_LEN),
        SMS_CART_RAM_BASE..SMS_END => {
            read_linear_slice(cart_ram, address - SMS_CART_RAM_BASE, SMS_CART_RAM_LEN)
        }
        _ => None,
    }
}

fn read_sg1000_byte(wram: &[u8], cart_start: u16, cart_ram: &[u8], address: u32) -> Option<u8> {
    match address {
        0..SG_EXP_A_BASE => {
            if cart_start == 0xC000 {
                read_linear_slice(cart_ram, address, SG_EXP_A_BASE)
            } else {
                read_linear_slice(wram, address, SG_EXP_A_BASE)
            }
        }
        SG_EXP_A_BASE..SG_CART_RAM_BASE if cart_start == 0x2000 => {
            read_linear_slice(cart_ram, address - SG_EXP_A_BASE, SG_EXP_LEN)
        }
        SG_CART_RAM_BASE..SG_END if cart_start == 0x8000 => {
            read_linear_slice(cart_ram, address - SG_CART_RAM_BASE, SG_EXP_LEN)
        }
        _ => None,
    }
}

fn read_a2600_byte(address: u32, peek: impl Fn(u16) -> u8) -> Option<u8> {
    if address >= A2600_RIOT_RAM_LEN {
        return None;
    }
    let offset = u16::try_from(address).ok()?;
    Some(peek(A2600_RIOT_RAM_BASE + offset))
}

fn read_ngcd_byte(program_ram: &[u8], address: u32) -> Option<u8> {
    let work =
        program_ram.get(NGCD_WORK_RAM_GUEST_BASE..NGCD_WORK_RAM_GUEST_BASE + NGCD_WORK_RAM_LEN)?;
    read_linear_slice(work, address, NGCD_WORK_RAM_LEN_U32)
}

fn read_snes_byte(wram: &[u8], sram: &[u8], address: u32) -> Option<u8> {
    match address {
        0..SNES_SRAM_BASE => read_linear_slice(wram, address, SNES_WRAM_LEN),
        SNES_SRAM_BASE..SNES_END => {
            read_linear_slice(sram, address - SNES_SRAM_BASE, SNES_SRAM_LEN)
        }
        _ => None,
    }
}

fn sg_cart_ram(session: &SmsSession) -> (u16, &[u8]) {
    let Some(discrete) = session.session_identity().discrete else {
        return (0, &[]);
    };
    let Mapper::Sg(wiring, _) = discrete.wiring.mapper() else {
        return (0, &[]);
    };
    let (start, size, _aperture) = wiring.ram();
    if size == 0 {
        (0, &[])
    } else {
        (start, session.system.sms_cart_ram())
    }
}

impl AchievementMemory for NativeSession<Md> {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        if self.system.is_pbc() {
            Some(AchievementConsole::MasterSystem)
        } else {
            Some(AchievementConsole::MegaDrive)
        }
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        if self.system.is_pbc() {
            let wram = self.system.sound_ram();
            let cart_ram = self.system.pbc_cart_ram();
            read_with(address, out, |cur| read_sms_gg_byte(wram, cart_ram, cur))
        } else {
            let work_ram = self.system.work_ram();
            let save_ram = self
                .system
                .memory(MdMemoryRegion::SaveRam)
                .unwrap_or_default();
            read_with(address, out, |cur| read_md_byte(work_ram, save_ram, cur))
        }
    }
}

impl AchievementMemory for NativeSession<MdCd> {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::SegaCd)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let work_ram = self.system.work_ram();
        let prg_ram = self.system.cd_prg_ram();
        read_with(address, out, |cur| {
            read_sega_cd_byte(
                work_ram,
                prg_ram,
                |off| self.system.cd_main_word_ram_byte(off),
                cur,
            )
        })
    }
}

impl<const PEER: bool> AchievementMemory for NativeSession<S32xProfile<false, true, PEER>> {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::Sega32x)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let work_ram = self.system.work_ram();
        let sdram = self.system.sdram();
        let save_ram = self.system.export_save();
        read_with(address, out, |cur| {
            read_s32x_byte(work_ram, sdram, save_ram, cur)
        })
    }
}

impl AchievementMemory for NativeSession<S32xCd> {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::SegaCd)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let work_ram = self.system.work_ram();
        let prg_ram = self.system.cd_prg_ram();
        read_with(address, out, |cur| {
            read_sega_cd_byte(
                work_ram,
                prg_ram,
                |off| self.system.cd_main_word_ram_byte(off),
                cur,
            )
        })
    }
}

impl AchievementMemory for SmsSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        let board = self.system.sms_board();
        if board.is_discrete_ti() {
            Some(AchievementConsole::Sg1000)
        } else if board.is_gg() {
            Some(AchievementConsole::GameGear)
        } else {
            Some(AchievementConsole::MasterSystem)
        }
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let wram = self.system.sms_wram();
        if self.system.sms_board().is_discrete_ti() {
            let (cart_start, cart_ram) = sg_cart_ram(self);
            read_with(address, out, |cur| {
                read_sg1000_byte(wram, cart_start, cart_ram, cur)
            })
        } else {
            let cart_ram = self.system.sms_cart_ram();
            read_with(address, out, |cur| read_sms_gg_byte(wram, cart_ram, cur))
        }
    }
}

impl AchievementMemory for GgPairSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::GameGear)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let wram = self.system.gg_wram(GgSeat::A);
        let cart_ram = self.system.gg_cart_ram(GgSeat::A);
        read_with(address, out, |cur| read_sms_gg_byte(wram, cart_ram, cur))
    }
}

impl AchievementMemory for A2600Session {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::Atari2600)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        read_with(address, out, |cur| {
            read_a2600_byte(cur, |addr| self.system.a2600_peek(addr))
        })
    }
}

impl AchievementMemory for GbaSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::GameBoyAdvance)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        // The session's memory map lists EWRAM, then IWRAM.
        let ewram = self.view(0).unwrap_or_default();
        let iwram = self.view(1).unwrap_or_default();
        let save = self.save_window();
        read_with(address, out, |cur| read_gba_byte(iwram, ewram, save, cur))
    }
}

/// One byte of the flattened GBA space: IWRAM, EWRAM, then the save window.
fn read_gba_byte(iwram: &[u8], ewram: &[u8], save: &[u8], address: u32) -> Option<u8> {
    match address {
        0..0x8000 => read_linear_slice(iwram, address, 0x8000),
        0x8000..0x4_8000 => read_linear_slice(ewram, address - 0x8000, 0x4_0000),
        _ => read_linear_slice(save, address.checked_sub(0x4_8000)?, 0x1_0000),
    }
}

/// The published `RetroAchievements` Atari Lynx map (ADR-0027 §11.3) exposes
/// 64 KiB of physical DRAM at `$0000..=$FFFF`, bypassing the `MAPCTL` hardware
/// and boot ROM overlays. Reads at speculative or incomplete cuts copy zero bytes.
impl AchievementMemory for LynxSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::AtariLynx)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let Ok(start) = usize::try_from(address) else {
            return 0;
        };
        let Some(remaining) = self.confirmed_lynx_ram().and_then(|ram| ram.get(start..)) else {
            return 0;
        };
        let count = out.len().min(remaining.len());
        out[..count].copy_from_slice(&remaining[..count]);
        count
    }
}

impl AchievementMemory for NgcdSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::NeoGeoCd)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let Some(program_ram) = self.system.ngcd_ram_slice(0) else {
            return 0;
        };
        read_with(address, out, |cur| read_ngcd_byte(program_ram, cur))
    }
}

impl AchievementMemory for NgpSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::NeoGeoPocket)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let remaining = NGP_ACHIEVEMENT_LEN.saturating_sub(address);
        let count = usize::try_from(remaining)
            .unwrap_or(usize::MAX)
            .min(out.len());
        if count == 0 {
            return 0;
        }
        NgpSession::read_achievement_memory(self, address, &mut out[..count]).map_or(0, |()| count)
    }
}

impl AchievementMemory for SnesSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(AchievementConsole::Snes)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let wram = self.debug.system.snes_memory(top_core::snes::Memory::Wram);
        let sram = self.debug.system.snes_sram();
        read_with(address, out, |cur| read_snes_byte(wram, sram, cur))
    }
}

impl AchievementMemory for MldSession {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        None
    }

    fn read_achievement_memory(&self, _address: u32, _out: &mut [u8]) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MCD_END, MCD_PRG_RAM_BASE, MCD_PRG_RAM_LEN, MCD_WORD_RAM_BASE, MCD_WORD_RAM_LEN, MD_END,
        MD_SAVE_RAM_BASE, MD_WORK_RAM_LEN, NGCD_WORK_RAM_GUEST_BASE, NGCD_WORK_RAM_LEN,
        S32X_SAVE_RAM_BASE, S32X_SDRAM_BASE, S32X_SDRAM_LEN, read_a2600_byte, read_gba_byte,
        read_md_byte, read_ngcd_byte, read_s32x_byte, read_sega_cd_byte, read_sg1000_byte,
        read_sms_gg_byte, read_with,
    };
    use alloc::vec;

    fn run_lynx_ra_frame(session: &mut crate::LynxSession, phase: top_host_api::ExecutionPhase) {
        use top_host_api::{
            AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch,
            RunControl, RunOutcome, VideoOut,
        };

        struct Discard;

        impl AudioSink for Discard {
            fn push(&mut self, _: PcmBatch<'_>) {}
        }

        impl EffectSink for Discard {
            fn stage(&mut self, _: Effect) {}
        }

        let control = RunControl {
            video: phase == ExecutionPhase::Retained,
            audio: false,
            audio_never_needed: false,
            phase,
        };
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Discard,
        };
        assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
    }

    #[test]
    fn gba_flattens_iwram_ewram_and_the_save_window() {
        let iwram = vec![1; 0x8000];
        let ewram = vec![2; 0x4_0000];
        let save = vec![3; 0x8000];
        let at = |address| read_gba_byte(&iwram, &ewram, &save, address);
        assert_eq!(at(0), Some(1));
        assert_eq!(at(0x7fff), Some(1));
        assert_eq!(at(0x8000), Some(2));
        assert_eq!(at(0x4_7fff), Some(2));
        assert_eq!(at(0x4_8000), Some(3));
        assert_eq!(at(0x4_ffff), Some(3));
        // A 32 KiB SRAM ends inside the 64 KiB window.
        assert_eq!(at(0x5_0000), None);
        assert_eq!(at(u32::MAX), None);
    }

    #[test]
    fn lynx_ra_memory_map_reads_confirmed_dram() {
        use core::num::{NonZeroU8, NonZeroU64};
        use top_core::{
            cartridge::lynx::{ResolveOptions, resolve},
            lynx::{LynxBoot, LynxConfig, LynxExt, LynxModel, LynxRunExt},
        };
        use top_host_api::{
            AchievementConsole, AchievementMemory, CoreSession, ExecutionPhase, HostEvent,
            HostEventKind,
        };

        let image = vec![0x11; 65_536];
        let cart = resolve(&image, ResolveOptions::default()).unwrap();
        let mut boot = [0xea; 512];
        let program = [
            0xad, 0xb0, 0xfc, // LDA JOYSTICK
            0x29, 0x01, // AND #A
            0xf0, 0xf9, // BEQ $FE00
            0xa9, 0xa5, // LDA #$A5
            0x85, 0x80, // STA $80
            0x80, 0xfe, // BRA *
        ];
        boot[..program.len()].copy_from_slice(&program);
        boot[0x1fc..0x1fe].copy_from_slice(&0xfe00_u16.to_le_bytes());
        let mut session = crate::LynxSession::boot(
            &cart,
            LynxConfig {
                model: LynxModel::LynxI,
                ..LynxConfig::default()
            },
            Some(LynxBoot::synthetic(boot)),
            crate::LynxInitialSaves::default(),
            None,
            NonZeroU64::MIN,
        )
        .unwrap();
        let overlays = [
            (0xfc00, 0x11),
            (0xfd00, 0x22),
            (0xfe00, 0x33),
            (0xfff9, 0x44),
            (0xfffe, 0x55),
            (0xffff, 0x66),
        ];
        for (address, value) in overlays {
            session.system.lynx_write_dram(address, value);
        }
        session.system.lynx_write_dram(0x80, 0x5a);
        assert_eq!(session.system.lynx_peek(0xfff9), 0);
        let before = session.state_hash().unwrap();
        let cut = session.cut();
        let claim = session.active_integrity_claim();
        let writes = session.outside_writes();

        let console = session.achievement_console();
        assert_eq!(console, Some(AchievementConsole::AtariLynx));
        assert_eq!(console.unwrap().console_id(), 13);
        for (address, value) in overlays {
            assert_ne!(session.system.lynx_peek(address), value);
            assert_eq!(
                session.read_achievement_byte(u32::from(address)),
                Some(value)
            );
        }
        let mut tail = [0x99; 3];
        assert_eq!(session.read_achievement_memory(0xfffe, &mut tail), 2);
        assert_eq!(tail, [0x55, 0x66, 0x99]);
        for address in [0x1_0000, u32::MAX] {
            assert_eq!(session.read_achievement_memory(address, &mut tail), 0);
            assert_eq!(session.read_achievement_byte(address), None);
        }
        assert_eq!(tail, [0x55, 0x66, 0x99]);
        assert_eq!(session.state_hash().unwrap(), before);
        assert_eq!(session.cut(), cut);
        assert_eq!(session.active_integrity_claim(), claim);
        assert_eq!(session.outside_writes(), writes);

        // The pad edge falls into the prediction after the first retained cut.
        session.set_run_ahead(NonZeroU8::new(1)).unwrap();
        session
            .push_event(HostEvent {
                at: Some(session.system.next_frame_cut()),
                kind: HostEventKind::Pad {
                    port: 0,
                    buttons: 1 << 8,
                },
            })
            .unwrap();
        run_lynx_ra_frame(&mut session, ExecutionPhase::Retained);
        assert_eq!(session.read_achievement_byte(0x80), Some(0x5a));

        let mut checkpoint = session.checkpoint().unwrap();
        run_lynx_ra_frame(&mut session, ExecutionPhase::Speculative);
        assert_eq!(session.system.lynx_ram()[0x80], 0xa5);
        assert_eq!(session.read_achievement_memory(0x80, &mut tail), 0);
        assert_eq!(tail, [0x55, 0x66, 0x99]);
        assert_eq!(session.read_achievement_byte(0x80), None);
        session.restore_checkpoint(&mut checkpoint).unwrap();
        assert_eq!(session.read_achievement_byte(0x80), Some(0x5a));
        run_lynx_ra_frame(&mut session, ExecutionPhase::Retained);
        assert_eq!(session.read_achievement_byte(0x80), Some(0xa5));
    }

    #[test]
    fn md_swaps_work_ram_and_keeps_save_ram_linear_across_seam() {
        let mut work = vec![0u8; MD_WORK_RAM_LEN as usize];
        work[0] = 0x11;
        work[1] = 0x22;
        work[0xfffe] = 0xaa;
        work[0xffff] = 0xbb;
        let save = [0x33u8, 0x44, 0x55, 0x66];

        // Work RAM reads word-swapped (`offset ^ 1`).
        let mut head = [0u8; 2];
        assert_eq!(
            read_with(0, &mut head, |cur| read_md_byte(&work, &save, cur)),
            2
        );
        assert_eq!(head, [0x22, 0x11]);

        // Cross-region read swaps Work RAM and keeps Save RAM linear.
        let mut seam = [0u8; 4];
        assert_eq!(
            read_with(MD_SAVE_RAM_BASE - 2, &mut seam, |cur| read_md_byte(
                &work, &save, cur
            )),
            4
        );
        assert_eq!(seam, [0xbb, 0xaa, 0x33, 0x44]);

        // Short Save RAM stops cleanly without mutating trailing bytes.
        let mut tail = [0x99u8; 4];
        assert_eq!(
            read_with(MD_SAVE_RAM_BASE + 2, &mut tail, |cur| read_md_byte(
                &work, &save, cur
            )),
            2
        );
        assert_eq!(tail, [0x55, 0x66, 0x99, 0x99]);

        // No Save RAM stops at end of Work RAM; past MD_END reads zero bytes.
        let mut empty_save_seam = [0x77u8; 4];
        assert_eq!(
            read_with(MD_SAVE_RAM_BASE - 2, &mut empty_save_seam, |cur| {
                read_md_byte(&work, &[], cur)
            }),
            2
        );
        assert_eq!(empty_save_seam, [0xbb, 0xaa, 0x77, 0x77]);
        assert_eq!(
            read_with(MD_END, &mut tail, |cur| read_md_byte(&work, &save, cur)),
            0
        );
        assert_eq!(
            read_with(u32::MAX, &mut tail, |cur| read_md_byte(&work, &save, cur)),
            0
        );
    }

    #[test]
    fn sega_cd_swaps_all_three_regions_and_stops_at_0x0b0000() {
        let mut work = vec![0u8; MD_WORK_RAM_LEN as usize];
        work[0xfffe] = 0x10;
        work[0xffff] = 0x20;
        let mut prg = vec![0u8; MCD_PRG_RAM_LEN as usize];
        prg[0] = 0x30;
        prg[1] = 0x40;
        prg[0x7_fffe] = 0x50;
        prg[0x7_ffff] = 0x60;
        let mut word_ram = vec![0u8; MCD_WORD_RAM_LEN as usize];
        word_ram[0] = 0x70;
        word_ram[1] = 0x80;
        word_ram[0x1_fffe] = 0x90;
        word_ram[0x1_ffff] = 0xa0;

        let read = |addr: u32, out: &mut [u8]| {
            read_with(addr, out, |cur| {
                read_sega_cd_byte(
                    &work,
                    &prg,
                    |off| {
                        usize::try_from(off)
                            .ok()
                            .and_then(|i| word_ram.get(i).copied())
                    },
                    cur,
                )
            })
        };

        // Work RAM -> PRG RAM seam.
        let mut prg_seam = [0u8; 4];
        assert_eq!(read(MCD_PRG_RAM_BASE - 2, &mut prg_seam), 4);
        assert_eq!(prg_seam, [0x20, 0x10, 0x40, 0x30]);

        // PRG RAM -> Word RAM seam.
        let mut word_seam = [0u8; 4];
        assert_eq!(read(MCD_WORD_RAM_BASE - 2, &mut word_seam), 4);
        assert_eq!(word_seam, [0x60, 0x50, 0x80, 0x70]);

        // End boundary stops cleanly at $0B0000.
        let mut tail = [0xeeu8; 4];
        assert_eq!(read(MCD_END - 2, &mut tail), 2);
        assert_eq!(tail, [0xa0, 0x90, 0xee, 0xee]);
        assert_eq!(read(MCD_END, &mut tail), 0);
    }

    #[test]
    fn s32x_swaps_work_and_sdram_and_keeps_cart_ram_linear() {
        let mut work = vec![0u8; MD_WORK_RAM_LEN as usize];
        work[0xfffe] = 0x01;
        work[0xffff] = 0x02;
        let mut sdram = vec![0u8; S32X_SDRAM_LEN as usize];
        sdram[0] = 0x03;
        sdram[1] = 0x04;
        sdram[0x3_fffe] = 0x05;
        sdram[0x3_ffff] = 0x06;
        let save = [0x07u8, 0x08];

        let mut sdram_seam = [0u8; 4];
        assert_eq!(
            read_with(S32X_SDRAM_BASE - 2, &mut sdram_seam, |cur| {
                read_s32x_byte(&work, &sdram, &save, cur)
            }),
            4
        );
        assert_eq!(sdram_seam, [0x02, 0x01, 0x04, 0x03]);

        let mut save_seam = [0xbbu8; 6];
        assert_eq!(
            read_with(S32X_SAVE_RAM_BASE - 2, &mut save_seam, |cur| {
                read_s32x_byte(&work, &sdram, &save, cur)
            }),
            4
        );
        assert_eq!(save_seam, [0x06, 0x05, 0x07, 0x08, 0xbb, 0xbb]);
    }

    #[test]
    fn sms_gg_and_pbc_read_linear_across_wram_and_cart_ram() {
        let mut wram = vec![0u8; 0x2000];
        wram[0x1ffe] = 0xca;
        wram[0x1fff] = 0xfe;
        let cart = [0xbau8, 0xbe];
        let mut seam = [0x42u8; 6];
        assert_eq!(
            read_with(0x1ffe, &mut seam, |cur| read_sms_gg_byte(&wram, &cart, cur)),
            4
        );
        assert_eq!(seam, [0xca, 0xfe, 0xba, 0xbe, 0x42, 0x42]);
        assert_eq!(
            read_with(0xa000, &mut seam, |cur| read_sms_gg_byte(&wram, &cart, cur)),
            0
        );
    }

    #[test]
    fn sg1000_and_sc3000_map_exp_and_cart_ram_without_false_mirroring() {
        // Bare SG-1000 (1 KiB WRAM): stops cleanly at $000400.
        let mut sg_wram = vec![0u8; 0x400];
        sg_wram[0x3ff] = 0x12;
        let mut buf = [0xffu8; 4];
        assert_eq!(
            read_with(0x3ff, &mut buf, |cur| read_sg1000_byte(
                &sg_wram,
                0,
                &[],
                cur
            )),
            1
        );
        assert_eq!(buf, [0x12, 0xff, 0xff, 0xff]);
        assert_eq!(
            read_with(0x2000, &mut buf, |cur| read_sg1000_byte(
                &sg_wram,
                0,
                &[],
                cur
            )),
            0
        );

        // SC-3000 (2 KiB WRAM) with Castle Cart RAM at $8000 -> RA $004000.
        let mut sc3000_wram = vec![0u8; 0x800];
        sc3000_wram[0x7ff] = 0x34;
        let cart = [0x56u8, 0x78];
        assert_eq!(
            read_with(0x7ff, &mut buf, |cur| {
                read_sg1000_byte(&sc3000_wram, 0x8000, &cart, cur)
            }),
            1
        );
        assert_eq!(buf[0], 0x34);
        assert_eq!(
            read_with(0x4000, &mut buf, |cur| {
                read_sg1000_byte(&sc3000_wram, 0x8000, &cart, cur)
            }),
            2
        );
        assert_eq!(&buf[..2], &[0x56, 0x78]);

        // DahjeeA maps Exp A at $2000 -> RA $002000.
        let exp_a = [0x9au8, 0xbc];
        assert_eq!(
            read_with(0x2000, &mut buf, |cur| {
                read_sg1000_byte(&sg_wram, 0x2000, &exp_a, cur)
            }),
            2
        );
        assert_eq!(&buf[..2], &[0x9a, 0xbc]);

        // DahjeeB disables internal WRAM and owns $000000..=$001FFF.
        let mut exp_b = vec![0u8; 0x2000];
        exp_b[0x3ff] = 0xde;
        exp_b[0x400] = 0xf0;
        let mut seam = [0u8; 2];
        assert_eq!(
            read_with(0x3ff, &mut seam, |cur| {
                read_sg1000_byte(&[], 0xc000, &exp_b, cur)
            }),
            2
        );
        assert_eq!(seam, [0xde, 0xf0]);
    }

    #[test]
    fn a2600_maps_riot_ram_0x80_to_0xff() {
        let mut riot = [0u8; 0x100];
        riot[0x80] = 0xaa;
        riot[0xff] = 0x55;
        let mut buf = [0x33u8; 4];
        assert_eq!(
            read_with(0, &mut buf, |cur| {
                read_a2600_byte(cur, |addr| riot[usize::from(addr)])
            }),
            4
        );
        assert_eq!(buf[0], 0xaa);
        assert_eq!(
            read_with(0x7f, &mut buf, |cur| {
                read_a2600_byte(cur, |addr| riot[usize::from(addr)])
            }),
            1
        );
        assert_eq!(buf[0], 0x55);
        assert_eq!(
            read_with(0x80, &mut buf, |cur| {
                read_a2600_byte(cur, |addr| riot[usize::from(addr)])
            }),
            0
        );
    }

    #[test]
    fn ngcd_reads_linear_big_endian_work_and_reserved_ram() {
        let mut program = vec![0u8; 0x20_0000];
        program[NGCD_WORK_RAM_GUEST_BASE] = 0x12;
        program[NGCD_WORK_RAM_GUEST_BASE + 1] = 0x34;
        program[NGCD_WORK_RAM_GUEST_BASE + 0xf2ff] = 0x56;
        program[NGCD_WORK_RAM_GUEST_BASE + 0xf300] = 0x78;
        program[NGCD_WORK_RAM_GUEST_BASE + NGCD_WORK_RAM_LEN - 1] = 0x9a;

        let mut head = [0u8; 2];
        assert_eq!(
            read_with(0, &mut head, |cur| read_ngcd_byte(&program, cur)),
            2
        );
        assert_eq!(head, [0x12, 0x34]);

        let mut seam = [0u8; 2];
        assert_eq!(
            read_with(0xf2ff, &mut seam, |cur| read_ngcd_byte(&program, cur)),
            2
        );
        assert_eq!(seam, [0x56, 0x78]);

        let mut tail = [0xeeu8; 4];
        assert_eq!(
            read_with(0xffff, &mut tail, |cur| read_ngcd_byte(&program, cur)),
            1
        );
        assert_eq!(tail, [0x9a, 0xee, 0xee, 0xee]);
        assert_eq!(
            read_with(0x1_0000, &mut tail, |cur| read_ngcd_byte(&program, cur)),
            0
        );
    }

    #[test]
    fn read_with_handles_empty_buffer_and_u32_wrap() {
        assert_eq!(read_with(0, &mut [], |_| Some(1)), 0);
        let mut out = [0x77u8; 4];
        assert_eq!(
            read_with(u32::MAX - 1, &mut out, |addr| Some(addr.to_le_bytes()[0])),
            2
        );
        assert_eq!(out, [0xfe, 0xff, 0x77, 0x77]);
    }
}
