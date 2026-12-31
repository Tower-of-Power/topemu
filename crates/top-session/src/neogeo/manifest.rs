// SPDX-License-Identifier: MPL-2.0
//! What a movie needs to know of a Neo Geo cartridge session (ADR-0042 §2.4):
//! the start of the machine, to write it down and to repeat it, and the gate
//! for the input of a movie under [`IntegrityClaim::Verify`].

use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    System,
    neogeo::{
        BootError, CabinetBoot, CardBoot, CartRamBoot, Cartridge, Firmware, NeoGeo, Wiring,
        prelude::*,
    },
};
use top_host_api::{DebugError, EventError, HostEvent, HostEventKind};

use super::{NeoGeoFirmwareClass, NeoGeoSession, ResolvedNeoGeoSettings};
use crate::{
    IntegrityClaim,
    neogeo_saves::RtcSeed,
    verify::{VerifyGate, VerifyHold, check_fed, check_vacant, port_error},
};

/// The revision of where a field of this session ends: at each multiple of the
/// field length on the board's grid.
pub const NEOGEO_FIELD_CUT: u8 = 1;

/// The battery RAM, the switches and the card that a machine started with. An
/// image of zeros is left out, because a start without an image gives the same
/// machine.
#[derive(Clone, Debug, Default)]
pub struct NeoGeoPowerOn {
    /// The default on an AES, which has no cabinet.
    pub cabinet: CabinetBoot,
    pub card: CardBoot,
    /// One row for each slot of the board.
    pub cart_rams: Vec<CartRamBoot>,
}

impl NeoGeoPowerOn {
    /// Read the start out of a machine that has not run. `None` for one that
    /// has: its memory is no longer what it started with.
    pub(super) fn of(system: &System<NeoGeo>) -> Option<Self> {
        if system.cut().edge != 0 {
            return None;
        }
        let image = |bytes: &[u8]| -> Option<Box<[u8]>> {
            bytes.iter().any(|&byte| byte != 0).then(|| bytes.into())
        };
        let cabinet = system
            .neogeo_cabinet_seal()
            .map_or_else(CabinetBoot::default, |seal| CabinetBoot {
                fit: seal.fit,
                dips: seal.dips,
                rtc: seal.rtc,
                backup: system.neogeo_backup().and_then(image),
            });
        let card = system.neogeo_card();
        Some(Self {
            cabinet,
            card: CardBoot {
                inserted: card.inserted(),
                write_protected: card.write_protected(),
                image: image(system.neogeo_card_bytes()),
            },
            cart_rams: (0..usize::from(system.neogeo_slot_count()))
                .map(|slot| CartRamBoot {
                    image: system.neogeo_cart_ram_at(slot).and_then(image),
                })
                .collect(),
        })
    }
}

/// A cartridge in its slot, with the SHA-256 of P, S, M1, VA, VB and C.
#[derive(Clone, Copy, Debug)]
pub struct NeoGeoSlotMedia<'a> {
    pub slot: u8,
    pub cartridge: &'a Cartridge,
    pub digests: [[u8; 32]; 6],
}

/// Everything that decides how this session started.
#[derive(Clone, Debug)]
pub struct NeoGeoManifestData<'a> {
    pub wiring: Wiring,
    /// Whether the panel is that of the shared arcade controls.
    pub jamma: bool,
    pub firmware: &'a Firmware,
    /// SHA-256 of the BIOS, SM1, SFIX and L0. Zero for one that is absent.
    pub firmware_digests: [[u8; 32]; 4],
    pub media: Vec<NeoGeoSlotMedia<'a>>,
    pub start: &'a NeoGeoPowerOn,
    /// Where the calendar of `start` came from, if the host said so.
    pub rtc_seed: Option<&'a RtcSeed>,
    pub settings: &'a ResolvedNeoGeoSettings,
    pub patched: bool,
}

impl NeoGeoFirmwareClass {
    /// The class that [`Self::as_str`] names `text`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::Stock,
            Self::Universe,
            Self::DiagnosticOverride,
            Self::Unqualified,
        ]
        .into_iter()
        .find(|class| class.as_str() == text)
    }
}

impl NeoGeoSession {
    /// Start the machine that a manifest describes. It has no store: what the
    /// guest writes to its batteries stays in the session.
    ///
    /// # Errors
    /// As [`System::neogeo_boot_wired`].
    pub fn boot_wired(
        wiring: Wiring,
        firmware: Firmware,
        cartridges: Vec<Option<Cartridge>>,
        start: &NeoGeoPowerOn,
        rtc_seed: Option<RtcSeed>,
        settings: ResolvedNeoGeoSettings,
    ) -> Result<Self, BootError> {
        let system = System::neogeo_boot_wired(
            wiring,
            firmware,
            cartridges,
            &start.cabinet,
            &start.card,
            &start.cart_rams,
            NonZeroU64::MIN,
        )?;
        Ok(Self::build(system, None, None, rtc_seed, settings))
    }

    /// How this session started. `None` if it was made around a machine that
    /// had run already.
    #[must_use]
    pub fn manifest_data(&self) -> Option<NeoGeoManifestData<'_>> {
        let start = self.power_on.as_deref()?;
        let system = &self.system;
        let media = (0..system.neogeo_slot_count())
            .filter_map(|slot| {
                let index = usize::from(slot);
                Some(NeoGeoSlotMedia {
                    slot,
                    cartridge: system.neogeo_cartridge_at(index)?,
                    digests: system.neogeo_region_digests_at(index)?,
                })
            })
            .collect();
        Some(NeoGeoManifestData {
            wiring: system.neogeo_wiring(),
            jamma: self.jamma,
            firmware: system.neogeo_firmware(),
            firmware_digests: self.identity.firmware_digests,
            media,
            start,
            rtc_seed: self.identity.rtc_seed.as_ref(),
            settings: &self.settings,
            patched: self.patched_rom,
        })
    }
}

impl VerifyGate for NeoGeoSession {
    fn enter_verify(&mut self) -> Result<VerifyHold, DebugError> {
        check_vacant(self.active_integrity_claim())?;
        self.enter_integrity_claim(IntegrityClaim::Verify)?;
        Ok(VerifyHold::mint())
    }

    fn feed_verified(&mut self, _: &VerifyHold, event: HostEvent) -> Result<(), EventError> {
        check_fed(self.active_integrity_claim())?;
        match event.kind {
            HostEventKind::PortDevice { port, device } => {
                self.plug(port, device).map_err(port_error)
            }
            _ => self.accept_event(event, true),
        }
    }

    fn leave_verify(&mut self, _: VerifyHold) {
        self.leave_integrity_claim();
    }

    fn holds_verify(&self) -> bool {
        self.active_integrity_claim() == Some(IntegrityClaim::Verify)
    }
}
