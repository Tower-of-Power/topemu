// SPDX-License-Identifier: MPL-2.0
//! Host mirrors of the named regions (frontend plan 3.1, 3.1.2, ADR-0022 §4).
//!
//! A libretro host writes through the pointers `retro_get_memory_data` and
//! `SET_MEMORY_MAPS` hand out, at any time between calls. Those pointers
//! never point into a `MemBlock` (ADR-0003 §2.5): they point at a mirror
//! the adapter owns. Read-write mirrors are imported at the entry of
//! `retro_run`, `retro_serialize` and `retro_reset`, one page at a time and
//! only for a page that differs, and exported at their exit and at the exit
//! of a successful `retro_unserialize`.
//!
//! Per U-0082, `rcheevos` ignores `RETRO_MEMDESC_BIGENDIAN` and `addrspace`,
//! so Mega Drive 68000 Work RAM (`$FF0000..$FFFFFF`) is stored 16-bit
//! word-swapped (`offset ^ 1`) in its mirror while Cartridge SRAM remains
//! linear. SMS/GG/PBC Cartridge SRAM publishes `start: 0x01_0000` to match
//! `rcheevos`'s `consoleinfo.c`. Neo Geo CD 68000 Work RAM (`$100000`) and
//! 32X SH-2 SDRAM (`$06000000`) are currently export-only read-only mirrors
//! populated through `CoreSession::probe()`.

use std::{
    ffi::{c_uint, c_void},
    ptr::{self, NonNull},
    slice,
};

use top_core::{MdMemoryRegion, PAGE};
use top_host_api::{AddressSpace, CoreSession as _, MemoryMap as _};
use top_libretro_abi as abi;

use super::{Environment, Session};

/// Where the 68000 sees its work RAM: offset 0 of `WorkRam` is the byte at
/// `$FF0000` (F2, frontend plan 8.1 Q35).
const WORK_RAM_START: usize = 0xff_0000;
/// Virtual real address for SMS/GG/PBC Cartridge RAM in `rcheevos` `consoleinfo.c`.
const SMS_SAVE_RAM_START: usize = 0x01_0000;
/// 32X SH-2 shared SDRAM base (`$06000000`, 256 KiB) and its cache-through alias.
const MARS_SDRAM_START: usize = 0x0600_0000;
const MARS_SDRAM_CACHE_THROUGH: u64 = 0x2600_0000;
const MARS_SDRAM_LEN: usize = 0x04_0000;
const MARS_SH_MASTER_SPACE: u32 = 3;
/// Neo Geo CD 68000 Work RAM base (`$100000..$10FFFF`, 64 KiB) in Program RAM.
const NGCD_WORK_RAM_START: usize = 0x10_0000;
const NGCD_WORK_RAM_START_U64: u64 = 0x10_0000;
const NGCD_WORK_RAM_LEN: usize = 0x01_0000;
const NGCD_PROGRAM_SPACE: u32 = 2;

/// Copy bytes with 16-bit word-swap (`offset ^ 1`). Because `^ 1` is an
/// involution, the same helper converts both guest->RA mirror and RA mirror->guest
/// (U-0082). An odd trailing byte, if any, is copied unchanged.
fn copy_word_swapped(dst: &mut [u8], src: &[u8]) {
    debug_assert_eq!(dst.len(), src.len());
    let pairs = src.len() & !1;
    let mut i = 0;
    while i < pairs {
        dst[i] = src[i + 1];
        dst[i + 1] = src[i];
        i += 2;
    }
    if pairs < src.len() {
        dst[pairs] = src[pairs];
    }
}

fn page_differs_swapped(mirror: &[u8], machine: &[u8]) -> bool {
    debug_assert_eq!(mirror.len(), machine.len());
    let pairs = mirror.len() & !1;
    let mut i = 0;
    while i < pairs {
        if mirror[i] != machine[i + 1] || mirror[i + 1] != machine[i] {
            return true;
        }
        i += 2;
    }
    pairs < mirror.len() && mirror[pairs] != machine[pairs]
}

