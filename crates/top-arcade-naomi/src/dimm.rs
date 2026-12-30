// SPDX-License-Identifier: MPL-2.0
//! # Sega 315-6154 and 315-6322 GD-ROM DIMM board
//!
//! # Used in
//! NAOMI and NAOMI 2, GD option board with FLEX PCI IDE and PIC16C622A.
//!
//! # Overview
//! A second SH7750 (provisional 200 MHz) runs its own flash program.
//! The caller grants CPU parts separately from the media clock. IDE drives
//! local IRL2. The shared word mailbox drives local IRL3 and Holly external
//! source 3. Only the daughterboard owns the drive. The host sees SDRAM
//! through the existing G1 word ports and timed burst engine \[1]\[2].
//!
//! # Register / port map
//! ```text
//! Host 005f7000 +00..14    G1 PIO/DMA address, data and count (cart)
//! Host offset / PCI offset (low word in each four-byte slot)
//!  3c / 14  pending:15, command:14..9, address:7..0 (high byte)
//!  40 / 18  address low word       44,48 / 1c,20  parameters
//!  4c / 24  /IRL3:0, /EXT3:8      -- / 28  host reset:0, mode load:1
//!  -- / 2c  SDRAM configuration
//! Local 00000000 flash (2 MiB), 0c000000 RAM (16 MiB), 10000000 RAM (4 MiB)
//!       04000010,14 four page bytes each, 1c config select bits 0,1
//!       14000000..1bffffff eight 16 MiB windows
//! PCI   10000000 game SDRAM (256/512 MiB), 70000000 local, 78000000 bridge
//! Config 1000 FLEX, +10/+14/+18 command/control/bus-master I/O bases
//! PCI I/O c0000000 + 01c0 ATA task file (stride 4), 03b0 +18 alt status
//!                  + cc00 BM command (start:0, input:3), +2 status
//!                    (active:0, error:1, IRQ:2), +4 PRD table pointer
//! ```
//!
//! # Behaviour and quirks
//! 1. Both sides can replace either active-low level. For a tied grant
//!    apply host then DIMM in instance order, sampling after both writes
//!    (comparison policy, U-5850). Reset is a rising edge. A host reset
//!    clears G1 progress alone. Cold load drops volatile pages \[1]\[2].
//! 2. A zero page in a configuration-enabled group selects PCI config.
//!    Else the page supplies address bits 31..24. Bit 31 aliases below
//!    c0000000. Decode fitted RAM before allocating any page \[3].
//! 3. The provisional FLEX profile uses standard bus-master IDE PRDs
//!    (little endian address, 16-bit count with zero meaning 64 KiB,
//!    end bit 31). Each grant consumes up to 32 bytes, then publishes
//!    to SDRAM on a separate local bus edge. Drive packet semantics and
//!    nanosecond waits use the shared SPI comparison model \[4]\[5].
//! 4. Only a supplied device can authorise a beat. Host reads require a
//!    completed chain and authorised bytes. Local RAM writes confer no
//!    authority. Aborted chains revoke visibility until a fresh packet.
//!    This conservative fixture policy awaits hardware verification \[1]\[2].
//!
//! # Known unknowns
//! - U-5850 simultaneous status line ownership.
//! - U-5851 CPU, PCI and SDRAM grant timing and mode programming.
//! - U-5852 arcade packet differences and FLEX transfer pacing.
//! - U-5853 image retention and validity across resets.
//!
//! # References
//! - \[1] `docs/research/naomi/README.md:230-265,306-375`, `plan.md:165-178,258-274,414-426`.
//! - \[2] MAME contributors, `163c0f30944484b8689670514e2d4e06ffbf1f40`,
//!   `src/mame/sega/naomigd.cpp:14-105,380-480,523-564,607-626,675-718,1066-1128`
//!   and `naomi.cpp:9207-9218,10809-10819` (single-source).
//! - \[3] Same revision, `src/mame/sega/315-6154.cpp:19-38,126-162,198-236` (single-source).
//! - \[4] Programming Interface for Bus Master IDE Controller, rev 1.0, §§2-3
//!   (standard comparison, FLEX-specific behaviour unverified).
//! - \[5] Sega SPI §§3-7 via `crates/top-gdrom/src/lib.rs:47-112`,
//!   `crates/top-sh7750/src/intc.rs:33-40` (official chip behaviour).

mod bridge;
mod ide;
mod media;

