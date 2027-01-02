// SPDX-License-Identifier: MPL-2.0
//! What sits on the cartridge edge of the console: a cartridge or the Power
//! Base Converter, and the parts that today belong to a cartridge but are
//! still stored beside it (the SVP, and the two emulator-only boards of the
//! 32X slot). A cycle that also needs the console or the staged output is
//! written on [`super::Chips`].
use top_bus::{CycleKind, CycleReq, Device as _, Size};
use top_cart::Driven;
use top_svp::Svp;
use top_time::Time;
use top_vdp::HackId;

use super::DMA;
use crate::Resource;
use crate::md::{
    decode::{Route, RouteExt, Target},
    machine::ShCartOpen,
    pbc::Media,
    scheduler::{DeviceEdges, Devices, LocalDecode},
};

pub(in crate::md) struct SlotContents {
    pub cart: Media,
    pub(in crate::md) pro: Option<alloc::boxed::Box<crate::x32::pro::Cart>>,
    pub(in crate::md) pcb_ram_cart: Option<alloc::boxed::Box<crate::x32cd::ram_cart::PcbRamCart>>,
    pub svp: Option<Svp<'static>>,
    pub(in crate::md) cart_hack_firing: Option<HackId>,
}

impl SlotContents {
    pub(super) fn new(cart: Media, svp: Option<Svp<'static>>) -> Self {
        // `reset` relies on it: the converter has no cartridge chip to reset.
        debug_assert!(svp.is_none() || cart.native().is_some());
        Self {
            cart,
            pro: None,
            pcb_ram_cart: None,
            svp,
            cart_hack_firing: None,
        }
    }

    /// The Power Base Converter is on the edge instead of a cartridge.
    #[inline]
    pub(super) fn has_converter(&self) -> bool {
        self.cart.native().is_none()
    }

    /// The next edge at which the cartridge changes an output by itself.
    #[inline]
    pub(super) fn next_output_change(&self) -> u64 {
        self.cart
            .native()
            .map_or(u64::MAX, |cart| cart.next_output_change().edge)
    }

    /// The next clock edge of the SVP, if the cartridge carries one.
    #[inline]
    pub(super) fn svp_edge(&self) -> u64 {
        self.svp
            .as_ref()
            .map_or(u64::MAX, |svp| svp.next_edge().edge)
    }

    /// The front-panel reset reaches every board on the edge except the
    /// converter, whose reset is a console input.
    pub(super) fn reset(&mut self) {
        if let Some(cart) = self.pro.as_deref_mut() {
            cart.reset();
        }
        if let Some(cart) = self.pcb_ram_cart.as_mut() {
            cart.pages = crate::x32cd::ram_cart::PcbRamCart::RESET_PAGES;
        }
        if let Some(cart) = self.cart.native_mut() {
            cart.reset();
        }
        if let Some(svp) = &mut self.svp {
            svp.reset();
        }
    }

    pub(in crate::md) fn play_rom(&self) -> Option<(alloc::sync::Arc<[u8]>, u32)> {
        Some(self.cart.native()?.shared_rom())
    }

    pub(in crate::md) fn local_decode(&self, strict: bool) -> LocalDecode {
        let Some(cart) = self.cart.native() else {
            return LocalDecode::default();
        };
        // This descriptor is cached across latch writes. Certify the stable
        // ROM on either side of the overlay; linear_rom itself can also
        // certify the closed overlay dynamically at each bus effect.
        let device = if cart.rom_patched() {
            // The kernel samples raw backing. Route cartridge beats, including
            // translated expansion apertures, through the patch-aware sampler.
            0..u32::MAX
        } else if cart.board().megasd.is_some() {
            0x03_f7f6..0x04_0000
        } else {
            cart.device_window()
        };
        // The 32X uses the cartridge bounds even when native local decode
        // is disabled. Only Play's native kernel may use the SVP window.
        // Both chips take the same normalized image. Decline if the
        // cartridge backing acquired padding that the SVP does not drive.
        let svp_rom = self.svp.as_ref().is_some_and(|svp| {
            !strict
                && !cart.rom_patched()
                && svp
                    .host_rom(0)
                    .is_some_and(|bytes| bytes.len() == cart.shared_rom().0.len())
        });
        LocalDecode {
            aperture: None,
            enabled: self.svp.is_none(),
            svp_rom,
            rom_before: device.start,
            rom_after: device.end,
            rom_end: 0x40_0000,
        }
    }