/// One heap buffer a host may write through a raw pointer. It is never
/// reallocated, and Rust never holds a reference to it across a call
/// boundary, so the host's writes alias nothing.
struct Mirror {
    bytes: NonNull<u8>,
    len: usize,
    /// The next `set` keeps the host's bytes, which the machine has not taken.
    held: bool,
}

// SAFETY: the buffer is owned and freed by this value alone. The ABI
// serialises every call into the image, and the core's mutex guards it.
unsafe impl Send for Mirror {}

impl Mirror {
    fn new(initial: &[u8]) -> Self {
        let boxed: Box<[u8]> = initial.into();
        let len = boxed.len();
        let bytes = NonNull::new(Box::into_raw(boxed).cast::<u8>()).expect("a box is not null");
        Self {
            bytes,
            len,
            held: false,
        }
    }

    fn new_swapped(initial: &[u8]) -> Self {
        let mut swapped = vec![0u8; initial.len()];
        copy_word_swapped(&mut swapped, initial);
        let boxed: Box<[u8]> = swapped.into_boxed_slice();
        let len = boxed.len();
        let bytes = NonNull::new(Box::into_raw(boxed).cast::<u8>()).expect("a box is not null");
        Self {
            bytes,
            len,
            held: false,
        }
    }

    fn zeroed(len: usize) -> Self {
        let boxed: Box<[u8]> = vec![0u8; len].into_boxed_slice();
        let bytes = NonNull::new(Box::into_raw(boxed).cast::<u8>()).expect("a box is not null");
        Self {
            bytes,
            len,
            held: false,
        }
    }

    fn get(&self) -> &[u8] {
        // SAFETY: the allocation is live and initialised. The host writes
        // only between calls into the core, never while this borrow lives.
        unsafe { slice::from_raw_parts(self.bytes.as_ptr(), self.len) }
    }

    fn set(&mut self, bytes: &[u8]) {
        if !core::mem::take(&mut self.held) {
            self.set_range(0, bytes);
        }
    }

    /// Keep the host's image over the next `set` when the machine was inside
    /// an unfinished run, so that the next import offers it again.
    fn hold_if_unfinished<E>(&mut self, result: &Result<(), top_core::EditError<E>>) {
        self.held = matches!(result, Err(top_core::EditError::State(_)));
    }

    fn set_swapped(&mut self, bytes: &[u8]) {
        // SAFETY: as in `get`; the allocation includes the region at offset 0.
        let mirror = unsafe { slice::from_raw_parts_mut(self.bytes.as_ptr(), self.len) };
        copy_word_swapped(&mut mirror[..bytes.len()], bytes);
    }

    fn fill_from(&mut self, f: impl FnOnce(&mut [u8]) -> bool) -> bool {
        // SAFETY: as in `get`; the host writes only between calls into the core.
        let mirror = unsafe { slice::from_raw_parts_mut(self.bytes.as_ptr(), self.len) };
        f(mirror)
    }

    fn set_range(&mut self, offset: usize, bytes: &[u8]) {
        // SAFETY: as in `get`; the allocation includes the region at this offset.
        let mirror = unsafe { slice::from_raw_parts_mut(self.bytes.as_ptr(), self.len) };
        mirror[offset..offset + bytes.len()].copy_from_slice(bytes);
    }

    fn changed_pages<'a>(&'a self, offset: usize, machine: &[u8]) -> Vec<(usize, &'a [u8])> {
        self.get()[offset..offset + machine.len()]
            .chunks(PAGE)
            .zip(machine.chunks(PAGE))
            .enumerate()
            .filter_map(|(page, (mirror, machine))| (mirror != machine).then_some((page, mirror)))
            .collect()
    }

    fn changed_pages_swapped(&self, offset: usize, machine: &[u8]) -> Vec<(usize, Vec<u8>)> {
        debug_assert_eq!(PAGE % 2, 0);
        self.get()[offset..offset + machine.len()]
            .chunks(PAGE)
            .zip(machine.chunks(PAGE))
            .enumerate()
            .filter_map(|(page, (mirror, machine))| {
                if !page_differs_swapped(mirror, machine) {
                    return None;
                }
                let mut guest = vec![0u8; mirror.len()];
                copy_word_swapped(&mut guest, mirror);
                Some((page, guest))
            })
            .collect()
    }

    fn pointer(&self) -> *mut c_void {
        if self.len == 0 {
            ptr::null_mut()
        } else {
            self.bytes.as_ptr().cast()
        }
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        // SAFETY: the pointer came from Box::into_raw of a slice of len bytes.
        drop(unsafe {
            Box::from_raw(ptr::slice_from_raw_parts_mut(self.bytes.as_ptr(), self.len))
        });
    }
}