pub use ide::Progress;
pub use media::{Candidate, Disk, DiskId, Origin, Pic, PicPart, Profile, Slot, resolve};

use crate::cart::{
    Cartridge, CartridgeImage, CartridgeState, G1Commit, G1DmaRequest, G1Error, REG_PIO_DATA,
};
use alloc::{boxed::Box, sync::Arc};
use bridge::Bridge;
use ide::Ide;
use top_disc::CdMedia;
use top_sh7750::{Event, Sh7750};
use top_state::StateError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Density {
    MiB256,
    MiB512,
}

impl Density {
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::MiB256 => 1 << 28,
            Self::MiB512 => 1 << 29,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    MissingDisk(u16),
    DuplicateRegion(u16),
    WrongDisk(u16),
    WrongParent(u16),
    MissingFirmware,
    WrongFirmware,
    WrongPic,
    MissingMaterial,
    WrongMaterial,
    DeviceFault,
    MediaRead { frame: u32, code: u32 },
    InvalidPort,
    Density,
    Descriptor,
    TransferLength,
    DriveCheck(u8),
    TickOverflow,
    Busy,
    NotReady,
    G1(G1Error),
}

impl From<G1Error> for Error {
    fn from(value: G1Error) -> Self {
        Self::G1(value)
    }
}

/// Only mutable device continuations and immutable identities. Neither
/// the frame provider nor the flash contents are copied into a cut.
#[derive(Clone)]
pub struct Checkpoint<P> {
    profile: Profile,
    fingerprint: Option<[u8; 32]>,
    layout: Option<Arc<top_disc::CdLayout>>,
    cpu: Box<Sh7750>,
    bridge: Bridge,
    ide: Ide,
    pic: P,
    ports: CartridgeState,
}

pub struct Dimm<P> {
    profile: Profile,
    media: CdMedia,
    firmware: Arc<[u8]>,
    cpu: Box<Sh7750>,
    bridge: Bridge,
    ide: Ide,
    pic: P,
    ports: Cartridge,
}

impl<P: Pic> Dimm<P> {
    /// Mount the selected region and power up both local interfaces.
    /// The main SH7750 and Holly belong to the caller.
    ///
    /// # Errors
    /// Requires a complete 2 MiB flash, the selected GD and the reviewed
    /// PIC part and material. A missing attachment cannot signal ready.
    pub fn mount(
        profile: Profile,
        firmware: Arc<[u8]>,
        disk: Option<Disk>,
        mut pic: P,
    ) -> Result<Self, Error> {
        use sha2::{Digest, Sha256};
        if firmware.is_empty() {
            return Err(Error::MissingFirmware);
        }
        if firmware.len() != 1 << 21
            || <[u8; 32]>::from(Sha256::digest(&firmware)) != profile.firmware_sha256
        {
            return Err(Error::WrongFirmware);
        }
        let disk = disk.ok_or(Error::MissingDisk(profile.disk.region))?;
        if disk.id != profile.disk {
            return Err(Error::WrongDisk(profile.disk.region));
        }
        pic.reset();
        profile.qualify(&pic)?;
        Ok(Self {
            profile,
            firmware,
            cpu: Box::new(Sh7750::power_on(profile.cpu_mode, profile.cpu_version)),
            bridge: Bridge::new(profile.density),
            ide: Ide::new(profile, &disk.media),
            media: disk.media,
            pic,
            ports: Cartridge::new(CartridgeImage::unpopulated(0xff)),
        })
    }

    /// Whole-board power cycle with the same attachments.
    pub fn cold_load(&mut self) {
        self.pic.reset();
        self.bridge = Bridge::new(self.profile.density);
        self.ide = Ide::new(self.profile, &self.media);
        *self.cpu = Sh7750::power_on(self.profile.cpu_mode, self.profile.cpu_version);
        self.ports = Cartridge::new(CartridgeImage::unpopulated(0xff));
    }

    /// Apply a host reset. The caller resets the main SH7750 and Holly.
    pub fn host_reset(&mut self) {
        self.ports.reset();
        self.bridge.reset = false;
        self.lines();
    }

    #[must_use]
    pub const fn host_reset_pending(&self) -> bool {
        self.bridge.reset
    }

    #[must_use]
    pub const fn ready(&self) -> bool {
        self.ide.ready
    }

    #[must_use]
    pub const fn progress(&self) -> Progress {
        self.ide.progress
    }