    /// Decodes a CPU cycle the board left to the cartridge edge.
    pub(in crate::md) fn route(&self, mut route: Route, req: &CycleReq) -> Route {
        if route.uses(Resource::Main)
            && let Some(cart) = self.cart.native()
        {
            let local = CycleReq {
                addr: route.address,
                ..*req
            };
            if route.target != Target::TmssRom
                && self
                    .svp
                    .as_ref()
                    .is_some_and(|svp| svp.host_peek(&local).acknowledged)
            {
                route.target = Target::Svp;
            } else if matches!(route.target, Target::Float)
                && ((route.address <= 0x7f_ffff)
                    || (0xa1_3000..=0xa1_30ff).contains(&route.address))
                || route.target == Target::Open && cart.acknowledges(route.address)
            {
                route.target = Target::Cartridge;
            }
        }
        route
    }

    pub(in crate::md) fn linear_rom(&self, route: Route) -> Option<top_cart::LinearRom<'_>> {
        let cart = self.cart.native()?;
        if route.target == Target::Svp {
            // The chip drives its own image without the cartridge mirror
            // mask. A patch needs the same overlay as sample_svp.
            let bytes = self.svp.as_ref()?.host_rom(route.address)?;
            return (!cart.rom_patched()).then(|| top_cart::LinearRom::new(bytes, u32::MAX));
        }
        cart.linear_rom(route.address)
    }

    /// The word a DMA beat at `address` samples, when the storage there is
    /// fixed while the DMA has the bus: work RAM or linear cartridge ROM.
    pub(super) fn dma_word(&self, edges: &DeviceEdges<'_, 3>, address: u32) -> Option<u16> {
        let req = CycleReq {
            master: DMA,
            kind: CycleKind::Read,
            size: Size::Word,
            addr: address,
            ..CycleReq::default()
        };
        let route = <super::Chips as Devices<3>>::extra_route(edges.route(&req), &req);
        match route.target {
            Target::WorkRam => Some(edges.work_word(route.address)),
            Target::Cartridge => {
                let word = self.linear_rom(route)?.read(&CycleReq {
                    addr: route.address,
                    ..req
                });
                (word.mask == 0xffff).then_some(word.data)
            }
            _ => None,
        }
    }

    pub(in crate::md) fn selects_save(&self, address: u32, req: &CycleReq) -> bool {
        self.cart.native().is_some_and(|cart| {
            cart.selects_save(&CycleReq {
                addr: address,
                ..*req
            })
        })
    }

    pub(in crate::md) fn inline_cart(&self, route: Route, req: &CycleReq) -> bool {
        use top_cart::Mapper;
        if req.kind.is_write() || route.address >= 0x80_0000 {
            return false;
        }
        let Some(cart) = self.cart.native() else {
            return false;
        };
        match cart.board().mapper {
            Mapper::PapriumReplacement { .. } => false,
            Mapper::PierSolar { .. } => req.size != Size::Byte,
            _ => true,
        }
    }

    /// A read of the cartridge at `at`. A DMA beat goes to the SVP first,
    /// which holds the word of the beat before it.
    pub(super) fn sample_cartridge(&mut self, req: &CycleReq, at: u64) -> Option<(u16, u16)> {
        if req.master == DMA
            && let Some(svp) = &mut self.svp
        {
            let sample = svp_cheat(self.cart.native(), req, svp.dma_source(req));
            if sample.acknowledged {
                return Some((sample.data, sample.mask));
            }
        }
        let Driven { data, mask } = self.cart.native()?.read_driven(req, Time::md(at));
        let shift = if req.size == Size::Byte && req.addr & 1 == 0 {
            8
        } else {
            0
        };
        Some((data << shift, mask << shift))
    }

    /// A read the SVP answers.
    pub(super) fn sample_svp(&self, req: &CycleReq) -> Option<(u16, u16)> {
        let sample = svp_cheat(self.cart.native(), req, self.svp.as_ref()?.host_peek(req));
        let pack = |value| {
            if req.size == Size::Byte && req.addr & 1 == 0 {
                value << 8
            } else {
                value
            }
        };
        Some((pack(sample.data), pack(sample.mask)))
    }

    /// A read by an SH-2 through the 32X, at a cartridge offset.
    ///
    /// # Errors
    /// Says why nothing drives the bus.
    pub(in crate::md) fn read_sh_cart(
        &self,
        req: &CycleReq,
        offset: u32,
        at: u64,
    ) -> Result<u32, ShCartOpen> {
        if let Some(cart) = self.pcb_ram_cart.as_deref() {
            return if req.kind.is_write() {
                Err(ShCartOpen::Undriven)
            } else {
                Ok(cart.read(offset, req.size))
            };
        }
        let cart = self.cart.native().ok_or(ShCartOpen::Undriven)?;
        if matches!(req.kind, CycleKind::Read | CycleKind::Fetch)
            && let Some(bytes) = cart.rom_run(offset, req.size as u32)
        {
            return Ok(bytes.iter().fold(0, |v, &b| (v << 8) | u32::from(b)));
        }
        let mut data = 0;
        let beats = if req.size == Size::Long { 2 } else { 1 };
        for beat in 0..beats {
            let local = CycleReq {
                addr: offset + 2 * beat,
                size: if req.size == Size::Long {
                    Size::Word
                } else {
                    req.size
                },
                ..*req
            };
            // The MD owns save devices. Direct SH access is unresolved (U-0262).
            if cart.selects_save(&local) {
                return Err(ShCartOpen::SaveLane);
            }
            if req.kind.is_write() {
                continue;
            }
            let word = cart.read_driven(&local, Time::md(at));
            if word.mask == 0 {
                return Err(ShCartOpen::Undriven);
            }
            data = (data << 16) | u32::from(word.data);
        }
        if req.kind.is_write() {
            Err(ShCartOpen::Undriven)
        } else {
            Ok(data)
        }
    }
}

