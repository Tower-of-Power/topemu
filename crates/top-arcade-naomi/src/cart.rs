// SPDX-License-Identifier: MPL-2.0
//! NAOMI G1 word-latched cartridge interface, media-profile descriptors
//! (Plain, M1, M2, M4), PIO/DMA independent address latches, aligned bursts
//! and byte tails, interrupt status and protection-device boundary checks
//! (`README.md` §4, `plan.md` §§2.4, 5 M1 & M3, `U-5842`, `U-5843`).

pub mod cipher;
pub mod population;

use crate::{dimm::retained::Memory, io::CORE_PERIOD};
use alloc::{boxed::Box, vec::Vec};
use cipher::CipherPort;
use population::{Board, PopulationError};
use top_state::{Pod, StateError};

/// Maximum cartridge address space (512 MiB, covering 8 × 64 MiB M4 sockets).
pub const MAX_CART_BYTES: usize = 512 * 1024 * 1024;
/// Standard aligned Holly G1 DMA unit size in bytes.
pub const G1_UNIT_BYTES: usize = 32;
/// Provisional G1 byte transfer period: 50 ns/byte (20 MB/s = 10 SH-4 core
/// clocks at 200 MHz = 26,460 Arcade ticks/byte; `README.md` §4, `U-5843`).
pub const G1_TICKS_PER_BYTE: u64 = 10 * CORE_PERIOD;
/// Provisional G1 transfer period for one full 32-byte burst (`1.6 µs`).
pub const G1_TICKS_PER_UNIT: u64 = G1_UNIT_BYTES as u64 * G1_TICKS_PER_BYTE;

/// Register offsets relative to `0x005F_7000` (low 16-bit lane of each 4-byte slot).
pub const REG_PIO_ADDR_HI: u16 = 0x00;
pub const REG_PIO_ADDR_LO: u16 = 0x04;
pub const REG_PIO_DATA: u16 = 0x08;
pub const REG_DMA_ADDR_HI: u16 = 0x0C;
pub const REG_DMA_ADDR_LO: u16 = 0x10;
pub const REG_DMA_COUNT: u16 = 0x14;
/// First and last register of the mailbox of a DIMM media board.
pub const REG_MAILBOX_FIRST: u16 = 0x3C;
pub const REG_MAILBOX_LAST: u16 = 0x4C;
pub const REG_CART_ID_OUT: u16 = 0x78;
pub const REG_CART_ID_IN: u16 = 0x7C;

/// Bit 31 of the PIO or DMA 32-bit address latch selects advancing mode (`+2`
/// per PIO word or `+unit` per DMA unit); `0` holds fixed-address mode.
pub const ADDR_AUTO_ADVANCE_BIT: u32 = 1 << 31;
/// Bit 30 of the PIO or DMA address latch selects the protection device of the
/// board in place of its ROM (`README.md` §4, [`cipher`]). A board without one
/// answers all ones and drops what is written (`U-5846`).
pub const DMA_ENDPOINT_BIT: u32 = 1 << 30;
/// Bit 29 of an M2 PIO address selects 4 MiB vs. 8 MiB mapping (`README.md` §4);
/// preserved across auto-advance and decoded by [`population::Board`].
pub const M2_MAP_MODE_BIT: u32 = 1 << 29;
/// Bit 28 of an M2 PIO address selects the second stacked PCB at `+0x1000_0000`.
pub const M2_STACK_SELECT_BIT: u32 = 1 << 28;
/// Address offset bits below the mode/control flags (`0..=28`, up to 512 MiB).
pub const CART_OFFSET_MASK: u32 = 0x1FFF_FFFF;

/// Cartridge ID serial output pin bits at `+0x78` (`README.md` §4).
pub const CART_ID_DATA_BIT: u16 = 1 << 0;
pub const CART_ID_CLK_BIT: u16 = 1 << 1;
pub const CART_ID_CS_BIT: u16 = 1 << 2;
pub const CART_ID_RST_BIT: u16 = 1 << 3;
pub const CART_ID_OUT_MASK: u16 = 0x000F;
/// Cartridge ID serial return sample bit at `+0x7C` (`README.md` §4).
pub const CART_ID_RETURN_BIT: u16 = 1 << 15;

/// Internal `irq_flags` bits inside [`CartridgeState`].
const FLAG_DMA_IRQ: u8 = 1 << 0;
const FLAG_EXT_IRQ: u8 = 1 << 1;
const FLAG_DMA_PROTECT: u8 = 1 << 2;
const FLAG_ABORTED_ON_RESET: u8 = 1 << 3;
const FLAG_VALID_MASK: u8 = FLAG_DMA_IRQ | FLAG_EXT_IRQ | FLAG_DMA_PROTECT | FLAG_ABORTED_ON_RESET;

/// NAOMI cartridge media profile (`README.md` §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum MediaProfile {
    /// Unprotected EPROM / mask ROM cartridge (direct PIO and DMA).
    Plain = 0,
    /// `171-7978B`: Actel logic, program EPROM, mask pairs, FIFO and protected
    /// DMA decompression/decryption path.
    M1 = 1,
    /// `171-7885A` / `171-7919A` / `171-8132B`: separate program socket, stack
    /// bit 28 / mapping bit 29, optional `315-5881` live crypto/decompression.
    M2 = 2,
    /// `171-8346C` NFS: Spartan `XC3S50`, optional EPROM, `PIC16C621A`-backed
    /// encrypted read path shared by PIO and DMA, up to 8 × 64 MiB flash.
    M4 = 3,
}

/// Hardware protection device declared or attached to a cartridge (`README.md` §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum ProtectionDevice {
    None = 0,
    /// M1 Actel protected DMA transfer stream.
    M1Actel = 1,
    /// M2/M3 Sega `315-5881` live decryption and decompression ASIC.
    Sega315_5881 = 2,
    /// M4 `PIC16C621A` cartridge security microcontroller.
    Pic16c621a = 3,
    /// GD-ROM DIMM `PIC16C622A` (distinct part; mismatched if placed in M4).
    Pic16c622a = 4,
}