    #[must_use]
    pub fn cpu(&self) -> &Sh7750 {
        &self.cpu
    }

    #[must_use]
    pub const fn g1(&self) -> &CartridgeState {
        self.ports.state()
    }

    fn lines(&mut self) {
        let status = self.bridge.mailbox[4];
        self.ports.set_ext_irq(status & 0x100 == 0);
        let pins = 3 | (u32::from(!self.ide.drive.interrupt()) << 2) | (u32::from(status & 1) << 3);
        self.cpu.on_chip.intc.set_irl(pins);
    }

    /// Elapsed Arcade ticks since cold load, including the time up to a
    /// failed edge if an advance stopped on a provider fault.
    #[must_use]
    pub const fn media_ticks(&self) -> u64 {
        self.ide.elapsed
    }

    /// Ticks to the next mechanical, task-file or bus-master edge.
    #[must_use]
    pub fn next_media_edge(&self) -> Option<u64> {
        self.ide.next()
    }

    /// Advance the media clock by Arcade ticks. An edge exactly at the
    /// cut is left pending. Schedule CPU parts separately between cuts.
    ///
    /// # Errors
    /// A frame fault leaves the failed edge pending. Frame and transfer
    /// faults abort DMA and revoke G1 access until a fresh load succeeds.
    pub fn advance_media(&mut self, ticks: u64) -> Result<(), Error> {
        let result = self.ide.advance(
            ticks,
            &self.media,
            &mut self.bridge,
            &mut self.pic,
            self.profile,
        );
        self.lines();
        result
    }

    /// Pay the local clock domains up to the scheduler's next horizon.
    /// The caller budgets each domain separately from the main processor.
    pub fn local_clocks(&mut self, core: u32, bus: u32, peripheral: u32, crystal: u32) {
        use top_sh7750::cpg::Overflow;
        let mut local = bridge::Local {
            bridge: &mut self.bridge,
            ide: &mut self.ide,
            firmware: &self.firmware,
            fault: None,
        };
        self.cpu.bus_clocks(bus);
        self.cpu.peripheral_clocks(peripheral, &mut local);
        self.cpu.crystal_clocks(crystal);
        if let Some(Overflow::Reset(kind)) = self.cpu.core_clocks(core) {
            self.cpu.reset(kind);
        }
        self.lines();
    }

    /// One local SH7750 part. Interrupts are sampled between instructions.
    /// # Errors
    /// Reports an unmapped access or refused device transaction. This
    /// part has executed and must not be retried.
    pub fn local_part(&mut self) -> Result<Option<Event>, Error> {
        if !self.cpu.cpu.mid_step() && self.cpu.interrupt().is_some() {
            return Ok(None);
        }
        let mut bus = bridge::Local {
            bridge: &mut self.bridge,
            ide: &mut self.ide,
            firmware: &self.firmware,
            fault: None,
        };
        let event = self.cpu.part(&mut bus);
        let fault = bus.fault;
        self.lines();
        fault.map_or(Ok(event), Err)
    }

    /// One aligned physical local bus access, in bytes. Use `None` to read.
    /// # Errors
    /// Rejects invalid widths, unmapped targets and bad DMA programming.
    pub fn local_access(
        &mut self,
        address: u32,
        width: usize,
        write: Option<u32>,
    ) -> Result<u32, Error> {
        let mut bus = bridge::Local {
            bridge: &mut self.bridge,
            ide: &mut self.ide,
            firmware: &self.firmware,
            fault: None,
        };
        let result = bus.access(address, width, write);
        self.lines();
        result
    }

    /// Host word strobe relative to 005f7000. Issue before a tied local
    /// strobe, then sample both interrupt outputs.
    /// # Errors
    /// Rejects upper lanes, unpopulated ports and busy DMA source changes.
    pub fn host_write(&mut self, offset: u16, value: u16) -> Result<(), Error> {
        match offset {
            0x3c..=0x4c if offset % 4 == 0 => {
                self.bridge.mailbox[usize::from((offset - 0x3c) / 4)] = value;
                self.lines();
            }
            0x0c | 0x10 if self.ports.is_dma_busy() => return Err(Error::Busy),
            0..=0x14 if self.ports.write_reg(offset, value) => {}
            _ => return Err(Error::InvalidPort),
        }
        Ok(())
    }