/// Game Genie substitution for a read the SVP drives on the cartridge
/// edge. The patch device sits between the console and the cartridge,
/// so it sees only the edge: a 68000 read or a VDP DMA source beat in
/// the SVP ROM window (`0x000000..=0x1FFFFF`). It matches the bus
/// address of the beat and replaces whatever the SVP drove there,
/// including the word its one-word DMA latch releases on that beat.
/// The SSP1601's own ROM port (program fetch, PMC reads) is internal
/// to the cartridge and stays unpatched. See `top_cheats` quirk 4.
fn svp_cheat(
    cart: Option<&top_cart::Cartridge>,
    req: &CycleReq,
    sample: top_svp::HostResponse,
) -> top_svp::HostResponse {
    if !sample.acknowledged || sample.mask == 0 {
        return sample;
    }
    let Some(word) = svp_patch(cart, req) else {
        return sample;
    };
    let data = if req.size == Size::Byte {
        u16::from(word.to_be_bytes()[(req.addr & 1) as usize])
    } else {
        word
    };
    top_svp::HostResponse { data, ..sample }
}

pub(super) fn svp_patch(cart: Option<&top_cart::Cartridge>, req: &CycleReq) -> Option<u16> {
    let patches = cart?.cheats();
    if patches.rom_is_empty() || req.kind.is_write() || req.addr > 0x1f_ffff {
        return None;
    }
    patches.rom_word(req.addr & !1)
}