/// What is known about the protection device of a cartridge.
///
/// The key of a `315-5881` comes from the recipe of the set.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum ProtectionMaterial {
    /// Profile requires no protection device.
    NotRequired = 0,
    /// Required local device material was not supplied.
    Missing = 1,
    /// Only a non-executable readout record was supplied (`README.md` §4).
    ReadoutOnly = 2,
    /// Verified material matching `attached` is present.
    VerifiedLocal = 3,
}

/// Declarative cartridge profile and protection-device binding.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct CartridgeDescriptor {
    #[id(1)]
    pub profile: MediaProfile,
    #[id(2)]
    pub expected_device: ProtectionDevice,
    #[id(3)]
    pub attached_device: ProtectionDevice,
    #[id(4)]
    pub material: ProtectionMaterial,
}

impl CartridgeDescriptor {
    /// Unprotected plain cartridge descriptor.
    #[must_use]
    pub const fn plain() -> Self {
        Self {
            profile: MediaProfile::Plain,
            expected_device: ProtectionDevice::None,
            attached_device: ProtectionDevice::None,
            material: ProtectionMaterial::NotRequired,
        }
    }

    /// M1 (`171-7978B`) descriptor requiring the M1 Actel protected DMA path.
    #[must_use]
    pub const fn m1(attached_device: ProtectionDevice, material: ProtectionMaterial) -> Self {
        Self {
            profile: MediaProfile::M1,
            expected_device: ProtectionDevice::M1Actel,
            attached_device,
            material,
        }
    }

    /// M2 (`171-7885A` / `171-7919A` / `171-8132B`) descriptor, either plain
    /// (`expected_device = None`) or fitted with `315-5881`.
    #[must_use]
    pub const fn m2(
        expected_device: ProtectionDevice,
        attached_device: ProtectionDevice,
        material: ProtectionMaterial,
    ) -> Self {
        Self {
            profile: MediaProfile::M2,
            expected_device,
            attached_device,
            material,
        }
    }

    /// M4 (`171-8346C` NFS) descriptor requiring a `PIC16C621A` device.
    #[must_use]
    pub const fn m4(attached_device: ProtectionDevice, material: ProtectionMaterial) -> Self {
        Self {
            profile: MediaProfile::M4,
            expected_device: ProtectionDevice::Pic16c621a,
            attached_device,
            material,
        }
    }

    /// Check whether a PIO read is permitted directly or fails with a typed
    /// protection error (`README.md` §4).
    ///
    /// - `Plain`: always permitted.
    /// - `M1`: raw PIO is separate from protected DMA and permitted directly.
    /// - `M2`: permitted directly when `expected_device == None`; protected
    ///   `315-5881` paths report an explicit protection error.
    /// - `M4`: shared PIO/DMA encrypted path reports an explicit protection error.
    ///
    /// # Errors
    /// Returns the specific [`G1Error`] when protection material is missing,
    /// mismatched, readout-only, or requires an unimplemented device model.
    pub const fn check_pio_access(&self) -> Result<(), G1Error> {
        match self.profile {
            MediaProfile::Plain | MediaProfile::M1 => Ok(()),
            MediaProfile::M2 => {
                if matches!(self.expected_device, ProtectionDevice::None) {
                    Ok(())
                } else {
                    self.check_protected_device()
                }
            }
            MediaProfile::M4 => self.check_protected_device(),
        }
    }

    /// Check whether a G1 DMA transfer is permitted directly or fails with a
    /// typed protection error (`README.md` §4).
    ///
    /// # Errors
    /// Returns the specific [`G1Error`] when protection material is missing,
    /// mismatched, readout-only, or requires an unimplemented device model.
    pub const fn check_dma_access(&self) -> Result<(), G1Error> {
        match self.profile {
            MediaProfile::Plain => Ok(()),
            MediaProfile::M2 if matches!(self.expected_device, ProtectionDevice::None) => Ok(()),
            MediaProfile::M1 | MediaProfile::M2 | MediaProfile::M4 => self.check_protected_device(),
        }
    }

    const fn check_protected_device(self) -> Result<(), G1Error> {
        if matches!(self.material, ProtectionMaterial::Missing) {
            return Err(G1Error::MissingProtectionMaterial);
        }
        if matches!(self.material, ProtectionMaterial::ReadoutOnly) {
            return Err(G1Error::UnsupportedReadoutOnly);
        }
        if (self.attached_device as u8) != (self.expected_device as u8) {
            return Err(G1Error::MismatchedProtectionDevice);
        }
        // Even with verified local material attached, M1/M2/M4 live security
        // device engines are not implemented in the M1 foundation crate. Never
        // substitute raw or fabricated output bytes.
        Err(G1Error::UnsupportedProtectionDevice)
    }
}

/// Errors building a sparse cartridge image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartError {
    /// Declared cartridge size exceeds [`MAX_CART_BYTES`].
    ExceedsMaxSize,
    /// Socket slice is empty or extends past the cartridge size.
    SocketOutOfBounds,
    /// Two socket slices overlap in cartridge byte space.
    OverlappingSocket,
}

/// Direction of a Holly G1 DMA request (`GDDIR`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum G1Direction {
    /// Host RAM to cartridge (not a cartridge read).
    ToCart = 0,
    /// Cartridge to host RAM (`GDDIR = 1`).
    FromCart = 1,
}

/// Errors returned by the G1 cartridge endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum G1Error {
    None = 0,
    /// Reverse direction (`ToCart`) refused on a read-only cartridge transfer.
    ReverseDirection = 1,
    /// Destination address falls outside the `GDAPRO` allowed window.
    ProtectionViolation = 2,
    /// A new DMA was requested while a transfer is still busy.
    AlreadyBusy = 3,
    /// Commit was attempted while idle or before the unit deadline.
    NotReady = 4,
    /// Caller supplied an output slice shorter than the ready unit.
    BufferTooSmall = 5,
    /// Deadline arithmetic overflowed `u64`.
    TickOverflow = 6,
    /// Declared protection device requires missing local material.
    MissingProtectionMaterial = 7,
    /// Attached protection device does not match the cartridge declaration.
    MismatchedProtectionDevice = 8,
    /// Supplied readout record is not an executable device image.
    UnsupportedReadoutOnly = 9,
    /// Authorized protection device engine is not yet implemented; raw bytes
    /// are never substituted.
    UnsupportedProtectionDevice = 10,
}

