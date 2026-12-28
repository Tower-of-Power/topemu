// SPDX-License-Identifier: MPL-2.0
//! A cartridge on the bus (lib.rs wiring note 6).

use alloc::{boxed::Box, vec::Vec};

use top_intv::{
    cartridge::{
        JlpConfig, MapDescription, MapError, RomSegment, Width, page_select,
        rom::{HOME_BANKS, Intellicart, select_bank},
    },
    jlp::{self, FlashOp, JlpScalars},
};
use top_state::{MemBlock, MemClass, MemId, Pod, file::Schema};

/// Instance path of the cartridge (ADR-0050 §3).
pub(crate) const SLOT_PATH: [u8; 4] = [4, 0, 0, 0];
/// Instance path of the JLP board inside the cartridge slot (ADR-0050 §3).
pub(crate) const JLP_PATH: [u8; 4] = [4, 1, 0, 0];

pub(crate) const JLP_SCHEMA: Schema<JlpScalars> = Schema {
    tag: *b"IVJL",
    version: 1,
    previous: None,
};

/// Joins the launch identity only when a JLP board is fitted, keeping non-JLP
/// launches bit-identical.
pub(crate) const JLP_WIRING: &[u8] =
    b"JLP; 8000x16 RAM, MPY/DIV/CRC16($AD52)/PRNG, 96-word flash rows, 8-row sectors, revision 1";

const RAM: MemId = MemId {
    path: SLOT_PATH,
    key: 1,
};
const JLP_RAM: MemId = MemId {
    path: JLP_PATH,
    key: 1,
};
const JLP_FLASH: MemId = MemId {
    path: JLP_PATH,
    key: 2,
};

/// A cartridge plugged into the slot.
pub struct Cartridge {
    kind: Kind,
    latches: Latches,
    /// Words that can change, high byte first: the RAM ranges of a map one
    /// after another, or the whole store of an Intellicart that has a window
    /// for writes.
    ram: Option<MemBlock>,
    /// JLP board scalars, present when `map.features.jlp.enabled()`.
    jlp: Option<JlpScalars>,
    /// JLP 16-bit RAM (`$8040..=$9F7F`), high byte first.
    jlp_ram: Option<MemBlock>,
    /// JLP non-volatile flash storage (`sectors * 768` words), high byte first.
    jlp_flash: Option<MemBlock>,
}

enum Kind {
    Mapped {
        map: MapDescription,
        /// ROM words, as the map's image offsets address them.
        image: Box<[u16]>,
    },
    Intellicart(Box<Intellicart>),
}

/// The bank and page registers of a cartridge. The ones a cartridge does not
/// have stay at their power-on value.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Latches {
    /// The selected page of each 4K segment. Page 0 at power-on (U-4309).
    #[id(1)]
    pages: [u8; 16],
    #[id(2)]
    banks: [u8; 32],
}

impl Latches {
    pub(crate) const COLD: Self = Self {
        pages: [0; 16],
        banks: HOME_BANKS,
    };
}

/// What of the latches a cartridge can change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LatchKind {
    None,
    Pages,
    Banks,
}

impl LatchKind {
    /// Whether a cartridge of this kind can hold these latches.
    pub(crate) fn allows(self, latches: &Latches) -> bool {
        let pages_free = self == Self::Pages;
        let banks_free = self == Self::Banks;
        (pages_free || latches.pages == Latches::COLD.pages)
            && (banks_free || latches.banks == Latches::COLD.banks)
            && latches.pages.iter().all(|page| *page < 16)
    }
}

fn range_len(start: u16, end: u16) -> usize {
    usize::from(end.saturating_sub(start)) + 1
}

fn segment_of(address: u16) -> usize {
    usize::from(address >> 12)
}