/// One mirror per ABI memory ID. System RAM includes physical work RAM
/// followed by volatile expansion RAM. Battery RAM has its own mirror. Sound RAM (`MdMemoryRegion::SoundRam`) has no
/// mirror because no libretro host path reaches it (it is neither a
/// `RETRO_MEMORY_*` id nor part of ADR-0006 §1.5's MD memory map;
/// `NativeSession::import_ram` still accepts it for the debugger). Allocated
/// at load and freed at unload, so the pointers stay valid for the whole
/// session, as the header requires of a memory descriptor.
pub struct Mirrors {
    work: Mirror,
    sdram: Option<Mirror>,
    save: Mirror,
    backup: Option<Mirror>,
    xband_game_save: Option<Mirror>,
}

impl Mirrors {
    #[allow(clippy::too_many_lines)] // Mirrors each session family's RAM layout into owned buffers.
    pub fn new(session: &mut Session) -> Self {
        match session {
            // No verified PC-FX map; the core writes its own backup files.
            Session::Pcfx(_) => Self {
                work: Mirror::new(&[]),
                sdram: None,
                save: Mirror::new(&[]),
                backup: None,
                xband_game_save: None,
            },
            Session::Nes(nes) => Self {
                work: Mirror::new(nes.session.view(0).unwrap_or_default()),
                sdram: None,
                save: Mirror::new(&[]),
                backup: None,
                xband_game_save: None,
            },
            Session::NeoGeo(session) => {
                let mut work = Mirror::zeroed(super::neogeo::WORK_RAM_LEN);
                let _ = work.fill_from(|dst| session.read_achievement_memory(0, dst).is_some());
                let save = if session.has_card_slot() {
                    Mirror::new(session.card_bytes())
                } else {
                    Mirror::new(&[])
                };
                let backup = session.backup_ram().map(Mirror::new);
                Self {
                    work,
                    sdram: None,
                    save,
                    backup,
                    xband_game_save: None,
                }
            }
            Session::Ngcd(session) => {
                // Export-only mirror: `CoreSession::probe()` is `None` under integrity
                // mode (latent today since `top-libretro` never claims integrity).
                let work = session
                    .probe()
                    .and_then(|probe| {
                        let mut mirror = Mirror::zeroed(NGCD_WORK_RAM_LEN);
                        mirror
                            .fill_from(|dst| {
                                probe
                                    .peek(
                                        AddressSpace(NGCD_PROGRAM_SPACE),
                                        NGCD_WORK_RAM_START_U64,
                                        dst,
                                    )
                                    .is_ok()
                            })
                            .then_some(mirror)
                    })
                    .unwrap_or_else(|| Mirror::new(&[]));
                Self {
                    work,
                    sdram: None,
                    save: Mirror::new(session.card()),
                    backup: None,
                    xband_game_save: None,
                }
            }
            Session::Mars(session) => {
                // Export-only mirror: `CoreSession::probe()` is `None` under integrity
                // mode or with a Mars accelerator (latent today in `top-libretro`).
                let sdram = session.probe().and_then(|probe| {
                    let mut mirror = Mirror::zeroed(MARS_SDRAM_LEN);
                    mirror
                        .fill_from(|dst| {
                            probe
                                .peek(
                                    AddressSpace(MARS_SH_MASTER_SPACE),
                                    MARS_SDRAM_CACHE_THROUGH,
                                    dst,
                                )
                                .is_ok()
                        })
                        .then_some(mirror)
                });
                Self {
                    work: Mirror::new(&[]),
                    sdram,
                    save: Mirror::new(session.save_ram()),
                    backup: None,
                    xband_game_save: None,
                }
            }
            Session::Md(session) => {
                let work_bytes = session
                    .memory_region(MdMemoryRegion::WorkRam)
                    .unwrap_or_default();
                let work = if session.is_pbc() {
                    Mirror::new(work_bytes)
                } else {
                    // Per U-0082, rcheevos ignores RETRO_MEMDESC_BIGENDIAN; MD 68000
                    // Work RAM is 16-bit word-swapped (`offset ^ 1`) in the mirror.
                    Mirror::new_swapped(work_bytes)
                };
                Self {
                    xband_game_save: session.xband_game_save().map(Mirror::new),
                    work,
                    sdram: None,
                    save: Mirror::new(
                        session
                            .memory_region(MdMemoryRegion::SaveRam)
                            .unwrap_or_default(),
                    ),
                    backup: None,
                }
            }
            Session::Sms(session) => {
                let wram = session.work_ram();
                let cart = session
                    .volatile_cart_ram()
                    .map_or(&[][..], |(_, _, bytes)| bytes);
                Self {
                    work: Mirror::new(&[wram, cart].concat()),
                    sdram: None,
                    save: Mirror::new(session.battery_ram().map_or(&[][..], |save| save.bytes)),
                    backup: None,
                    xband_game_save: None,
                }
            }
        }
    }