/// Parameters captured when Holly `GDST` starts a G1 DMA transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct G1DmaRequest {
    /// Starting main-memory destination (`GDSTAR`).
    pub dest: u32,
    /// Requested transfer length in bytes (`GDLEN`).
    pub length: u32,
    /// Transfer direction (`GDDIR`).
    pub direction: G1Direction,
    /// Optional inclusive-start, exclusive-end `GDAPRO` destination window.
    pub allowed_range: Option<(u32, u32)>,
}

/// Side-effect-free readiness poll of the G1 DMA endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum G1Poll {
    Idle,
    Pending {
        next_deadline: u64,
    },
    Ready {
        dest: u32,
        len: usize,
        is_final: bool,
    },
    Completed,
    Error(G1Error),
}

/// Result of committing one G1 DMA unit into host memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct G1Commit {
    pub dest: u32,
    pub len: usize,
    pub completed: bool,
    pub dma_irq_raised: bool,
}

struct SocketSlice {
    base: u32,
    bytes: Box<[u8]>,
}

impl SocketSlice {
    fn end(&self) -> u64 {
        u64::from(self.base) + self.bytes.len() as u64
    }
}

/// Immutable sparse ROM backing up to 512 MiB with an explicit erase byte.
/// Lives outside [`CartridgeState`] so rewind snapshots never duplicate media.
pub struct CartridgeImage {
    descriptor: CartridgeDescriptor,
    size: u32,
    erased: u8,
    sockets: Vec<SocketSlice>,
}

impl CartridgeImage {
    /// Construct an empty sparse cartridge backing with the given descriptor,
    /// capacity and unpopulated erase byte.
    ///
    /// # Errors
    /// Returns [`CartError::ExceedsMaxSize`] if `size > MAX_CART_BYTES`.
    pub fn new(
        descriptor: CartridgeDescriptor,
        size: usize,
        erased: u8,
    ) -> Result<Self, CartError> {
        if size > MAX_CART_BYTES {
            return Err(CartError::ExceedsMaxSize);
        }
        let size = u32::try_from(size).map_err(|_| CartError::ExceedsMaxSize)?;
        Ok(Self {
            descriptor,
            size,
            erased,
            sockets: Vec::new(),
        })
    }

    /// Construct an unpopulated cartridge slot returning `erased` everywhere.
    #[must_use]
    pub const fn unpopulated(erased: u8) -> Self {
        Self {
            descriptor: CartridgeDescriptor::plain(),
            size: 0,
            erased,
            sockets: Vec::new(),
        }
    }

    /// Place a non-overlapping populated socket at `base`.
    ///
    /// # Errors
    /// Rejects empty, out-of-bounds or overlapping socket slices.
    pub fn place_socket(&mut self, base: u32, bytes: Box<[u8]>) -> Result<(), CartError> {
        if bytes.is_empty() {
            return Err(CartError::SocketOutOfBounds);
        }
        let end = u64::from(base)
            .checked_add(bytes.len() as u64)
            .ok_or(CartError::SocketOutOfBounds)?;
        if end > u64::from(self.size) {
            return Err(CartError::SocketOutOfBounds);
        }
        let pos = self.sockets.partition_point(|s| s.base < base);
        if pos > 0 && self.sockets[pos - 1].end() > u64::from(base) {
            return Err(CartError::OverlappingSocket);
        }
        if pos < self.sockets.len() && end > u64::from(self.sockets[pos].base) {
            return Err(CartError::OverlappingSocket);
        }
        self.sockets.insert(pos, SocketSlice { base, bytes });
        Ok(())
    }

    #[must_use]
    pub const fn descriptor(&self) -> CartridgeDescriptor {
        self.descriptor
    }

    #[must_use]
    pub const fn size(&self) -> u32 {
        self.size
    }

    #[must_use]
    pub const fn erased(&self) -> u8 {
        self.erased
    }

    #[must_use]
    pub fn socket_count(&self) -> usize {
        self.sockets.len()
    }

    /// Read one byte at physical cartridge offset `addr`, returning `erased`
    /// for sparse holes and addresses at or past `size`.
    #[must_use]
    pub fn read_byte(&self, addr: u64) -> u8 {
        if addr >= u64::from(self.size) {
            return self.erased;
        }
        let pos = self.sockets.partition_point(|s| u64::from(s.base) <= addr);
        if pos == 0 {
            return self.erased;
        }
        let slice = &self.sockets[pos - 1];
        if addr < slice.end() {
            let off = usize::try_from(addr - u64::from(slice.base)).unwrap_or(usize::MAX);
            slice.bytes.get(off).copied().unwrap_or(self.erased)
        } else {
            self.erased
        }
    }

    /// Read a little-endian 16-bit word at byte offset `addr`.
    #[must_use]
    pub fn read_u16_le(&self, addr: u64) -> u16 {
        let lo = self.read_byte(addr);
        let hi = self.read_byte(addr.saturating_add(1));
        u16::from_le_bytes([lo, hi])
    }

    /// Fill `dst` starting at physical cartridge offset `addr`.
    pub fn read_slice(&self, mut addr: u64, mut dst: &mut [u8]) {
        while !dst.is_empty() {
            if addr >= u64::from(self.size) {
                dst.fill(self.erased);
                return;
            }
            let pos = self.sockets.partition_point(|s| u64::from(s.base) <= addr);
            if pos > 0 {
                let slice = &self.sockets[pos - 1];
                if addr < slice.end() {
                    let off = usize::try_from(addr - u64::from(slice.base)).unwrap_or(0);
                    let avail = slice.bytes.len() - off;
                    let take = avail.min(dst.len());
                    dst[..take].copy_from_slice(&slice.bytes[off..off + take]);
                    addr = addr.saturating_add(take as u64);
                    dst = &mut dst[take..];
                    continue;
                }
            }
            let next_base = self
                .sockets
                .get(pos)
                .map_or(u64::from(self.size), |s| u64::from(s.base));
            let gap = next_base.saturating_sub(addr);
            let fill_len = usize::try_from(gap).unwrap_or(dst.len()).min(dst.len());
            dst[..fill_len].fill(self.erased);
            addr = addr.saturating_add(fill_len as u64);
            dst = &mut dst[fill_len..];
        }
    }
}