fn word(block: &MemBlock, index: usize) -> Option<u16> {
    let bytes = block.bytes().get(index * 2..index * 2 + 2)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

impl Cartridge {
    /// The same cartridge with its power-on contents. Non-volatile JLP flash
    /// keeps what the program wrote.
    #[must_use]
    pub(crate) fn replugged(&self) -> Self {
        let mut fresh = match &self.kind {
            Kind::Mapped { map, image } => {
                Self::new(map.clone(), image.clone()).expect("the map fitted before")
            }
            Kind::Intellicart(memory) => Self::from_intellicart((**memory).clone()),
        };
        if let Some(flash) = self.flash() {
            let loaded = fresh.load_flash(flash);
            debug_assert!(loaded, "fresh flash has the same length");
        }
        fresh
    }

    /// Builds a cartridge from a map and its image.
    ///
    /// # Errors
    /// Returns the map's first [`MapError`].
    pub fn new(map: MapDescription, image: Box<[u16]>) -> Result<Self, MapError> {
        map.validate(u32::try_from(image.len()).unwrap_or(u32::MAX))?;
        let words: usize = map
            .ram
            .iter()
            .map(|range| range_len(range.start, range.end))
            .sum();
        let jlp_cfg = map.features.jlp;
        let jlp = jlp_cfg.enabled().then(|| JlpScalars::cold(jlp_cfg));
        let jlp_ram = jlp_cfg
            .enabled()
            .then(|| MemBlock::new(JLP_RAM, MemClass::Volatile, jlp::RAM_BYTES));
        let flash_len = jlp_cfg.flash_bytes();
        let jlp_flash = (flash_len != 0).then(|| {
            let mut block = MemBlock::new(JLP_FLASH, MemClass::Durable, flash_len);
            let filled = block.fill(0, flash_len, 0xff);
            debug_assert!(filled, "flash fill covers the whole block");
            block
        });
        Ok(Self {
            kind: Kind::Mapped { map, image },
            latches: Latches::COLD,
            ram: (words != 0).then(|| MemBlock::new(RAM, MemClass::Volatile, words * 2)),
            jlp,
            jlp_ram,
            jlp_flash,
        })
    }

    /// Plugs in the memory of a `.rom` container.
    #[must_use]
    pub fn from_intellicart(memory: Intellicart) -> Self {
        let ram = memory.writable().then(|| {
            let base: Vec<u8> = memory
                .image()
                .iter()
                .flat_map(|word| word.to_be_bytes())
                .collect();
            MemBlock::media_backed(RAM, base.into_boxed_slice())
        });
        Self {
            kind: Kind::Intellicart(Box::new(memory)),
            latches: Latches::COLD,
            ram,
            jlp: None,
            jlp_ram: None,
            jlp_flash: None,
        }
    }

    /// The JLP board configuration of this cartridge.
    #[must_use]
    pub const fn jlp_config(&self) -> JlpConfig {
        match &self.kind {
            Kind::Mapped { map, .. } => map.features.jlp,
            Kind::Intellicart(_) => JlpConfig::NONE,
        }
    }

    /// Whether this cartridge carries a JLP board.
    #[must_use]
    pub const fn has_jlp(&self) -> bool {
        self.jlp.is_some()
    }

    /// Current non-volatile JLP flash image, if this cartridge allocates flash.
    #[must_use]
    pub fn flash(&self) -> Option<&[u8]> {
        self.jlp_flash.as_ref().map(MemBlock::bytes)
    }

    /// Length in bytes of the JLP flash image (`0` when no flash is allocated).
    #[must_use]
    pub fn flash_bytes(&self) -> usize {
        self.jlp_flash.as_ref().map_or(0, MemBlock::len)
    }

    /// Replaces the JLP flash contents with `bytes` if the cartridge has flash
    /// of that exact length. Returns `true` on success.
    pub fn load_flash(&mut self, bytes: &[u8]) -> bool {
        let Some(flash) = &mut self.jlp_flash else {
            return false;
        };
        if bytes.len() != flash.len() {
            return false;
        }
        flash.write(0, bytes)
    }

    /// Resets volatile JLP MCU registers on a console soft reset. Non-volatile
    /// flash keeps its contents (U-4315).
    pub fn reset(&mut self) {
        let config = self.jlp_config();
        if let Some(jlp) = &mut self.jlp {
            jlp.reset(config);
        }
    }

    /// Position in the image of the word that answers at `address` now. `None`
    /// for RAM, JLP registers, and where the cartridge does not answer. A word
    /// of an Intellicart keeps its position when the program can overwrite it.
    #[must_use]
    pub fn image_offset(&self, address: u16) -> Option<usize> {
        if let Some(jlp) = &self.jlp {
            let config = self.jlp_config();
            if jlp.ram_word(address).is_some() || jlp.peek(config, address).is_some() {
                return None;
            }
        }
        match &self.kind {
            Kind::Mapped { map, .. } => {
                if ram_slot(map, address).is_some() {
                    return None;
                }
                Some(self.rom_word(map, address)?.0)
            }
            Kind::Intellicart(memory) => {
                Some(usize::from(memory.read_slot(&self.latches.banks, address)?))
            }
        }
    }

    /// Image position and width mask of a mapped ROM word. The later run
    /// wins.
    fn rom_word(&self, map: &MapDescription, address: u16) -> Option<(usize, u16)> {
        let segment = map
            .rom
            .iter()
            .rev()
            .find(|segment| self.latches.opens(segment, address))?;
        let offset = usize::try_from(segment.image_offset).ok()?;
        let offset = offset + usize::from(address - segment.start);
        Some((offset, segment.width.mask()))
    }

    /// Index of the RAM word a write at `address` changes and the bits it
    /// keeps.
    pub(crate) fn ram_target(&self, address: u16) -> Option<(usize, u16)> {
        match &self.kind {
            Kind::Mapped { map, .. } => ram_slot(map, address),
            Kind::Intellicart(memory) => memory
                .write_slot(&self.latches.banks, address)
                .map(|(slot, mask)| (usize::from(slot), mask)),
        }
    }

    /// Whether a debugger poke at `address` targets writable cartridge or JLP RAM.
    pub(crate) fn is_ram(&self, address: u16) -> bool {
        self.ram_width(address).is_some()
    }

    /// Bit width of writable cartridge or JLP RAM at `address`, or `None` when
    /// `address` is ROM, a register or unmapped.
    pub(crate) fn ram_width(&self, address: u16) -> Option<u8> {
        if self
            .jlp
            .as_ref()
            .and_then(|jlp| jlp.ram_word(address))
            .is_some()
        {
            return Some(16);
        }
        let (_, mask) = self.ram_target(address)?;
        Some(match mask {
            0x00ff => 8,
            0x03ff => 10,
            _ => 16,
        })
    }

    /// Stores a word in RAM. Pages, banks and JLP registers stay as they are.
    pub(crate) fn store(&mut self, address: u16, data: u16) {
        if let (Some(index), Some(jlp_ram)) = (
            self.jlp.as_ref().and_then(|jlp| jlp.ram_word(address)),
            &mut self.jlp_ram,
        ) {
            let stored = jlp_ram.set16w(index, data);
            debug_assert!(stored, "the JLP RAM block covers every slot");
            return;
        }
        if let (Some((index, mask)), Some(ram)) = (self.ram_target(address), &mut self.ram) {
            let stored = ram.set16w(index, data & mask);
            debug_assert!(stored, "the block covers every slot");
        }
    }

    /// Side-effect-free read of the value the cartridge drives at `address`, if
    /// it answers. Does not advance the JLP PRNG register `$9FFE`.
    #[must_use]
    pub fn read(&self, address: u16) -> Option<u16> {
        if let Some(jlp) = &self.jlp {
            if let Some(index) = jlp.ram_word(address) {
                return word(self.jlp_ram.as_ref()?, index);
            }
            if let Some(value) = jlp.peek(self.jlp_config(), address) {
                return Some(value);
            }
        }
        self.read_backing(address)
    }

    /// Live processor read of the cartridge bus. Steps the JLP PRNG on `$9FFE`.
    #[must_use]
    pub fn bus_read(&mut self, address: u16) -> Option<u16> {
        let config = self.jlp_config();
        if let Some(jlp) = &mut self.jlp {
            if let Some(index) = jlp.ram_word(address) {
                return word(self.jlp_ram.as_ref()?, index);
            }
            if let Some(value) = jlp.read(config, address) {
                return Some(value);
            }
        }
        self.read_backing(address)
    }

    fn read_backing(&self, address: u16) -> Option<u16> {
        match &self.kind {
            Kind::Mapped { map, image } => {
                if let Some((index, _)) = ram_slot(map, address) {
                    return word(self.ram.as_ref()?, index);
                }
                let (offset, mask) = self.rom_word(map, address)?;
                Some(image.get(offset)? & mask)
            }
            Kind::Intellicart(memory) => {
                let slot = usize::from(memory.read_slot(&self.latches.banks, address)?);
                match &self.ram {
                    Some(store) => word(store, slot),
                    None => memory.image().get(slot).copied(),
                }
            }
        }
    }

    /// A processor write: JLP RAM/registers/flash, cartridge RAM, or a page or
    /// bank select.
    pub fn write(&mut self, address: u16, data: u16) {
        match &self.kind {
            Kind::Mapped { .. } => {
                if let Some(page) = page_select(address, data) {
                    self.latches.pages[segment_of(address)] = page;
                }
            }
            Kind::Intellicart(_) => select_bank(&mut self.latches.banks, address, data),
        }
        let config = self.jlp_config();
        if let Some(jlp) = &mut self.jlp {
            if let Some(index) = jlp.ram_word(address) {
                if let Some(jlp_ram) = &mut self.jlp_ram {
                    let stored = jlp_ram.set16w(index, data);
                    debug_assert!(stored, "the JLP RAM block covers every slot");
                }
                return;
            }
            let op = jlp.write(config, address, data);
            // Active accelerator writes do not fall through to underlying RAM.
            let active_accel =
                jlp.ram_enabled && (jlp::ACCEL_START..=jlp::ACCEL_END).contains(&address);
            if let Some(op) = op {
                self.execute_flash(op);
            }
            if active_accel {
                return;
            }
        }
        self.store(address, data);
    }

    fn execute_flash(&mut self, op: FlashOp) {
        let Some(flash) = &mut self.jlp_flash else {
            return;
        };
        match op {
            FlashOp::WriteRow { ram_word, row } => {
                let Some(jlp_ram) = &self.jlp_ram else {
                    return;
                };
                let flash_base = row * jlp::FLASH_ROW_WORDS;
                for offset in 0..jlp::FLASH_ROW_WORDS {
                    let Some(src) = word(jlp_ram, ram_word + offset) else {
                        break;
                    };
                    let Some(existing) = word(flash, flash_base + offset) else {
                        break;
                    };
                    let stored = flash.set16w(flash_base + offset, existing & src);
                    debug_assert!(stored, "validated flash row fits in block");
                }
            }
            FlashOp::ReadRow { ram_word, row } => {
                let Some(jlp_ram) = &mut self.jlp_ram else {
                    return;
                };
                let flash_base = row * jlp::FLASH_ROW_WORDS;
                for offset in 0..jlp::FLASH_ROW_WORDS {
                    let Some(src) = word(flash, flash_base + offset) else {
                        break;
                    };
                    let stored = jlp_ram.set16w(ram_word + offset, src);
                    debug_assert!(stored, "validated JLP RAM range fits in block");
                }
            }
            FlashOp::EraseSector { sector_first_row } => {
                let byte_offset = sector_first_row * jlp::FLASH_ROW_WORDS * 2;
                let erased = flash.fill(byte_offset, jlp::FLASH_SECTOR_BYTES, 0xff);
                debug_assert!(erased, "validated flash sector fits in block");
            }
        }
    }

    pub(crate) const fn latches(&self) -> Latches {
        self.latches
    }

    pub(crate) fn set_latches(&mut self, latches: Latches) {
        self.latches = latches;
    }

    pub(crate) const fn jlp(&self) -> Option<JlpScalars> {
        self.jlp
    }

    pub(crate) fn set_jlp(&mut self, scalars: Option<JlpScalars>) {
        if let (Some(slot), Some(scalars)) = (&mut self.jlp, scalars) {
            *slot = scalars;
        }
    }

    pub(crate) const fn latch_kind(&self) -> LatchKind {
        match self.kind {
            Kind::Mapped { .. } => LatchKind::Pages,
            Kind::Intellicart(_) => LatchKind::Banks,
        }
    }

    #[cfg(test)]
    pub(crate) const fn ram(&self) -> Option<&MemBlock> {
        self.ram.as_ref()
    }

    pub(crate) fn visit_blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        if let Some(block) = &self.ram {
            f(block);
        }
        if let Some(block) = &self.jlp_ram {
            f(block);
        }
        if let Some(block) = &self.jlp_flash {
            f(block);
        }
    }

    pub(crate) fn visit_blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if let Some(block) = &mut self.ram {
            f(block);
        }
        if let Some(block) = &mut self.jlp_ram {
            f(block);
        }
        if let Some(block) = &mut self.jlp_flash {
            f(block);
        }
    }

    /// The words the cartridge was launched with.
    pub(crate) fn image(&self) -> &[u16] {
        match &self.kind {
            Kind::Mapped { image, .. } => image,
            Kind::Intellicart(memory) => memory.image(),
        }
    }

    /// Gives `sink` everything besides the image that decides how the
    /// cartridge answers. Two different layouts never give the same bytes.
    pub(crate) fn describe(&self, mut sink: impl FnMut(&[u8])) {
        match &self.kind {
            Kind::Mapped { map, .. } => {
                sink(&[1]);
                sink(&(map.rom.len() as u64).to_be_bytes());
                for segment in &map.rom {
                    sink(&segment.image_offset.to_be_bytes());
                    sink(&segment.start.to_be_bytes());
                    sink(&segment.end.to_be_bytes());
                    let (paged, page) = segment.page.map_or((0, 0), |page| (1, page));
                    sink(&[width_tag(segment.width), paged, page]);
                }
                for range in &map.ram {
                    sink(&range.start.to_be_bytes());
                    sink(&range.end.to_be_bytes());
                    sink(&[width_tag(range.width)]);
                }
                if map.features.jlp.enabled() {
                    sink(&[0x4a, map.features.jlp.mode.tag()]);
                    sink(&map.features.jlp.flash_sectors.to_be_bytes());
                }
            }
            Kind::Intellicart(memory) => {
                sink(&[2]);
                sink(memory.attributes());
            }
        }
    }
}

const fn width_tag(width: Width) -> u8 {
    match width {
        Width::Eight => 8,
        Width::Ten => 10,
        Width::Sixteen => 16,
    }
}

/// Index of a cartridge RAM word and the bits it keeps, when `address` is
/// cartridge RAM. The later range wins.
fn ram_slot(map: &MapDescription, address: u16) -> Option<(usize, u16)> {
    let mut base = 0;
    let mut slot = None;
    for range in &map.ram {
        if (range.start..=range.end).contains(&address) {
            let index = base + usize::from(address - range.start);
            slot = Some((index, range.width.mask()));
        }
        base += range_len(range.start, range.end);
    }
    slot
}

impl Latches {
    fn opens(&self, segment: &RomSegment, address: u16) -> bool {
        // A paged run covers whole 4K segments, so the address names the
        // selector to compare with.
        let selected = segment
            .page
            .is_none_or(|page| page == self.pages[segment_of(address)]);
        selected && (segment.start..=segment.end).contains(&address)
    }
}
