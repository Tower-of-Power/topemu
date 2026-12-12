// SPDX-License-Identifier: MPL-2.0
//! Host mirrors of the named regions (frontend plan 3.1, 3.1.2).
//!
//! A libretro host writes through the pointers `retro_get_memory_data` and
//! `SET_MEMORY_MAPS` hand out, at any time between calls. Those pointers
//! never point into a `MemBlock` (ADR-0003 §2.5): they point at a mirror
//! the adapter owns. The mirror is imported at the entry of `retro_run`,
//! `retro_serialize` and `retro_reset`, one page at a time and only for a
//! page that differs, and exported at their exit and at the exit of a
//! successful `retro_unserialize`.

use std::{
    ffi::{c_uint, c_void},
    ptr::{self, NonNull},
    slice,
};

use top_core::{MdMemoryRegion, PAGE};
use top_libretro_abi as abi;

use super::{Environment, Session};

/// Where the 68000 sees its work RAM: offset 0 of `WorkRam` is the byte at
/// `$FF0000` (F2, frontend plan 8.1 Q35).
const WORK_RAM_START: usize = 0xff_0000;

/// One heap buffer a host may write through a raw pointer. It is never
/// reallocated, and Rust never holds a reference to it across a call
/// boundary, so the host's writes alias nothing.
struct Mirror {
    bytes: NonNull<u8>,
    len: usize,
}

// SAFETY: the buffer is owned and freed by this value alone. The ABI
// serialises every call into the image, and the core's mutex guards it.
unsafe impl Send for Mirror {}

impl Mirror {
    fn new(initial: &[u8]) -> Self {
        let boxed: Box<[u8]> = initial.into();
        let len = boxed.len();
        let bytes = NonNull::new(Box::into_raw(boxed).cast::<u8>()).expect("a box is not null");
        Self { bytes, len }
    }

    fn get(&self) -> &[u8] {
        // SAFETY: the allocation is live and initialised. The host writes
        // only between calls into the core, never while this borrow lives.
        unsafe { slice::from_raw_parts(self.bytes.as_ptr(), self.len) }
    }

    fn set(&mut self, bytes: &[u8]) {
        self.set_range(0, bytes);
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
    save: Mirror,
    xband_game_save: Option<Mirror>,
}

impl Mirrors {
    pub fn new(session: &Session) -> Self {
        match session {
            Session::Ngcd(session) => Self {
                work: Mirror::new(&[]),
                save: Mirror::new(session.card()),
                xband_game_save: None,
            },
            Session::Mars(session) => Self {
                work: Mirror::new(&[]),
                save: Mirror::new(session.save_ram()),
                xband_game_save: None,
            },
            Session::Md(session) => Self {
                xband_game_save: session.xband_game_save().map(Mirror::new),
                work: Mirror::new(
                    session
                        .memory_region(MdMemoryRegion::WorkRam)
                        .unwrap_or_default(),
                ),
                save: Mirror::new(
                    session
                        .memory_region(MdMemoryRegion::SaveRam)
                        .unwrap_or_default(),
                ),
            },
            Session::Sms(session) => {
                let wram = session.work_ram();
                let cart = session
                    .volatile_cart_ram()
                    .map_or(&[][..], |(_, _, bytes)| bytes);
                Self {
                    work: Mirror::new(&[wram, cart].concat()),
                    save: Mirror::new(session.battery_ram().map_or(&[][..], |save| save.bytes)),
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
    pub fn publish(&self, environment: Environment, session: &Session) {
        let mut descriptors = Vec::new();
        let cart_ram = match session {
            Session::Sms(session) => session.volatile_cart_ram(),
            Session::Md(_) | Session::Mars(_) | Session::Ngcd(_) => None,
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
                Session::Md(session) if !session.is_pbc() => work_desc(
                    0,
                    WORK_RAM_START,
                    0,
                    0,
                    work_len,
                    abi::RETRO_MEMDESC_BIGENDIAN,
                ),
                // The physical WRAM repeats across $C000–FFFF.
                Session::Ngcd(_) => unreachable!("NGCD only publishes card RAM"),
                Session::Md(_) | Session::Mars(_) | Session::Sms(_) => {
                    work_desc(0, 0xc000, 0xc000, 0x4000 - work_len, work_len, 0)
                }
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
        let batteries = [
            (c"SRAM", Some(&self.save)),
            (c"XBAND_GAME_SRAM", self.xband_game_save.as_ref()),
        ];
        for (addrspace, save) in batteries {
            let Some(save) = save.filter(|save| save.len != 0) else {
                continue;
            };
            let len = save.len;
            descriptors.push(abi::MemoryDescriptor {
                flags: abi::RETRO_MEMDESC_SAVE_RAM,
                ptr: save.pointer(),
                offset: 0,
                start: 0,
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

    pub fn import(&self, session: &mut Session) {
        // A refusal leaves the machine as it was; export shows the host
        // the machine's bytes again.
        match session {
            Session::Ngcd(session) => session.import_libretro_card(self.ngcd_card()),
            Session::Mars(session) => {
                if session.save_ram() != self.save.get() {
                    let _ = session.import_save(self.save.get());
                }
            }
            Session::Md(session) => {
                if let Some(machine) = session.memory_region(MdMemoryRegion::WorkRam) {
                    for (page, bytes) in self.work.changed_pages(0, machine) {
                        let _ = session.import_ram(MdMemoryRegion::WorkRam, page, bytes);
                    }
                }
                if session
                    .memory_region(MdMemoryRegion::SaveRam)
                    .is_some_and(|machine| machine != self.save.get())
                {
                    let _ = session.import_save(self.save.get());
                }
                if let Some(save) = &self.xband_game_save
                    && session
                        .xband_game_save()
                        .is_some_and(|bytes| bytes != save.get())
                {
                    let _ = session.import_xband_game_save(save.get());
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

    pub fn export(&mut self, session: &Session) {
        match session {
            Session::Ngcd(session) => self.save.set(if session.card_detached() {
                session.primary_card()
            } else {
                session.card()
            }),
            Session::Mars(session) => self.save.set(session.save_ram()),
            Session::Md(session) => {
                if let Some(bytes) = session.memory_region(MdMemoryRegion::WorkRam) {
                    self.work.set(bytes);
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