/// Serializable POD state of the G1 cartridge latches, DMA engine and serial
/// ID pins (path `[6, 0, 0, 0]` in `plan.md` §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct CartridgeState {
    /// PIO 32-bit address latch (`+0x00`/`+0x04`); bit 31 enables `+2` advance.
    #[id(1)]
    pub pio_addr: u32,
    /// DMA 32-bit source address latch (`+0x0C`/`+0x10`); bit 31 enables advance.
    #[id(2)]
    pub dma_addr: u32,
    /// Board DMA count latch (`+0x14`), in units of 32-byte blocks (`README.md` §4).
    #[id(3)]
    pub dma_board_blocks: u16,
    /// Count of PIO words read since reset (distinct from DMA counters).
    #[id(4)]
    pub pio_word_count: u32,
    /// Cartridge ID serial output latch (`+0x78` bits `0..=3`).
    #[id(5)]
    pub cart_id_out: u16,
    /// Cartridge ID serial return pin level (`+0x7C` bit 15 when high).
    #[id(6)]
    pub cart_id_in_high: bool,
    /// Active G1 DMA transfer flag (`GDST`).
    #[id(7)]
    pub dma_busy: bool,
    /// Latched G1 DMA completion flag.
    #[id(8)]
    pub dma_completed: bool,
    /// Packed status flags (DMA IRQ, external IRQ, GDAPRO active, reset-abort).
    #[id(9)]
    pub flags: u8,
    /// Last G1 error code.
    #[id(10)]
    pub dma_error: G1Error,
    /// Current G1 DMA host destination (`GDSTARD`).
    #[id(11)]
    pub dma_dest: u32,
    /// Remaining Holly DMA bytes (`GDLEN` countdown).
    #[id(12)]
    pub dma_remaining: u32,
    /// Cumulative Holly DMA bytes committed (`GDLEND`).
    #[id(13)]
    pub dma_transferred: u32,
    /// Next scheduled DMA unit completion tick.
    #[id(14)]
    pub dma_unit_deadline: u64,
    /// `GDAPRO` allowed destination start (inclusive).
    #[id(15)]
    pub dma_protect_start: u32,
    /// `GDAPRO` allowed destination end (exclusive).
    #[id(16)]
    pub dma_protect_end: u32,
}

impl CartridgeState {
    #[must_use]
    pub const fn reset_state() -> Self {
        Self {
            pio_addr: 0,
            dma_addr: 0,
            dma_board_blocks: 0,
            pio_word_count: 0,
            cart_id_out: 0,
            cart_id_in_high: true,
            dma_busy: false,
            dma_completed: false,
            flags: 0,
            dma_error: G1Error::None,
            dma_dest: 0,
            dma_remaining: 0,
            dma_transferred: 0,
            dma_unit_deadline: 0,
            dma_protect_start: 0,
            dma_protect_end: 0,
        }
    }

    #[must_use]
    pub const fn pio_advancing(&self) -> bool {
        self.pio_addr & ADDR_AUTO_ADVANCE_BIT != 0
    }

    #[must_use]
    pub const fn dma_advancing(&self) -> bool {
        self.dma_addr & ADDR_AUTO_ADVANCE_BIT != 0
    }

    #[must_use]
    pub const fn dma_irq_pending(&self) -> bool {
        self.flags & FLAG_DMA_IRQ != 0
    }

    #[must_use]
    pub const fn ext_irq_pending(&self) -> bool {
        self.flags & FLAG_EXT_IRQ != 0
    }

    #[must_use]
    pub const fn dma_protect_enabled(&self) -> bool {
        self.flags & FLAG_DMA_PROTECT != 0
    }

    #[must_use]
    pub const fn aborted_on_reset(&self) -> bool {
        self.flags & FLAG_ABORTED_ON_RESET != 0
    }

