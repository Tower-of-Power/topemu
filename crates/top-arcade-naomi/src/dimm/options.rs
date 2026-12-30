// SPDX-License-Identifier: MPL-2.0
//! Alternate DIMM population. The local processor, sparse RAM, bank
//! selectors, mailbox and reset edge follow the parent specification.
//! See the sibling NIC and ATA specifications for option devices.
//! Host access ends at the mailbox. Neither transport confers authority
//! to expose data through G1.

use super::{
    Density, Error,
    bridge::{Bridge, Devices, Local},
    cf::{Ata, Image},
    net::{HORIZON, Nic, OfflinePeer},
};
use alloc::{boxed::Box, sync::Arc};
use sha2::{Digest, Sha256};
use top_sh7750::{Event, Sh7750};
use top_state::StateError;

/// Reviewed flash revisions, per `docs/research/naomi/README.md:376-389`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Firmware {
    V102,
    V203,
    V206,
    V301,
    V303,
    V401,
}

impl Firmware {
    #[must_use]
    pub const fn network_boot(self) -> bool {
        matches!(self, Self::V301 | Self::V303 | Self::V401)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Boot {
    Network,
    CompactFlash,
}

/// The reviewed recipe binds each version to the expected complete flash
/// and option FPGA digests. Nothing is inferred from filenames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OptionProfile {
    pub density: Density,
    pub cpu_mode: u32,
    pub cpu_version: u32,
    pub boot: Boot,
    pub firmware: Firmware,
    pub flash_sha256: [u8; 32],
    pub fpga_sha256: [u8; 32],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MountError {
    MissingFirmware,
    WrongFirmware,
    MissingOptionFirmware,
    WrongOptionFirmware,
    NetworkBootUnsupported,
    MissingPeer,
    MissingCard,
}

/// Private continuation, separate from the GD and machine wire layouts.
#[derive(Clone)]
pub struct OptionCheckpoint {
    profile: OptionProfile,
    cpu: Box<Sh7750>,
    bridge: Bridge,
    now: u64,
    nic: Option<Nic>,
    ata: Option<Ata>,
}

pub struct NetDimm {
    flash: Arc<[u8]>,
    peer: Option<OfflinePeer>,
    card: Option<Image>,
    state: OptionCheckpoint,
}

impl NetDimm {
    /// Attaching a peer explicitly populates and enables the network option.
    /// A CF boot may have an independent NIC or none at all.
    ///
    /// # Errors
    /// Requires matching DIMM flash and option FPGA material, supported
    /// firmware for the selected boot path, and the requested attachments.
    pub fn mount(
        profile: OptionProfile,
        flash: Arc<[u8]>,
        fpga: &[u8],
        peer: Option<OfflinePeer>,
        card: Option<Image>,
    ) -> Result<Self, MountError> {
        if flash.is_empty() {
            return Err(MountError::MissingFirmware);
        }
        if flash.len() != 1 << 21
            || <[u8; 32]>::from(Sha256::digest(&flash)) != profile.flash_sha256
        {
            return Err(MountError::WrongFirmware);
        }
        if fpga.is_empty() {
            return Err(MountError::MissingOptionFirmware);
        }
        if <[u8; 32]>::from(Sha256::digest(fpga)) != profile.fpga_sha256
            || (card.is_some() || profile.boot == Boot::CompactFlash)
                && profile.firmware != Firmware::V401
        {
            return Err(MountError::WrongOptionFirmware);
        }
        match profile.boot {
            Boot::Network if !profile.firmware.network_boot() => {
                return Err(MountError::NetworkBootUnsupported);
            }
            Boot::Network if peer.is_none() => return Err(MountError::MissingPeer),
            Boot::CompactFlash if card.is_none() => return Err(MountError::MissingCard),
            _ => {}
        }
        let state = OptionCheckpoint {
            profile,
            cpu: Box::new(Sh7750::power_on(profile.cpu_mode, profile.cpu_version)),
            bridge: Bridge::new(profile.density),
            now: 0,
            nic: peer.as_ref().map(Nic::new),
            ata: card.as_ref().map(Ata::new),
        };
        Ok(Self {
            flash,
            peer,
            card,
            state,
        })
    }

    #[must_use]
    pub fn nic(&self) -> Option<&Nic> {
        self.state.nic.as_ref()
    }

    #[must_use]
    pub fn cpu(&self) -> &Sh7750 {
        &self.state.cpu
    }

    #[must_use]
    pub const fn media_ticks(&self) -> u64 {
        self.state.now
    }

    #[must_use]
    pub fn next_media_edge(&self) -> Option<u64> {
        self.nic()?.next(self.peer.as_ref()?, self.state.now)
    }

    /// Consume wire and TX edges strictly before the new cut, in Arcade ticks.
    /// # Errors
    /// Rejects overflow before consuming input.
    pub fn advance_media(&mut self, ticks: u64) -> Result<(), Error> {
        let state = &mut self.state;
        let end = state
            .now
            .checked_add(ticks)
            .filter(|end| *end <= HORIZON)
            .ok_or(Error::TickOverflow)?;
        if let (Some(nic), Some(peer)) = (&mut state.nic, &self.peer) {
            nic.advance(peer, &mut state.bridge.ram, state.now, end);
        }
        state.now = end;
        Ok(())
    }

    fn local(&mut self) -> (&mut Sh7750, Local<'_>) {
        let state = &mut self.state;
        (
            &mut state.cpu,
            Local {
                bridge: &mut state.bridge,
                devices: Devices::Options {
                    nic: state.nic.as_mut(),
                    card: self.card.as_ref().zip(state.ata.as_mut()),
                },
                firmware: &self.flash,
                fault: None,
            },
        )
    }

    fn lines(&mut self) {
        let ata = self.state.ata.as_ref().is_some_and(Ata::interrupt);
        let mailbox = self.state.bridge.mailbox[4];
        let pins = 0x03 | (u32::from(!ata) << 2) | (u32::from(mailbox & 0x01) << 3);
        self.state.cpu.on_chip.intc.set_irl(pins);
    }

    /// # Errors
    /// Rejects invalid widths, absent ports and unsupported programming.
    pub fn local_access(
        &mut self,
        address: u32,
        width: usize,
        write: Option<u32>,
    ) -> Result<u32, Error> {
        let result = self.local().1.access(address, width, write);
        self.lines();
        result
    }

    /// # Errors
    /// Returns the first bus error after the local SH-4 part executes.
    pub fn local_part(&mut self) -> Result<Option<Event>, Error> {
        let (cpu, mut bus) = self.local();
        let result = bus.part(cpu);
        self.lines();
        result
    }

    pub fn local_clocks(&mut self, core: u32, bus: u32, peripheral: u32, crystal: u32) {
        let (cpu, mut local) = self.local();
        local.clocks(cpu, core, bus, peripheral, crystal);
        self.lines();
    }

    /// Host word strobe at a G1 mailbox offset relative to 005f7000.
    /// # Errors
    /// Rejects non-mailbox and upper-lane accesses.
    pub fn mailbox(&mut self, offset: u16, write: Option<u16>) -> Result<u16, Error> {
        if !(0x3c..=0x4c).contains(&offset) || offset % 4 != 0 {
            return Err(Error::InvalidPort);
        }
        let slot = &mut self.state.bridge.mailbox[usize::from((offset - 0x3c) / 4)];
        if let Some(value) = write {
            *slot = value;
        }
        let result = *slot;
        self.lines();
        Ok(result)
    }

    #[must_use]
    pub const fn host_irq(&self) -> bool {
        self.state.bridge.mailbox[4] & 0x0100 == 0
    }

    #[must_use]
    pub const fn host_reset_pending(&self) -> bool {
        self.state.bridge.reset
    }

    /// A warm host reset consumes only the request edge. The separately
    /// powered media CPU, DMA cursors, card and peer continue in place.
    pub fn host_reset(&mut self) {
        self.state.bridge.reset = false;
    }

    #[must_use]
    pub fn save_state(&self) -> OptionCheckpoint {
        self.state.clone()
    }

    /// # Errors
    /// Rejects any population, media, script or continuation mismatch
    /// before replacing CPU, memory or either option.
    pub fn load_state(&mut self, cut: &OptionCheckpoint) -> Result<(), StateError> {
        let network = match (&cut.nic, &self.peer) {
            (Some(nic), Some(peer)) => nic.valid(peer, cut.now),
            (None, None) => true,
            _ => false,
        };
        let storage = match (&cut.ata, &self.card) {
            (Some(ata), Some(image)) => ata.valid(image),
            (None, None) => true,
            _ => false,
        };
        if cut.now > HORIZON
            || !network
            || !storage
            || cut.profile != self.state.profile
            || !cut.cpu.is_valid()
            || !cut.bridge.valid(cut.profile.density)
        {
            return Err(StateError::InvalidScalar);
        }
        self.state.clone_from(cut);
        self.lines();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