    /// # Errors
    /// Rejects unpopulated ports and unavailable or unfitted game bytes.
    pub fn host_peek(&self, offset: u16) -> Result<u16, Error> {
        match offset {
            0x3c..=0x4c if offset % 4 == 0 => {
                Ok(self.bridge.mailbox[usize::from((offset - 0x3c) / 4)])
            }
            REG_PIO_DATA => {
                let mut bytes = [0; 2];
                self.source(self.ports.effective_pio_offset(), true, &mut bytes)?;
                Ok(u16::from_le_bytes(bytes))
            }
            0..=0x14 => self.ports.peek_reg(offset).ok_or(Error::InvalidPort),
            _ => Err(Error::InvalidPort),
        }
    }

    /// # Errors
    /// Same as [`Self::host_peek`]. Failed reads leave the latch unchanged.
    pub fn host_read(&mut self, offset: u16) -> Result<u16, Error> {
        let value = self.host_peek(offset)?;
        if offset == REG_PIO_DATA {
            self.ports.finish_pio();
        }
        Ok(value)
    }

    fn source(&self, address: u32, advancing: bool, bytes: &mut [u8]) -> Result<(), Error> {
        if !self.ready() {
            return Err(Error::NotReady);
        }
        for (i, byte) in (0u32..).zip(bytes) {
            let at = if advancing { i } else { i % 2 };
            *byte = self.bridge.ram.host(address + at, self.profile.density)?;
        }
        Ok(())
    }

    /// # Errors
    /// Refuses unready media, out-of-range sources or a rejected Holly request.
    pub fn start_dma(&mut self, now: u64, request: G1DmaRequest) -> Result<(), Error> {
        if !self.ready() {
            return Err(Error::NotReady);
        }
        let len = if self.g1().dma_advancing() {
            request.length
        } else {
            request.length.min(2)
        };
        if self
            .ports
            .effective_dma_offset()
            .checked_add(len)
            .is_none_or(|end| end > self.profile.density.bytes())
        {
            return Err(Error::Density);
        }
        self.ports.begin_dma(now, request)?;
        Ok(())
    }

    /// # Errors
    /// Rejects early, short, protected or unauthorised bursts before delivery.
    pub fn commit_dma_unit(&mut self, now: u64, out: &mut [u8]) -> Result<G1Commit, Error> {
        let (length, deadline) = self.ports.prepare_unit(now, out.len())?;
        let mut buffer = [0; crate::cart::G1_UNIT_BYTES];
        let bytes = &mut buffer[..length as usize];
        self.source(
            self.ports.effective_dma_offset(),
            self.g1().dma_advancing(),
            bytes,
        )?;
        out[..bytes.len()].copy_from_slice(bytes);
        Ok(self.ports.finish_unit(length, deadline))
    }

    pub fn clear_dma_irq(&mut self) {
        self.ports.clear_dma_irq();
    }
    pub fn cancel_dma(&mut self) {
        self.ports.cancel_dma();
    }

    #[must_use]
    pub fn save_state(&self) -> Checkpoint<P> {
        Checkpoint {
            profile: self.profile,
            fingerprint: self.media.fingerprint(),
            layout: self.media.layout().cloned(),
            cpu: self.cpu.clone(),
            bridge: self.bridge.clone(),
            ide: self.ide.clone(),
            pic: self.pic.clone(),
            ports: self.ports.save_state(),
        }
    }

    /// # Errors
    /// Rejects a different board, media or device, impossible clocks,
    /// invalid page maps or malformed continuations before installing any state.
    pub fn load_state(&mut self, saved: &Checkpoint<P>) -> Result<(), StateError> {
        saved.ports.validate()?;
        if saved.profile != self.profile
            || saved.fingerprint != self.media.fingerprint()
            || saved.layout.as_ref() != self.media.layout()
            || self.profile.qualify(&saved.pic).is_err()
            || !saved.cpu.is_valid()
            || !saved.bridge.valid(self.profile.density)
            || !saved.ide.valid(&saved.bridge)
            || saved.ports.ext_irq_pending() != (saved.bridge.mailbox[4] & 0x100 == 0)
        {
            return Err(StateError::InvalidScalar);
        }
        let mut drive = self.ide.drive.clone();
        drive.restore(saved.ide.drive.state())?;
        self.ports.load_state(saved.ports)?;
        self.cpu.clone_from(&saved.cpu);
        self.bridge.clone_from(&saved.bridge);
        self.ide.clone_from(&saved.ide);
        self.ide.drive = drive;
        self.pic.clone_from(&saved.pic);
        self.lines();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