    /// Validate POD state invariants before restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if flags, pins or DMA fields are
    /// inconsistent.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.cart_id_out & !CART_ID_OUT_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        if self.flags & !FLAG_VALID_MASK != 0 {
            return Err(StateError::InvalidScalar);
        }
        if self.dma_busy {
            if self.dma_remaining == 0 || self.dma_completed {
                return Err(StateError::InvalidScalar);
            }
            if !matches!(self.dma_error, G1Error::None) {
                return Err(StateError::InvalidScalar);
            }
        } else if self.dma_remaining != 0 || self.dma_unit_deadline != 0 {
            return Err(StateError::InvalidScalar);
        }
        if self.dma_protect_enabled() && self.dma_protect_start > self.dma_protect_end {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// What the address latches select.
enum Media {
    /// Bytes at linear offsets.
    Linear(CartridgeImage),
    /// The ROM sockets of a real board, and its `315-5881` when it has one.
    Board {
        board: Board,
        cipher: Option<Box<CipherPort>>,
    },
    /// The game memory of a DIMM media board.
    Memory(Memory),
}

/// NAOMI G1 cartridge endpoint combining immutable media with mutable PIO/DMA
/// latches, interrupt status and serial ID pins.
pub struct Cartridge {
    media: Media,
    state: CartridgeState,
}

impl Cartridge {
    /// Mount a sparse cartridge image in reset state.
    #[must_use]
    pub const fn new(image: CartridgeImage) -> Self {
        Self {
            media: Media::Linear(image),
            state: CartridgeState::reset_state(),
        }
    }

    /// Mount an M2 board in reset state, with a `315-5881` when `key` is the
    /// key of one.
    ///
    /// # Errors
    /// Rejects a board without a program ROM and the M1 and M4 boards, whose
    /// protection device is always fitted.
    pub fn populated(board: Board, key: Option<u32>) -> Result<Self, PopulationError> {
        if board.profile() != MediaProfile::M2 {
            return Err(PopulationError::NeedsDevice);
        }
        board.validate()?;
        Ok(Self {
            media: Media::Board {
                board,
                cipher: key.map(|key| Box::new(CipherPort::new(key))),
            },
            state: CartridgeState::reset_state(),
        })
    }

    /// Mount the memory of a DIMM media board, in reset state.
    #[must_use]
    pub const fn retained(memory: Memory) -> Self {
        Self {
            media: Media::Memory(memory),
            state: CartridgeState::reset_state(),
        }
    }

    /// Whether this is a media board of [`Self::retained`].
    #[must_use]
    pub const fn is_retained(&self) -> bool {
        matches!(self.media, Media::Memory(_))
    }

    /// The `315-5881` of the board and its work RAM.
    #[must_use]
    pub fn cipher(&self) -> Option<&CipherPort> {
        match &self.media {
            Media::Board { cipher, .. } => cipher.as_deref(),
            _ => None,
        }
    }

    pub fn cipher_mut(&mut self) -> Option<&mut CipherPort> {
        match &mut self.media {
            Media::Board { cipher, .. } => cipher.as_deref_mut(),
            _ => None,
        }
    }

    /// Whether the host can read through the PIO port.
    ///
    /// # Errors
    /// Returns what the descriptor says about a device that has no model here.
    pub const fn check_pio_access(&self) -> Result<(), G1Error> {
        match &self.media {
            Media::Board { .. } => Ok(()),
            _ => self.descriptor().check_pio_access(),
        }
    }

    /// Whether the host can read by DMA.
    ///
    /// # Errors
    /// Returns what the descriptor says about a device that has no model here.
    pub const fn check_dma_access(&self) -> Result<(), G1Error> {
        match &self.media {
            Media::Board { .. } => Ok(()),
            _ => self.descriptor().check_dma_access(),
        }
    }

    /// The level of a mailbox register with nothing at work on the other side.
    fn mailbox(&self, offset: u16) -> Option<u16> {
        (self.is_retained() && (REG_MAILBOX_FIRST..=REG_MAILBOX_LAST).contains(&offset))
            .then_some(0xFFFF)
    }

    /// Reset latches, serial pins and open transfers.
    ///
    /// If a G1 DMA transfer was open at reset, it is cleanly aborted and
    /// `state().aborted_on_reset()` records that an active transfer was halted
    /// (`plan.md` §5 M3).
    pub fn reset(&mut self) {
        if let Some(cipher) = self.cipher_mut() {
            cipher.reset();
        }
        let was_busy = self.state.dma_busy;
        self.state = CartridgeState::reset_state();
        if was_busy {
            self.state.flags |= FLAG_ABORTED_ON_RESET;
        }
    }

    #[must_use]
    pub const fn descriptor(&self) -> CartridgeDescriptor {
        match &self.media {
            Media::Linear(image) => image.descriptor(),
            Media::Board {
                cipher: Some(_), ..
            } => CartridgeDescriptor::m2(
                ProtectionDevice::Sega315_5881,
                ProtectionDevice::Sega315_5881,
                ProtectionMaterial::VerifiedLocal,
            ),
            Media::Board { cipher: None, .. } => CartridgeDescriptor::m2(
                ProtectionDevice::None,
                ProtectionDevice::None,
                ProtectionMaterial::NotRequired,
            ),
            Media::Memory(_) => CartridgeDescriptor::plain(),
        }
    }

    #[must_use]
    pub const fn state(&self) -> &CartridgeState {
        &self.state
    }

    #[must_use]
    pub const fn save_state(&self) -> CartridgeState {
        self.state
    }

    /// Validate and restore POD state without altering live state on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` fails validation.
    pub const fn load_state(&mut self, state: CartridgeState) -> Result<(), StateError> {
        if let Err(err) = state.validate() {
            return Err(err);
        }
        self.state = state;
        Ok(())
    }

    /// Set the cartridge ID serial return pin level (sampled on `+0x7C` bit 15).
    pub const fn set_cart_id_return(&mut self, high: bool) {
        self.state.cart_id_in_high = high;
    }

    /// Assert or release the external board IRQ line independently of Holly G1
    /// DMA completion (`README.md` §4).
    pub const fn set_ext_irq(&mut self, pending: bool) {
        if pending {
            self.state.flags |= FLAG_EXT_IRQ;
        } else {
            self.state.flags &= !FLAG_EXT_IRQ;
        }
    }

    /// Clear Holly G1 DMA completion interrupt (normal status bit 14) without
    /// clearing the external board IRQ line (`README.md` §4).
    pub const fn clear_dma_irq(&mut self) {
        self.state.flags &= !FLAG_DMA_IRQ;
    }

    /// Acknowledge latched completion/error flags when idle.
    pub const fn ack_dma_status(&mut self) {
        if !self.state.dma_busy {
            self.state.dma_completed = false;
            self.state.dma_error = G1Error::None;
            self.state.flags &= !FLAG_DMA_IRQ;
        }
    }

    /// Current G1 DMA destination address (`GDSTARD`).
    #[must_use]
    pub const fn gdstard(&self) -> u32 {
        self.state.dma_dest
    }

    /// Cumulative bytes committed by the current/last G1 DMA (`GDLEND`).
    #[must_use]
    pub const fn gdlend(&self) -> u32 {
        self.state.dma_transferred
    }

    /// Board DMA byte budget implied by `+0x14` (`dma_board_blocks * 32`).
    #[must_use]
    pub const fn board_dma_budget_bytes(&self) -> u32 {
        (self.state.dma_board_blocks as u32) * Self::unit_bytes_u32()
    }

    #[must_use]
    pub const fn is_dma_busy(&self) -> bool {
        self.state.dma_busy
    }

    #[must_use]
    pub const fn dma_completed(&self) -> bool {
        self.state.dma_completed
    }

    #[must_use]
    pub const fn dma_irq_pending(&self) -> bool {
        self.state.dma_irq_pending()
    }

    #[must_use]
    pub const fn ext_irq_pending(&self) -> bool {
        self.state.ext_irq_pending()
    }

    #[must_use]
    pub const fn dma_error(&self) -> G1Error {
        self.state.dma_error
    }

    #[must_use]
    pub const fn next_dma_deadline(&self) -> Option<u64> {
        if self.state.dma_busy {
            Some(self.state.dma_unit_deadline)
        } else {
            None
        }
    }

    /// Write a 16-bit G1 board port at offset relative to `0x005F_7000`.
    ///
    /// Returns `true` if `offset` maps to a known cartridge board register. The
    /// ROM ignores a write to the data port, and a `315-5881` takes it. The PIO
    /// latch advances as it does for a read.
    pub fn write_reg(&mut self, offset: u16, value: u16) -> bool {
        match offset {
            REG_PIO_ADDR_HI => {
                self.state.pio_addr =
                    (self.state.pio_addr & 0x0000_FFFF) | (u32::from(value) << 16);
                true
            }
            REG_PIO_ADDR_LO => {
                self.state.pio_addr = (self.state.pio_addr & 0xFFFF_0000) | u32::from(value);
                true
            }
            REG_DMA_ADDR_HI => {
                self.state.dma_addr =
                    (self.state.dma_addr & 0x0000_FFFF) | (u32::from(value) << 16);
                true
            }
            REG_DMA_ADDR_LO => {
                self.state.dma_addr = (self.state.dma_addr & 0xFFFF_0000) | u32::from(value);
                true
            }
            REG_DMA_COUNT => {
                self.state.dma_board_blocks = value;
                true
            }
            REG_CART_ID_OUT => {
                self.state.cart_id_out = value & CART_ID_OUT_MASK;
                true
            }
            REG_PIO_DATA => {
                let latch = self.state.pio_addr;
                if latch & DMA_ENDPOINT_BIT != 0
                    && let Some(cipher) = self.cipher_mut()
                {
                    cipher.write(latch, value);
                }
                self.advance_pio();
                true
            }
            _ => false,
        }
    }

    /// Guest 16-bit read of a G1 board port at offset relative to `0x005F_7000`.
    ///
    /// Reading `+0x08` (`REG_PIO_DATA`) advances `pio_addr` by `+2` when bit 31
    /// is set and keeps `pio_addr` stationary in fixed mode. Protected profiles
    /// without a device model return their typed [`G1Error`] without substituting
    /// raw bytes.
    ///
    /// # Errors
    /// Returns [`G1Error`] if `+0x08` requires a missing, mismatched,
    /// readout-only, or unimplemented protection device.
    pub fn read_reg(&mut self, offset: u16) -> Result<Option<u16>, G1Error> {
        match offset {
            REG_PIO_ADDR_HI => Ok(Some(Self::hi16(self.state.pio_addr))),
            REG_PIO_ADDR_LO => Ok(Some(Self::lo16(self.state.pio_addr))),
            REG_PIO_DATA => self.read_pio().map(Some),
            REG_DMA_ADDR_HI => Ok(Some(Self::hi16(self.state.dma_addr))),
            REG_DMA_ADDR_LO => Ok(Some(Self::lo16(self.state.dma_addr))),
            REG_DMA_COUNT => Ok(Some(self.state.dma_board_blocks)),
            REG_CART_ID_OUT => Ok(Some(self.state.cart_id_out)),
            REG_CART_ID_IN => Ok(Some(if self.state.cart_id_in_high {
                CART_ID_RETURN_BIT
            } else {
                0
            })),
            _ => Ok(self.mailbox(offset)),
        }
    }

    /// Guest 16-bit LE PIO read at `+0x08`.
    ///
    /// When `pio_addr` bit 31 is set, increments the low offset bits by `2`
    /// while preserving the upper mode bits. When bit 31 is clear (fixed mode),
    /// `pio_addr` remains unchanged.
    ///
    /// # Errors
    /// Returns a protection [`G1Error`] on protected profiles without an
    /// active authorized device model.
    pub fn read_pio(&mut self) -> Result<u16, G1Error> {
        self.check_pio_access()?;
        let latch = self.state.pio_addr;
        let word = match &mut self.media {
            Media::Board {
                board,
                cipher: Some(cipher),
            } if latch & DMA_ENDPOINT_BIT != 0 => cipher.read(board, latch),
            _ => self.peek_pio_word(),
        };
        self.finish_pio();
        Ok(word)
    }

    pub(crate) fn finish_pio(&mut self) {
        self.state.pio_word_count = self.state.pio_word_count.saturating_add(1);
        self.advance_pio();
    }

    pub(crate) const fn advance_pio(&mut self) {
        if self.state.pio_advancing() {
            let mode = self.state.pio_addr & !CART_OFFSET_MASK;
            let next = (self.state.pio_addr & CART_OFFSET_MASK).wrapping_add(2) & CART_OFFSET_MASK;
            self.state.pio_addr = mode | next;
        }
    }

    /// Strictly side-effect-free debugger peek of any G1 board register.
    ///
    /// Never advances `pio_addr`, never increments `pio_word_count` and never
    /// alters serial ID pins (`plan.md` §5 M1).
    #[must_use]
    pub fn peek_reg(&self, offset: u16) -> Option<u16> {
        match offset {
            REG_PIO_ADDR_HI => Some(Self::hi16(self.state.pio_addr)),
            REG_PIO_ADDR_LO => Some(Self::lo16(self.state.pio_addr)),
            REG_PIO_DATA => {
                if self.check_pio_access().is_ok() {
                    Some(self.peek_pio_word())
                } else {
                    None
                }
            }
            REG_DMA_ADDR_HI => Some(Self::hi16(self.state.dma_addr)),
            REG_DMA_ADDR_LO => Some(Self::lo16(self.state.dma_addr)),
            REG_DMA_COUNT => Some(self.state.dma_board_blocks),
            REG_CART_ID_OUT => Some(self.state.cart_id_out),
            REG_CART_ID_IN => Some(if self.state.cart_id_in_high {
                CART_ID_RETURN_BIT
            } else {
                0
            }),
            _ => self.mailbox(offset),
        }
    }

    /// Side-effect-free peek of the 16-bit LE word at the current PIO latch.
    #[must_use]
    pub fn peek_pio_word(&self) -> u16 {
        let addr = self.effective_pio_offset();
        match &self.media {
            Media::Linear(image) => image.read_u16_le(u64::from(addr)),
            Media::Board {
                board,
                cipher: Some(cipher),
            } if self.state.pio_addr & DMA_ENDPOINT_BIT != 0 => {
                cipher.peek(board, self.state.pio_addr)
            }
            Media::Board { board, .. } => self.board_word(board, self.state.pio_addr, addr),
            Media::Memory(memory) => memory.word(addr),
        }
    }

    /// Side-effect-free peek of bytes at `dma_addr + delta` without advancing
    /// the DMA latch.
    pub fn peek_dma_bytes(&self, delta: u32, dst: &mut [u8]) {
        self.read_dma_source(delta, dst);
    }

    /// Effective byte offset resolved from `pio_addr` (including M2 stack bit
    /// 28; `README.md` §4).
    #[must_use]
    pub const fn effective_pio_offset(&self) -> u32 {
        self.state.pio_addr & CART_OFFSET_MASK
    }

    /// Effective byte offset resolved from `dma_addr`.
    #[must_use]
    pub const fn effective_dma_offset(&self) -> u32 {
        self.state.dma_addr & CART_OFFSET_MASK
    }

    /// Start a Holly G1 DMA transfer at `now` (Arcade ticks).
    ///
    /// Checks protection-device profile first so protected M1/M2/M4 sets fail
    /// with an explicit typed error rather than substituting raw ROM bytes.
    /// Zero-length requests complete immediately and raise the DMA IRQ.
    ///
    /// # Errors
    /// Returns [`G1Error::AlreadyBusy`], a protection-device [`G1Error`],
    /// [`G1Error::ReverseDirection`], [`G1Error::ProtectionViolation`], or
    /// [`G1Error::TickOverflow`].
    pub fn start_dma(&mut self, now: u64, req: G1DmaRequest) -> Result<(), G1Error> {
        if self.state.dma_busy {
            return Err(G1Error::AlreadyBusy);
        }
        if let Err(err) = self.check_dma_access() {
            self.state.dma_completed = false;
            self.state.dma_error = err;
            return Err(err);
        }
        self.begin_dma(now, req)
    }

    // Only the descriptor gate above or a qualified populated board may enter.
    pub(crate) fn begin_dma(&mut self, now: u64, req: G1DmaRequest) -> Result<(), G1Error> {
        if self.state.dma_busy {
            return Err(G1Error::AlreadyBusy);
        }
        if req.direction != G1Direction::FromCart {
            self.state.dma_completed = false;
            self.state.dma_error = G1Error::ReverseDirection;
            return Err(G1Error::ReverseDirection);
        }
        let (protect_enabled, protect_start, protect_end) = match req.allowed_range {
            Some((start, end)) if start <= end => (true, start, end),
            Some(_) => {
                self.state.dma_completed = false;
                self.state.dma_error = G1Error::ProtectionViolation;
                return Err(G1Error::ProtectionViolation);
            }
            None => (false, 0, 0),
        };

        self.state.dma_dest = req.dest;
        self.state.dma_transferred = 0;
        self.state.dma_error = G1Error::None;
        self.state.flags &= !FLAG_ABORTED_ON_RESET;
        if protect_enabled {
            self.state.flags |= FLAG_DMA_PROTECT;
        } else {
            self.state.flags &= !FLAG_DMA_PROTECT;
        }
        self.state.dma_protect_start = protect_start;
        self.state.dma_protect_end = protect_end;

        if req.length == 0 {
            self.state.dma_busy = false;
            self.state.dma_remaining = 0;
            self.state.dma_unit_deadline = 0;
            self.state.dma_completed = true;
            self.state.flags |= FLAG_DMA_IRQ;
            return Ok(());
        }

        let first_unit = req.length.min(Self::unit_bytes_u32());
        let deadline = now
            .checked_add(u64::from(first_unit) * G1_TICKS_PER_BYTE)
            .ok_or(G1Error::TickOverflow)?;

        self.state.dma_busy = true;
        self.state.dma_completed = false;
        self.state.flags &= !FLAG_DMA_IRQ;
        self.state.dma_remaining = req.length;
        self.state.dma_unit_deadline = deadline;
        Ok(())
    }

    /// Side-effect-free readiness poll at `now`. Never consumes cartridge data.
    #[must_use]
    pub const fn poll_dma(&self, now: u64) -> G1Poll {
        if !self.state.dma_busy {
            if !matches!(self.state.dma_error, G1Error::None) {
                return G1Poll::Error(self.state.dma_error);
            }
            if self.state.dma_completed {
                return G1Poll::Completed;
            }
            return G1Poll::Idle;
        }
        if now < self.state.dma_unit_deadline {
            return G1Poll::Pending {
                next_deadline: self.state.dma_unit_deadline,
            };
        }
        let unit_len = self.next_unit_len();
        if !self.unit_within_protection(self.state.dma_dest, unit_len) {
            return G1Poll::Error(G1Error::ProtectionViolation);
        }
        G1Poll::Ready {
            dest: self.state.dma_dest,
            len: unit_len as usize,
            is_final: self.state.dma_remaining == unit_len,
        }
    }

    /// Commit one ready G1 DMA unit (32-byte aligned burst or 1..=31 byte final
    /// tail) into `out`.
    ///
    /// In advancing mode (`dma_addr` bit 31 = 1), `dma_addr` advances by
    /// `unit_len`. In fixed mode (bit 31 = 0), every 16-bit word repeats the
    /// word at `dma_addr` without advancing `dma_addr`.
    ///
    /// # Errors
    /// Returns [`G1Error::NotReady`], [`G1Error::BufferTooSmall`],
    /// [`G1Error::ProtectionViolation`], or [`G1Error::TickOverflow`].
    pub fn commit_dma_unit(&mut self, now: u64, out: &mut [u8]) -> Result<G1Commit, G1Error> {
        let (length, deadline) = self.prepare_unit(now, out.len())?;
        self.read_dma_source(0, &mut out[..length as usize]);
        Ok(self.finish_unit(length, deadline))
    }

    pub(crate) fn prepare_unit(
        &mut self,
        now: u64,
        capacity: usize,
    ) -> Result<(u32, u64), G1Error> {
        if !self.state.dma_busy || now < self.state.dma_unit_deadline {
            return Err(G1Error::NotReady);
        }
        let unit_len = self.next_unit_len();
        let unit_usize = unit_len as usize;
        if capacity < unit_usize {
            return Err(G1Error::BufferTooSmall);
        }
        if !self.unit_within_protection(self.state.dma_dest, unit_len) {
            self.state.dma_busy = false;
            self.state.dma_remaining = 0;
            self.state.dma_unit_deadline = 0;
            self.state.dma_completed = false;
            self.state.dma_error = G1Error::ProtectionViolation;
            return Err(G1Error::ProtectionViolation);
        }

        let remaining_after = self.state.dma_remaining - unit_len;
        let next_deadline = if remaining_after == 0 {
            0
        } else {
            let next_len = remaining_after.min(Self::unit_bytes_u32());
            now.checked_add(u64::from(next_len) * G1_TICKS_PER_BYTE)
                .ok_or(G1Error::TickOverflow)?
        };

        Ok((unit_len, next_deadline))
    }

    pub(crate) fn finish_unit(&mut self, unit_len: u32, next_deadline: u64) -> G1Commit {
        let remaining_after = self.state.dma_remaining - unit_len;
        let dest = self.state.dma_dest;

        if self.state.dma_advancing() {
            let mode = self.state.dma_addr & !CART_OFFSET_MASK;
            let next =
                (self.state.dma_addr & CART_OFFSET_MASK).wrapping_add(unit_len) & CART_OFFSET_MASK;
            self.state.dma_addr = mode | next;
        }

        self.state.dma_dest = self.state.dma_dest.wrapping_add(unit_len);
        self.state.dma_transferred = self.state.dma_transferred.saturating_add(unit_len);
        self.state.dma_remaining = remaining_after;

        let completed = remaining_after == 0;
        if completed {
            self.state.dma_busy = false;
            self.state.dma_completed = true;
            self.state.dma_unit_deadline = 0;
            self.state.flags |= FLAG_DMA_IRQ;
        } else {
            self.state.dma_unit_deadline = next_deadline;
        }

        G1Commit {
            dest,
            len: unit_len as usize,
            completed,
            dma_irq_raised: completed,
        }
    }

    /// Cancel an active G1 DMA transfer (`GDEN` cleared while busy) without
    /// altering already-committed progress or raising completion IRQ.
    pub const fn cancel_dma(&mut self) {
        if self.state.dma_busy {
            self.state.dma_busy = false;
            self.state.dma_remaining = 0;
            self.state.dma_unit_deadline = 0;
            self.state.dma_completed = false;
        }
    }

    fn read_dma_source(&self, delta: u32, dst: &mut [u8]) {
        if dst.is_empty() {
            return;
        }
        let base = self.effective_dma_offset();
        if self.state.dma_advancing() {
            match &self.media {
                Media::Linear(image) => {
                    image.read_slice(u64::from(base).saturating_add(u64::from(delta)), dst);
                }
                Media::Board { board, .. } => {
                    for (at, slot) in (base.wrapping_add(delta)..).zip(dst) {
                        *slot = self.board_byte(board, self.state.dma_addr, at);
                    }
                }
                Media::Memory(memory) => {
                    for (at, slot) in (base.wrapping_add(delta)..).zip(dst) {
                        *slot = memory.byte(at);
                    }
                }
            }
        } else {
            // Fixed-address mode repeats the 16-bit LE word at `base`.
            let word = match &self.media {
                Media::Linear(image) => image.read_u16_le(u64::from(base)),
                Media::Board { board, .. } => self.board_word(board, self.state.dma_addr, base),
                Media::Memory(memory) => memory.word(base),
            }
            .to_le_bytes();
            for (i, slot) in dst.iter_mut().enumerate() {
                *slot = word[(i + (delta as usize & 1)) & 1];
            }
        }
    }

    /// ROM byte of a board for an access whose address latch holds `latch`. The
    /// PIO latch selects the bank size for both hosts.
    fn board_byte(&self, board: &Board, latch: u32, offset: u32) -> u8 {
        if latch & DMA_ENDPOINT_BIT == 0 {
            board.byte(offset, self.state.pio_addr)
        } else {
            0xff
        }
    }

    fn board_word(&self, board: &Board, latch: u32, offset: u32) -> u16 {
        u16::from_le_bytes([
            self.board_byte(board, latch, offset),
            self.board_byte(board, latch, offset.wrapping_add(1)),
        ])
    }

    const fn unit_bytes_u32() -> u32 {
        32
    }

    const fn lo16(value: u32) -> u16 {
        let [b0, b1, _, _] = value.to_le_bytes();
        u16::from_le_bytes([b0, b1])
    }

    const fn hi16(value: u32) -> u16 {
        let [_, _, b2, b3] = value.to_le_bytes();
        u16::from_le_bytes([b2, b3])
    }

    const fn next_unit_len(&self) -> u32 {
        let max_unit = Self::unit_bytes_u32();
        if self.state.dma_remaining < max_unit {
            self.state.dma_remaining
        } else {
            max_unit
        }
    }

    const fn unit_within_protection(&self, dest: u32, len: u32) -> bool {
        if !self.state.dma_protect_enabled() {
            return true;
        }
        let Some(end) = dest.checked_add(len) else {
            return false;
        };
        dest >= self.state.dma_protect_start && end <= self.state.dma_protect_end
    }
}