    pub fn clear_map(environment: Environment) {
        environment.call(
            abi::RETRO_ENVIRONMENT_SET_MEMORY_MAPS,
            &mut abi::MemoryMap {
                descriptors: ptr::null(),
                num_descriptors: 0,
            },
        );
    }

    /// `SET_MEMORY_MAPS` in the layout of ADR-0006 §1.5: CPU work RAM
    /// followed by any volatile expansion RAM. The separate battery save
    /// bytes are the save file's, which for most boards are not laid out
    /// at a 68000 address, so they get their own address space, `SRAM`,
    /// from 0 (U-0082 records the choice). The host keeps its own copy.
    #[allow(clippy::too_many_lines)] // Emits per-family libretro memory descriptors (U-0082).
    pub fn publish(&self, environment: Environment, session: &Session) {
        let mut descriptors = Vec::new();
        let cart_ram = match session {
            Session::Sms(session) => session.volatile_cart_ram(),
            Session::Md(_)
            | Session::Mars(_)
            | Session::Ngcd(_)
            | Session::NeoGeo(_)
            | Session::Nes(_)
            | Session::Pcfx(_) => None,
        };
        let work_len = self.work.len - cart_ram.map_or(0, |(_, _, bytes)| bytes.len());
        let work_desc = |offset, start, select, disconnect, len, flags| abi::MemoryDescriptor {
            flags: abi::RETRO_MEMDESC_SYSTEM_RAM | flags,
            ptr: self.work.pointer(),
            offset,
            start,
            select,
            disconnect,
            len,
            addrspace: ptr::null(),
        };
        if work_len != 0 {
            descriptors.push(match session {
                Session::Nes(_) => {
                    work_desc(0, 0, 0xe000, 0x1800, work_len, abi::RETRO_MEMDESC_CONST)
                }
                // Per U-0082, rcheevos ignores RETRO_MEMDESC_BIGENDIAN; MD 68000
                // Work RAM is already 16-bit word-swapped (`offset ^ 1`) in `self.work`.
                Session::Md(session) if !session.is_pbc() => {
                    work_desc(0, WORK_RAM_START, 0, 0, work_len, 0)
                }
                // Neo Geo CD 68000 Work RAM ($100000..$10FFFF, 64 KiB). Byte order
                // stays raw guest big-endian pending E10.1-2 verification (ADR-0022 §4).
                Session::Ngcd(_) => work_desc(
                    0,
                    NGCD_WORK_RAM_START,
                    0,
                    0,
                    work_len,
                    abi::RETRO_MEMDESC_BIGENDIAN | abi::RETRO_MEMDESC_CONST,
                ),
                // Neo Geo AES/MVS 68000 Work RAM ($100000..$10FFFF, 64 KiB).
                // Byte order stays raw guest big-endian (top-session/src/neogeo/achievements.rs).
                Session::NeoGeo(_) => work_desc(
                    0,
                    super::neogeo::WORK_RAM_START,
                    0,
                    0,
                    work_len,
                    abi::RETRO_MEMDESC_BIGENDIAN | abi::RETRO_MEMDESC_CONST,
                ),
                // The physical WRAM repeats across $C000–FFFF.
                Session::Md(_) | Session::Sms(_) => {
                    work_desc(0, 0xc000, 0xc000, 0x4000 - work_len, work_len, 0)
                }
                Session::Pcfx(_) => unreachable!("PC-FX publishes no work RAM"),
                Session::Mars(_) => {
                    unreachable!("32X 68K RAM is not yet exposed by top-session")
                }
            });
        }
        if let Some(sdram) = &self.sdram {
            // 32X SH-2 SDRAM ($06000000..$0603FFFF, 256 KiB). Byte order stays
            // raw guest big-endian pending live 32X set verification (U-0082).
            descriptors.push(abi::MemoryDescriptor {
                flags: abi::RETRO_MEMDESC_SYSTEM_RAM
                    | abi::RETRO_MEMDESC_BIGENDIAN
                    | abi::RETRO_MEMDESC_CONST,
                ptr: sdram.pointer(),
                offset: 0,
                start: MARS_SDRAM_START,
                select: 0,
                disconnect: 0,
                len: sdram.len,
                addrspace: ptr::null(),
            });
        }
        if let Some((start, aperture, bytes)) = cart_ram {
            descriptors.push(work_desc(
                work_len,
                usize::from(start),
                0xffff & !(aperture - 1),
                aperture - bytes.len(),
                bytes.len(),
                0,
            ));
        }
        // Per rcheevos consoleinfo.c, SMS/GG/PBC Cartridge RAM sits at virtual
        // real address $010000 while MD/32X Cartridge RAM sits at $000000 (U-0082).
        let save_start = match session {
            Session::Sms(_) => SMS_SAVE_RAM_START,
            Session::Md(session) if session.is_pbc() => SMS_SAVE_RAM_START,
            Session::Md(_)
            | Session::Mars(_)
            | Session::Ngcd(_)
            | Session::NeoGeo(_)
            | Session::Nes(_)
            | Session::Pcfx(_) => 0,
        };
        let batteries = [
            (c"SRAM", Some(&self.save), save_start, 0),
            (
                c"BACKUP",
                self.backup.as_ref(),
                super::neogeo::BACKUP_RAM_START,
                abi::RETRO_MEMDESC_CONST,
            ),
            (c"XBAND_GAME_SRAM", self.xband_game_save.as_ref(), 0, 0),
        ];
        for (addrspace, save, start, extra_flags) in batteries {
            let Some(save) = save.filter(|save| save.len != 0) else {
                continue;
            };
            let len = save.len;
            descriptors.push(abi::MemoryDescriptor {
                flags: abi::RETRO_MEMDESC_SAVE_RAM | extra_flags,
                ptr: save.pointer(),
                offset: 0,
                start,
                // A zero select requires a power-of-two length; otherwise
                // every bit above the rounded size selects.
                select: if len.is_power_of_two() {
                    0
                } else {
                    !(len.next_power_of_two() - 1)
                },
                disconnect: 0,
                len,
                addrspace: addrspace.as_ptr(),
            });
        }
        let mut map = abi::MemoryMap {
            descriptors: descriptors.as_ptr(),
            num_descriptors: c_uint::try_from(descriptors.len()).expect("at most four descriptors"),
        };
        environment.call(abi::RETRO_ENVIRONMENT_SET_MEMORY_MAPS, &mut map);
    }

