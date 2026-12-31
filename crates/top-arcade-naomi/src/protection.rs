// SPDX-License-Identifier: MPL-2.0
//! NAOMI Actel, 315-5881 and PIC16C621A transaction ports.
//!
//! # Used in
//! Populated M1, M2 and M4 G1 boards.
//!
//! # Overview
//! The local device owns verified material and private processing state.
//! The bus owns source selection, register strobes, staging and delivery.
//! A descriptor alone cannot produce a protected word \[1].
//!
//! # Register / port map
//! G1 +08 reads/writes the selected word. M2 PIO bit 30 selects the
//! device. Offsets 1fff8/a/c write source low/high and stream control,
//! 1fffe reads output, 20000..2ffff writes 64 KiB of work RAM \[2].
//! +78 samples data on a clock rise during select. +7c returns the
//! attached part's externally driven level (fixture pin convention).
//!
//! # Behaviour and quirks
//! 1. M1 DMA bit 29 clear selects processing. PIO remains raw. M4 uses
//!    PIO bit 30 for both paths and reports PIC presence on bit 29 \[3].
//! 2. M4 restarts the device schedule every 16 words from stream start,
//!    independent of address alignment. A fresh address restarts it \[4].
//! 3. M2 source addresses count words. The 0100xxxx source selects
//!    byte-swapped work RAM with a 15-bit word index \[2]. Single-source.
//! 4. A device clock can consume input without delivering output. Host
//!    visibility is separate, in bounded G1 units \[1]. Reset discards
//!    unpublished bytes. Checkpoints share immutable media.
//!
//! # Known unknowns
//! U-5842 and U-5843 cover tails and arbitration. Serial part protocols
//! behind the pins and device internals belong to the supplied models.
//!
//! # References
//! - \[1] `docs/research/naomi/README.md:231-305`, `plan.md:398-412`.
//!
//! MAME contributors, revision `163c0f30944484b8689670514e2d4e06ffbf1f40`.
//! - \[2] `src/mame/sega/naomim2.cpp:140-202`.
//! - \[3] `src/mame/sega/naomibd.cpp:30-58`, `naomim1.cpp:79-98`.
//! - \[4] `src/mame/sega/naomim4.cpp:18-22,122-128,182-210`.

use crate::cart::{
    CART_ID_CLK_BIT, CART_ID_CS_BIT, CART_ID_DATA_BIT, CART_ID_RST_BIT, Cartridge,
    CartridgeDescriptor, CartridgeImage, CartridgeState, DMA_ENDPOINT_BIT, G1_UNIT_BYTES, G1Commit,
    G1DmaRequest, G1Error, G1Poll, M2_MAP_MODE_BIT, MediaProfile, ProtectionDevice,
    ProtectionMaterial, REG_CART_ID_OUT, REG_DMA_ADDR_HI, REG_DMA_ADDR_LO, REG_PIO_ADDR_HI,
    REG_PIO_ADDR_LO, REG_PIO_DATA,
    population::{Board, PopulationError, SerialPart},
};
use alloc::{boxed::Box, sync::Arc, vec};
use top_state::StateError;

pub type MaterialId = [u8; 32];

/// Independent requirements from a reviewed population recipe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Requirements {
    pub descriptor: CartridgeDescriptor,
    pub material_id: Option<MaterialId>,
    pub serial: Option<SerialPart>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Bus(G1Error),
    Population(PopulationError),
    MissingDevice,
    WrongMaterial,
    InvalidPort,
    DeviceFault,
    EndOfStream,
    Pending,
}

impl From<G1Error> for Error {
    fn from(value: G1Error) -> Self {
        Self::Bus(value)
    }
}

/// A schedule starts at a source byte address, except on M2 (word address).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Request {
    M1Dma(u32),
    M2Stream { source: u32, control: u16 },
    M4Pio(u32),
    M4Dma(u32),
}

/// Input is offered again until consumed. Only M1/M2 support variable rates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Beat {
    Consumed,
    Produced(u16),
    Exchanged(u16),
    End,
    Fault,
}

