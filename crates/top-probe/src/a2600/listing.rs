// SPDX-License-Identifier: MPL-2.0
//! What the three text listings (DASM, ACME report, 64tass) have in common:
//! rows at "listing addresses", labels found in those rows, and a way to tie a
//! symbol file to them so that each cartridge symbol learns its image offset.
//! The Atari 5200 importers pair DASM files the same way, with their own
//! cartridge [`Window`].

use super::{BUS_MASK, Place, source::RawRow};
use alloc::{collections::BTreeMap, string::String, vec::Vec};

/// The lowest listing address that can hold cartridge bytes. Lower addresses are
/// the console's own registers and RAM, never an image offset.
const CART_BASE: u32 = 0x1000;
/// Low address bits that a bank base never changes, for telling same-named
/// locals apart: no cartridge scheme puts a bank at an address that is not a
/// multiple of 1 KiB.
const BANK_ALIGN_MASK: u32 = 0x3ff;

/// Where one console's cartridge is on its bus, for pairing.
#[derive(Clone, Copy)]
pub(crate) struct Window {
    /// The address lines the console decodes.
    pub bus_mask: u32,
    /// The lowest listing address that can hold cartridge bytes.
    pub cart_base: u32,
    /// Whether a bus address selects the cartridge.
    pub in_cart: fn(u32) -> bool,
}

const A2600: Window = Window {
    bus_mask: BUS_MASK,
    cart_base: CART_BASE,
    in_cart: |address| address & super::WINDOW != 0,
};

/// Paired symbols and rows: bus address and image offset of each.
pub(crate) struct Paired {
    pub symbols: Vec<(String, u32, Option<u32>)>,
    pub rows: Vec<PairedRow>,
    /// Cartridge symbols the listing does not mention.
    pub missing: usize,
}

pub(crate) struct PairedRow {
    pub file: String,
    pub line: u32,
    pub bus: u32,
    pub image: Option<u32>,
    pub len: u32,
}

pub(crate) struct ListedRow {
    pub file: usize,
    pub line: u32,
    /// Address the listing prints: the program counter before any relocation.
    pub real: u32,
    /// Address the program sees, when the listing prints it too.
    pub bus: Option<u32>,
    pub len: u32,
}

#[derive(Default)]
pub(crate) struct Listing {
    files: Vec<String>,
    ids: BTreeMap<String, usize>,
    pub rows: Vec<ListedRow>,
    labels: BTreeMap<String, Vec<(u32, Option<u32>)>>,
    /// Listing addresses where an origin directive moved the program counter.
    pub origins: Vec<u32>,
    /// The listing is of a program batari Basic generated.
    pub basic: bool,
}

/// A symbol a label file named, before the listing says where its byte lives.
pub(crate) struct Named {
    pub name: String,
    /// How the listing spells the label.
    pub key: String,
    pub bus: u32,
}

impl Listing {
    pub fn file_id(&mut self, name: &str) -> usize {
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        let id = self.files.len();
        self.ids.insert(name.into(), id);
        self.files.push(name.into());
        id
    }

    pub fn add_label(&mut self, key: &str, real: u32, bus: Option<u32>) {
        self.labels.entry(key.into()).or_default().push((real, bus));
    }

    /// The first byte of the image: the lowest cartridge address the program
    /// emits or starts at.
    fn base(&self, window: Window) -> Option<u32> {
        self.rows
            .iter()
            .map(|row| row.real)
            .chain(self.origins.iter().copied())
            .filter(|&real| real >= window.cart_base)
            .min()
    }

    /// The listing address of the label `key` that the symbol at `bus` names.
    fn find(&self, key: &str, bus: u32, window: Window) -> Option<u32> {
        let matching: Vec<&(u32, Option<u32>)> = self
            .labels
            .get(key)?
            .iter()
            .filter(|(_, listed)| listed.is_none_or(|listed| (listed ^ bus) & window.bus_mask == 0))
            .collect();
        match matching.as_slice() {
            [] => None,
            [only] => Some(only.0),
            // Same-named locals of several scopes: keep the one whose address
            // has the same position inside its bank.
            many => {
                let mut same = many
                    .iter()
                    .filter(|(real, _)| (real ^ bus) & BANK_ALIGN_MASK == 0);
                let only = same.next()?;
                same.next().is_none().then_some(only.0)
            }
        }
    }

    /// Place every symbol and turn the rows into source rows.
    ///
    /// Returns the placed symbols, the rows, and the number of cartridge
    /// symbols the listing did not mention.
    pub(super) fn place(self, named: Vec<Named>) -> (Vec<(String, Place)>, Vec<RawRow>, usize) {
        let paired = self.pair(named, A2600);
        let symbols = paired
            .symbols
            .into_iter()
            .map(|(name, bus, image)| (name, Place::new(bus, image)))
            .collect();
        let rows = paired
            .rows
            .into_iter()
            .map(|row| RawRow {
                file: row.file,
                line: row.line,
                place: Place::new(row.bus, row.image),
                len: row.len,
            })
            .collect();
        (symbols, rows, paired.missing)
    }

    /// Pair a symbol file's names and this listing's rows with image offsets.
    pub fn pair(self, named: Vec<Named>, window: Window) -> Paired {
        let base = self.base(window);
        let mut shifts = Vec::new();
        let mut missing = 0;
        let mut symbols = Vec::with_capacity(named.len());
        for symbol in named {
            let in_cart = (window.in_cart)(symbol.bus);
            let real = if in_cart {
                self.find(&symbol.key, symbol.bus, window)
            } else {
                None
            };
            if let Some(real) = real {
                shifts.push((real, symbol.bus.wrapping_sub(real)));
            } else if in_cart {
                missing += 1;
            }
            symbols.push((symbol.name, symbol.bus, image(real, base, window)));
        }
        shifts.sort_unstable();
        shifts.dedup_by_key(|shift| shift.0);
        let rows = self
            .rows
            .iter()
            .map(|row| {
                let bus = row.bus.unwrap_or_else(|| {
                    let at = shifts.partition_point(|&(real, _)| real <= row.real);
                    at.checked_sub(1)
                        .map_or(row.real, |at| row.real.wrapping_add(shifts[at].1))
                });
                PairedRow {
                    file: self.files[row.file].clone(),
                    line: row.line,
                    bus,
                    image: image(Some(row.real), base, window),
                    len: row.len,
                }
            })
            .collect();
        Paired {
            symbols,
            rows,
            missing,
        }
    }
}

/// The image offset of a listing address, if it can be one.
fn image(real: Option<u32>, base: Option<u32>, window: Window) -> Option<u32> {
    let real = real.filter(|&real| real >= window.cart_base)?;
    real.checked_sub(base?)
}