    /// Take what the host wrote. A page equal to the machine's is skipped,
    /// so an untouched mirror costs a comparison and changes nothing.
    pub fn ngcd_card(&self) -> &[u8; top_core::ngcd::CARD_LEN] {
        self.save.get().try_into().expect("NGCD card mirror")
    }

    pub fn import(&mut self, session: &mut Session) {
        // A refusal leaves the machine as it was; export shows the host
        // the machine's bytes again. A save refused because the machine is
        // inside an unfinished run stays in the mirror for the next import.
        match session {
            Session::Nes(_) | Session::Pcfx(_) => {}
            Session::Ngcd(session) => session.import_libretro_card(self.ngcd_card()),
            Session::NeoGeo(session) => {
                if session.has_card_slot()
                    && let Ok(card) = self.save.get().try_into()
                {
                    session.import_libretro_card(card);
                }
            }
            Session::Mars(session) => {
                if session.save_ram() != self.save.get() {
                    let result = session.import_save(self.save.get());
                    self.save.hold_if_unfinished(&result);
                }
            }
            Session::Md(session) => {
                if let Some(machine) = session.memory_region(MdMemoryRegion::WorkRam) {
                    if session.is_pbc() {
                        for (page, bytes) in self.work.changed_pages(0, machine) {
                            let _ = session.import_ram(MdMemoryRegion::WorkRam, page, bytes);
                        }
                    } else {
                        for (page, bytes) in self.work.changed_pages_swapped(0, machine) {
                            let _ = session.import_ram(MdMemoryRegion::WorkRam, page, &bytes);
                        }
                    }
                }
                if session
                    .memory_region(MdMemoryRegion::SaveRam)
                    .is_some_and(|machine| machine != self.save.get())
                {
                    let result = session.import_save(self.save.get());
                    self.save.hold_if_unfinished(&result);
                }
                if let Some(save) = &mut self.xband_game_save
                    && session
                        .xband_game_save()
                        .is_some_and(|bytes| bytes != save.get())
                {
                    let result = session.import_xband_game_save(save.get());
                    save.hold_if_unfinished(&result);
                }
            }
            Session::Sms(session) => {
                let work_len = session.work_ram().len();
                for (page, bytes) in self.work.changed_pages(0, session.work_ram()) {
                    let _ = session.import_work_page(page, bytes);
                }
                if let Some((_, _, cart)) = session.volatile_cart_ram() {
                    for (page, bytes) in self.work.changed_pages(work_len, cart) {
                        let _ = session.import_cart_page(page, bytes);
                    }
                }
                if let Some(save) = session.battery_ram() {
                    for (page, bytes) in self.save.changed_pages(0, save.bytes) {
                        let _ = session.import_save_page(page, bytes);
                    }
                }
            }
        }
    }