/// Contract for an authorised, locally verified device. Cloning must
/// preserve an independent continuation, including pending output. The
/// model owns material verification, key scheduling and word processing.
/// Implementations must be deterministic and must never return substitute
/// data when the device cannot service a request.
pub trait Device: Clone {
    fn part(&self) -> ProtectionDevice;
    fn verified_material(&self) -> Option<MaterialId>;
    fn valid(&self) -> bool;
    fn reset(&mut self);
    /// Initialise the requested channel. Failure latches a device fault.
    fn begin(&mut self, request: Request) -> bool;
    fn clock(&mut self, input: u16) -> Beat;
}

/// No device fitted, valid only for a plain M2 population.
impl Device for () {
    fn part(&self) -> ProtectionDevice {
        ProtectionDevice::None
    }
    fn verified_material(&self) -> Option<MaterialId> {
        None
    }
    fn valid(&self) -> bool {
        true
    }
    fn reset(&mut self) {}
    fn begin(&mut self, _: Request) -> bool {
        false
    }
    fn clock(&mut self, _: u16) -> Beat {
        Beat::Fault
    }
}

impl Requirements {
    fn qualify(self, board: &Board, device: &impl Device) -> Result<(), Error> {
        let desc = self.descriptor;
        if desc.material == ProtectionMaterial::ReadoutOnly {
            return Err(G1Error::UnsupportedReadoutOnly.into());
        }
        if desc.profile != board.profile() || !board.accepts(desc.expected_device) {
            return Err(G1Error::MismatchedProtectionDevice.into());
        }
        if board.serial() != self.serial {
            return Err(Error::Population(PopulationError::WrongSerial));
        }
        let fitted = desc.expected_device != ProtectionDevice::None;
        if fitted
            && (device.part() == ProtectionDevice::None
                || desc.attached_device == ProtectionDevice::None)
        {
            return Err(Error::MissingDevice);
        }
        if desc.expected_device != desc.attached_device || device.part() != desc.expected_device {
            return Err(G1Error::MismatchedProtectionDevice.into());
        }
        if fitted
            && (desc.material != ProtectionMaterial::VerifiedLocal
                || self.material_id.is_none()
                || device.verified_material().is_none())
        {
            return Err(G1Error::MissingProtectionMaterial.into());
        }
        if (!fitted
            && (self.material_id.is_some() || desc.material != ProtectionMaterial::NotRequired))
            || self.material_id != device.verified_material()
        {
            return Err(Error::WrongMaterial);
        }
        if !device.valid() {
            return Err(Error::DeviceFault);
        }
        board.validate().map_err(Error::Population)
    }
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct Progress {
    pub consumed_words: u64,
    pub delivered_bytes: u64,
    pub staged_bytes: usize,
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct SerialTransfer {
    pub clocks: u32,
    pub shift: u8,
}

#[derive(Clone, Default)]
struct Stream {
    request: Option<Request>,
    failure: Option<Error>,
    progress: Progress,
    buffer: [u8; G1_UNIT_BYTES],
}

#[derive(Clone)]
struct Controller<D> {
    device: D,
    stream: Stream,
    serial: SerialTransfer,
    source: u32,
    control: u16,
    ram: Box<[u8]>,
}

impl<D: Device> Controller<D> {
    fn valid(&self, ports: &CartridgeState, serial: Option<SerialPart>) -> bool {
        let active = serial.is_some()
            && ports.cart_id_out & (CART_ID_CS_BIT | CART_ID_RST_BIT) == CART_ID_CS_BIT;
        if !active && (self.serial != SerialTransfer::default() || !ports.cart_id_in_high) {
            return false;
        }
        let stream = &self.stream;
        let progress = stream.progress;
        let staged = progress.staged_bytes;
        if staged > G1_UNIT_BYTES
            || staged > ports.dma_remaining as usize
            || (staged & 1 != 0 && staged != ports.dma_remaining as usize)
            || (ports.dma_busy && progress.delivered_bytes != u64::from(ports.dma_transferred))
            || !matches!(
                stream.failure,
                None | Some(Error::DeviceFault | Error::EndOfStream)
            )
        {
            return false;
        }
        match stream.request {
            None => stream.failure.is_none(),
            Some(Request::M4Dma(_)) => {
                ports.dma_busy
                    && self.device.part() == ProtectionDevice::Pic16c621a
                    && ports.pio_addr & DMA_ENDPOINT_BIT != 0
            }
            Some(Request::M4Pio(_)) => {
                !ports.dma_busy
                    && self.device.part() == ProtectionDevice::Pic16c621a
                    && ports.pio_addr & DMA_ENDPOINT_BIT != 0
            }
            Some(Request::M1Dma(_)) => {
                ports.dma_busy
                    && self.device.part() == ProtectionDevice::M1Actel
                    && ports.dma_addr & M2_MAP_MODE_BIT == 0
            }
            Some(Request::M2Stream { source, control }) => {
                !ports.dma_busy
                    && self.device.part() == ProtectionDevice::Sega315_5881
                    && self.source == source
                    && self.control == control
            }
        }
    }
}

/// Opaque in-memory cut. No new fields in the machine's ANMC chunk.
#[derive(Clone)]
pub struct Checkpoint<D> {
    board: Arc<Board>,
    requirements: Requirements,
    ports: CartridgeState,
    controller: Controller<D>,
}

/// The original G1 port sequencer with populated sockets as its sole data source.
///
/// Call [`Self::pump_dma`] for each device beat, then [`Self::commit_dma_unit`]
/// once a staged burst reaches its G1 deadline. For PIO, retry a pending
/// read without rewriting the address. A reset abandons both channels.
pub struct PopulatedCart<D> {
    board: Arc<Board>,
    requirements: Requirements,
    ports: Cartridge,
    controller: Controller<D>,
}

impl<D: Device> PopulatedCart<D> {
    /// Mount after checking the complete recipe and actual device.
    ///
    /// # Errors
    /// Reports invalid sockets, missing parts, mismatched identities and unsupported material.
    pub fn mount(board: Board, requirements: Requirements, mut device: D) -> Result<Self, Error> {
        device.reset();
        requirements.qualify(&board, &device)?;
        let size = if device.part() == ProtectionDevice::Sega315_5881 {
            65536
        } else {
            0
        };
        Ok(Self {
            board: Arc::new(board),
            requirements,
            ports: Cartridge::new(CartridgeImage::unpopulated(0xff)),
            controller: Controller {
                device,
                stream: Stream::default(),
                serial: SerialTransfer::default(),
                source: 0,
                control: 0,
                ram: vec![0; size].into_boxed_slice(),
            },
        })
    }

    #[must_use]
    pub const fn state(&self) -> &CartridgeState {
        self.ports.state()
    }

    #[must_use]
    pub const fn progress(&self) -> Progress {
        self.controller.stream.progress
    }

    #[must_use]
    pub const fn serial(&self) -> SerialTransfer {
        self.controller.serial
    }

    /// Sample the fitted part's return pin. An empty socket stays pulled high.
    pub fn drive_serial_return(&mut self, high: bool) {
        if self.board.serial().is_some()
            && self.state().cart_id_out & (CART_ID_CS_BIT | CART_ID_RST_BIT) == CART_ID_CS_BIT
        {
            self.ports.set_cart_id_return(high);
        }
    }

    fn serial_edge(&mut self, pins: u16) {
        if self.board.serial().is_none()
            || pins & (CART_ID_CS_BIT | CART_ID_RST_BIT) != CART_ID_CS_BIT
        {
            self.controller.serial = SerialTransfer::default();
            self.ports.set_cart_id_return(true);
        } else if pins & CART_ID_CLK_BIT != 0 && self.state().cart_id_out & CART_ID_CLK_BIT == 0 {
            let tx = &mut self.controller.serial;
            tx.clocks = tx.clocks.saturating_add(1);
            tx.shift = (tx.shift << 1) | u8::from(pins & CART_ID_DATA_BIT != 0);
        }
    }

    fn restart(&mut self) {
        self.controller.device.reset();
        self.controller.stream = Stream::default();
    }

    pub fn reset(&mut self) {
        self.ports.reset();
        self.restart();
        self.controller.serial = SerialTransfer::default();
        self.controller.source = 0;
        self.controller.control = 0;
        self.controller.ram.fill(0);
    }

    fn device_selected(&self) -> bool {
        self.state().pio_addr & DMA_ENDPOINT_BIT != 0
    }

    /// # Errors
    /// Rejects unsupported live ports and mode changes during DMA.
    pub fn write_reg(&mut self, offset: u16, value: u16) -> Result<(), Error> {
        match offset {
            REG_CART_ID_OUT => self.serial_edge(value),
            REG_PIO_DATA | REG_PIO_ADDR_HI | REG_PIO_ADDR_LO | REG_DMA_ADDR_HI
            | REG_DMA_ADDR_LO
                if self.ports.is_dma_busy() =>
            {
                return Err(G1Error::AlreadyBusy.into());
            }
            REG_PIO_DATA => {
                self.write_live(value)?;
                self.ports.advance_pio();
                return Ok(());
            }
            REG_PIO_ADDR_HI | REG_PIO_ADDR_LO if self.board.profile() == MediaProfile::M4 => {
                self.restart();
            }
            _ => {}
        }
        if self.ports.write_reg(offset, value) {
            Ok(())
        } else {
            Err(Error::InvalidPort)
        }
    }

    fn write_live(&mut self, value: u16) -> Result<(), Error> {
        if !self.device_selected() || self.controller.ram.is_empty() {
            return Err(Error::InvalidPort);
        }
        let offset = self.ports.effective_pio_offset();
        let data = u32::from(value);
        let ctrl = &mut self.controller;
        match offset {
            0x1_fff8 => ctrl.source = (ctrl.source & 0xffff_0000) | data,
            0x1_fffa => ctrl.source = (ctrl.source & 0xffff) | (data << 16),
            0x1_fffc => ctrl.control = value,
            0x2_0000..=0x2_fffe if offset & 1 == 0 => {
                let pos = (offset & 0xffff) as usize;
                ctrl.ram[pos..pos + 2].copy_from_slice(&value.to_le_bytes());
                return Ok(());
            }
            _ => return Err(Error::InvalidPort),
        }
        self.restart();
        Ok(())
    }

    /// Inspect live RAM storage without strobing a device.
    #[must_use]
    pub fn work_ram(&self) -> &[u8] {
        &self.controller.ram
    }

    fn raw(&self, address: u32) -> u16 {
        let byte = |addr| self.board.byte(addr, self.state().pio_addr);
        u16::from_le_bytes([byte(address), byte(address.wrapping_add(1))])
    }

    /// # Errors
    /// A pending input beat leaves the PIO latch stationary. Device faults
    /// persist until reset or a new stream.
    pub fn read_reg(&mut self, offset: u16) -> Result<u16, Error> {
        if offset != REG_PIO_DATA {
            let mut word = self.ports.peek_reg(offset).ok_or(Error::InvalidPort)?;
            if offset == REG_PIO_ADDR_HI && self.board.profile() == MediaProfile::M4 {
                word |= 0x2000;
            }
            return Ok(word);
        }
        if self.ports.is_dma_busy() {
            return Err(G1Error::AlreadyBusy.into());
        }
        let address = self.ports.effective_pio_offset();
        let value = match (self.board.profile(), self.device_selected()) {
            (MediaProfile::M2, true) => {
                if address != 0x1_fffe || self.controller.ram.is_empty() {
                    return Err(Error::InvalidPort);
                }
                let request = Request::M2Stream {
                    source: self.controller.source,
                    control: self.controller.control,
                };
                self.next_word(request)?
            }
            (MediaProfile::M4, true) => {
                if !self.state().pio_advancing() && self.controller.stream.failure.is_none() {
                    self.restart();
                }
                self.next_word(Request::M4Pio(address & !1))?
            }
            _ => self.raw(address),
        };
        self.ports.finish_pio();
        Ok(value)
    }

    fn input(&self, request: Request) -> u16 {
        let count =
            u32::try_from(self.progress().consumed_words & u64::from(u32::MAX)).unwrap_or_default();
        match request {
            Request::M2Stream { source, .. } => {
                let word = source.wrapping_add(count);
                if word >> 16 == 0x0100 {
                    let pos = (word as usize & 0x7fff) * 2;
                    u16::from_be_bytes([self.controller.ram[pos], self.controller.ram[pos + 1]])
                } else {
                    // The 315-5881 addresses ROM linearly, so use the full
                    // 8 MiB banks regardless of the host's PIO mapping [2].
                    let addr = word.wrapping_mul(2);
                    u16::from_le_bytes([
                        self.board.byte(addr, M2_MAP_MODE_BIT),
                        self.board.byte(addr.wrapping_add(1), M2_MAP_MODE_BIT),
                    ])
                }
            }
            Request::M1Dma(start) | Request::M4Dma(start) | Request::M4Pio(start) => {
                self.raw(start.wrapping_add(count.wrapping_mul(2)))
            }
        }
    }

    fn next_word(&mut self, initial: Request) -> Result<u16, Error> {
        if self.controller.stream.request.is_none() {
            self.controller.stream = Stream::default();
        }
        let stream = &self.controller.stream;
        if let Some(err) = stream.failure {
            return Err(err);
        }
        let request = stream.request.unwrap_or(initial);
        let m4 = matches!(request, Request::M4Dma(_) | Request::M4Pio(_));
        let begin = stream.request.is_none() || (m4 && stream.progress.consumed_words % 16 == 0);
        let input = self.input(request);
        let ctrl = &mut self.controller;
        let stream = &mut ctrl.stream;
        stream.request = Some(request);
        let beat = if begin && !ctrl.device.begin(initial) {
            Beat::Fault
        } else {
            ctrl.device.clock(input)
        };
        let output = match beat {
            Beat::Exchanged(value) => {
                stream.progress.consumed_words += 1;
                value
            }
            Beat::Consumed if !m4 => {
                stream.progress.consumed_words += 1;
                return Err(Error::Pending);
            }
            Beat::Produced(value) if !m4 => value,
            other => {
                let err = if other == Beat::End {
                    Error::EndOfStream
                } else {
                    Error::DeviceFault
                };
                stream.failure = Some(err);
                return Err(err);
            }
        };
        if matches!(request, Request::M4Pio(_) | Request::M2Stream { .. }) {
            stream.progress.delivered_bytes += 2;
        }
        Ok(output)
    }

    /// # Errors
    /// Enforces G1 selection, direction and timing. A new transfer owns
    /// the device channel until completion, cancellation or reset.
    pub fn start_dma(&mut self, now: u64, req: G1DmaRequest) -> Result<(), Error> {
        if self.state().dma_addr & DMA_ENDPOINT_BIT != 0 {
            return Err(Error::InvalidPort);
        }
        self.ports.begin_dma(now, req)?;
        self.restart();
        Ok(())
    }

    pub fn cancel_dma(&mut self) {
        if self.ports.is_dma_busy() {
            self.ports.cancel_dma();
            self.restart();
        }
    }

    pub const fn clear_dma_irq(&mut self) {
        self.ports.clear_dma_irq();
    }

    /// Clock at most one source word. Returns true when the current
    /// burst is staged. No host memory or IRQ is changed here.
    ///
    /// # Errors
    /// Returns a latched device failure, protection violation or idle error.
    pub fn pump_dma(&mut self) -> Result<bool, Error> {
        let target = match self.ports.poll_dma(u64::MAX) {
            G1Poll::Ready { len, .. } => len,
            G1Poll::Error(err) => return Err(err.into()),
            _ => return Err(G1Error::NotReady.into()),
        };
        let pos = self.progress().staged_bytes;
        if pos == target {
            return Ok(true);
        }
        let start = self.ports.effective_dma_offset();
        let fixed = !self.state().dma_advancing();
        let address = start.wrapping_add(u32::try_from(pos).unwrap_or_default());
        let request = match self.board.profile() {
            MediaProfile::M1 if self.state().dma_addr & M2_MAP_MODE_BIT == 0 => {
                Some(Request::M1Dma(start))
            }
            MediaProfile::M4 if self.device_selected() => Some(Request::M4Dma(address & !1)),
            _ => None,
        };
        let bytes = if fixed && (pos != 0 || self.state().dma_transferred != 0) {
            let buffer = &self.controller.stream.buffer;
            [buffer[0], buffer[1]]
        } else if let Some(channel) = request {
            match self.next_word(channel) {
                Ok(word) => word.to_le_bytes(),
                Err(Error::Pending) => return Ok(false),
                Err(err) => return Err(err),
            }
        } else {
            self.controller.stream.progress.consumed_words += 1;
            self.raw(address).to_le_bytes()
        };
        let stream = &mut self.controller.stream;
        stream.buffer[pos..pos + 2].copy_from_slice(&bytes);
        stream.progress.staged_bytes = (pos + 2).min(target);
        Ok(stream.progress.staged_bytes == target)
    }

    /// # Errors
    /// Requires a complete staged unit and the original G1 deadline,
    /// destination and buffer checks. A failed commit publishes no bytes.
    pub fn commit_dma_unit(&mut self, now: u64, out: &mut [u8]) -> Result<G1Commit, Error> {
        let (length, deadline) = match self.ports.prepare_unit(now, out.len()) {
            Ok(unit) => unit,
            Err(err) => {
                if err == G1Error::ProtectionViolation {
                    self.restart();
                }
                return Err(err.into());
            }
        };
        let stream = &mut self.controller.stream;
        if let Some(err) = stream.failure {
            return Err(err);
        }
        if stream.progress.staged_bytes != length as usize {
            return Err(Error::Pending);
        }
        out[..length as usize].copy_from_slice(&stream.buffer[..length as usize]);
        stream.progress.delivered_bytes += u64::from(length);
        stream.progress.staged_bytes = 0;
        let commit = self.ports.finish_unit(length, deadline);
        if commit.completed {
            stream.request = None;
        }
        Ok(commit)
    }

    #[must_use]
    pub fn save_state(&self) -> Checkpoint<D> {
        Checkpoint {
            board: Arc::clone(&self.board),
            requirements: self.requirements,
            ports: self.ports.save_state(),
            controller: self.controller.clone(),
        }
    }

    /// # Errors
    /// Rejects different media, device identity, invalid continuation
    /// or incoherent G1 cuts before modifying either participant.
    pub fn load_state(&mut self, saved: &Checkpoint<D>) -> Result<(), StateError> {
        saved.ports.validate()?;
        let ctrl = &saved.controller;
        if self.requirements != saved.requirements
            || self.board != saved.board
            || self
                .requirements
                .qualify(&self.board, &ctrl.device)
                .is_err()
            || ctrl.ram.len() != self.controller.ram.len()
            || !ctrl.valid(&saved.ports, self.board.serial())
        {
            return Err(StateError::InvalidScalar);
        }
        self.ports.load_state(saved.ports)?;
        self.controller.clone_from(&saved.controller);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Board, CartridgeDescriptor, PopulatedCart, ProtectionDevice, ProtectionMaterial,
        Requirements, StateError,
    };
    use crate::cart::{
        REG_PIO_ADDR_LO,
        population::{Layout, Socket},
    };
    use alloc::vec;

    #[test]
    fn rejected_cut_cannot_change_latches_or_install_an_oversized_burst() {
        let mut pcb = Board::new(Layout::Mask7919A, None).unwrap();
        pcb.fit(Socket::Program, vec![0; 2 << 20].into_boxed_slice())
            .unwrap();
        let absent = ProtectionDevice::None;
        let recipe = Requirements {
            descriptor: CartridgeDescriptor::m2(absent, absent, ProtectionMaterial::NotRequired),
            material_id: None,
            serial: None,
        };
        let mut cart = PopulatedCart::mount(pcb, recipe, ()).unwrap();
        let mut cut = cart.save_state();
        cart.write_reg(REG_PIO_ADDR_LO, 42).unwrap();
        cut.controller.stream.progress.staged_bytes = 33;
        assert_eq!(cart.load_state(&cut), Err(StateError::InvalidScalar));
        assert_eq!(cart.state().pio_addr, 42);
    }
}