    pub fn export(&mut self, session: &mut Session) {
        match session {
            Session::Pcfx(_) => {}
            Session::Nes(nes) => self.work.set(nes.session.view(0).unwrap_or_default()),
            Session::NeoGeo(session) => {
                if self.work.len != 0 {
                    let _ = self
                        .work
                        .fill_from(|dst| session.read_achievement_memory(0, dst).is_some());
                }
                if session.has_card_slot() && !session.saves_detached() {
                    self.save.set(session.card_bytes());
                }
                if let (Some(backup), Some(bytes)) = (&mut self.backup, session.backup_ram()) {
                    backup.set(bytes);
                }
            }
            Session::Ngcd(session) => {
                // Host writes to NGCD Work RAM are intentionally not imported
                // (export-only mirror). On peek failure the last-known bytes stay.
                if self.work.len != 0
                    && let Some(probe) = session.probe()
                {
                    let _ = self.work.fill_from(|dst| {
                        probe
                            .peek(
                                AddressSpace(NGCD_PROGRAM_SPACE),
                                NGCD_WORK_RAM_START_U64,
                                dst,
                            )
                            .is_ok()
                    });
                }
                self.save.set(if session.card_detached() {
                    session.primary_card()
                } else {
                    session.card()
                });
            }
            Session::Mars(session) => {
                // Host writes to 32X SH-2 SDRAM are intentionally not imported
                // (export-only mirror). On peek failure the last-known bytes stay.
                if let Some(sdram) = &mut self.sdram
                    && let Some(probe) = session.probe()
                {
                    let _ = sdram.fill_from(|dst| {
                        probe
                            .peek(
                                AddressSpace(MARS_SH_MASTER_SPACE),
                                MARS_SDRAM_CACHE_THROUGH,
                                dst,
                            )
                            .is_ok()
                    });
                }
                self.save.set(session.save_ram());
            }
            Session::Md(session) => {
                if let Some(bytes) = session.memory_region(MdMemoryRegion::WorkRam) {
                    if session.is_pbc() {
                        self.work.set(bytes);
                    } else {
                        self.work.set_swapped(bytes);
                    }
                }
                if let Some(bytes) = session.memory_region(MdMemoryRegion::SaveRam) {
                    self.save.set(bytes);
                }
                if let (Some(save), Some(bytes)) =
                    (&mut self.xband_game_save, session.xband_game_save())
                {
                    save.set(bytes);
                }
            }
            Session::Sms(session) => {
                self.work.set_range(0, session.work_ram());
                if let Some((_, _, cart)) = session.volatile_cart_ram() {
                    self.work.set_range(session.work_ram().len(), cart);
                }
                if let Some(save) = session.battery_ram() {
                    self.save.set(save.bytes);
                }
            }
        }
    }

    fn by_id(&self, id: c_uint) -> Option<&Mirror> {
        // Match the full ID to keep the two subsystem batteries independent.
        match id {
            abi::RETRO_MEMORY_SYSTEM_RAM => Some(&self.work),
            abi::RETRO_MEMORY_SAVE_RAM => Some(&self.save),
            super::neogeo::BACKUP_RAM_ID => self.backup.as_ref(),
            super::xband::GAME_SAVE_ID => self.xband_game_save.as_ref(),
            _ => None,
        }
        .filter(|mirror| mirror.len != 0)
    }

    pub fn data(&self, id: c_uint) -> Option<*mut c_void> {
        self.by_id(id).map(Mirror::pointer)
    }

    pub fn size(&self, id: c_uint) -> usize {
        self.by_id(id).map_or(0, |mirror| mirror.len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_swap_is_an_involution_and_handles_odd_tail() {
        let input = [0x12, 0x34, 0x56, 0x78, 0x9a];
        let mut swapped = [0u8; 5];
        copy_word_swapped(&mut swapped, &input);
        assert_eq!(swapped, [0x34, 0x12, 0x78, 0x56, 0x9a]);
        let mut back = [0u8; 5];
        copy_word_swapped(&mut back, &swapped);
        assert_eq!(back, input);
    }

    #[test]
    fn a_save_refused_by_an_unfinished_run_is_offered_again() {
        use top_core::{EditError, StateError};
        let mut save = Mirror::new(&[7, 7]);
        save.hold_if_unfinished::<()>(&Err(EditError::State(StateError::Provisional)));
        save.set(&[0, 0]);
        assert_eq!(save.get(), [7, 7]);
        save.hold_if_unfinished::<()>(&Err(EditError::Rejected(())));
        save.set(&[0, 0]);
        assert_eq!(save.get(), [0, 0]);
    }

    #[test]
    fn mirror_swapped_tracks_only_changed_pages() {
        let mut guest = vec![0u8; PAGE * 2];
        for (i, byte) in guest.iter_mut().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            {
                *byte = (i.wrapping_mul(37).wrapping_add(11)) as u8;
            }
        }
        let mut mirror = Mirror::new_swapped(&guest);
        assert_eq!(mirror.get()[0], guest[1]);
        assert_eq!(mirror.get()[1], guest[0]);
        assert!(mirror.changed_pages_swapped(0, &guest).is_empty());

        let mut modified = guest.clone();
        modified[PAGE + 0x12] ^= 0xff;
        mirror.set_swapped(&modified);
        let changed = mirror.changed_pages_swapped(0, &guest);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].0, 1);
        assert_eq!(changed[0].1[0x12], modified[PAGE + 0x12]);
        assert_eq!(changed[0].1[0x13], guest[PAGE + 0x13]);
    }
}
