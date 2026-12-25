// SPDX-License-Identifier: MPL-2.0
//! Vector loads and stores: rows 50 and 58, and the moves between a scalar
//! register and a vector register. All rules are `hardware-verified` \[2]
//! (`op_vector_loads.rs`, `op_vector_stores.rs`, `op_mfc2_mtc2.rs`).
//!
//! A vector register is addressed here as 16 bytes, byte 0 being the upper
//! half of element 0. `e` is the byte index of the instruction, 0 to 15.
//!
//! - Data memory addresses need no alignment and wrap after 4 KiB.
//! - The plain forms (byte, short, long, double) and the quad pair start at
//!   byte `e`. A load stops at byte 15 of the register. A store continues at
//!   byte 0.
//! - Quad covers the bytes from the address to the end of its 16-byte
//!   memory block, rest covers the bytes of the block before the address.
//!   The two together move 16 bytes at any alignment.
//! - The other forms work in a window of 16 bytes that begins at the address
//!   rounded down to 8 bytes; positions past its end continue at its start.

use crate::{LoadStore as Form, MEMORY_BYTES, Vector, VectorUnit, move_element, offset, vt};

/// The data memory or the instruction memory.
pub type Memory = [u8; MEMORY_BYTES];

/// Bytes of a vector register.
const BYTES: usize = 16;

/// Reads `N` bytes from any address, wrapping at the end.
pub fn read<const N: usize>(memory: &Memory, address: u32) -> [u8; N] {
    let start = address as usize % MEMORY_BYTES;
    memory[start..]
        .first_chunk()
        .copied()
        .unwrap_or_else(|| core::array::from_fn(|index| memory[(start + index) % MEMORY_BYTES]))
}

/// Writes `N` bytes at any address, wrapping at the end.
pub fn write<const N: usize>(memory: &mut Memory, address: u32, value: [u8; N]) {
    let start = address as usize % MEMORY_BYTES;
    if let Some(place) = memory[start..].first_chunk_mut() {
        *place = value;
        return;
    }
    for (index, byte) in value.into_iter().enumerate() {
        memory[(start + index) % MEMORY_BYTES] = byte;
    }
}

/// One byte of a vector register; `index` wraps at 16.
fn byte(vector: &Vector, index: usize) -> u8 {
    vector[index / 2 % 8].to_be_bytes()[index % 2]
}

/// The bytes of a vector register in the order of [`byte`].
fn bytes(vector: &Vector) -> [u8; BYTES] {
    let mut bytes = [0; BYTES];
    for (pair, element) in bytes.chunks_exact_mut(2).zip(vector) {
        pair.copy_from_slice(&element.to_be_bytes());
    }
    bytes
}

/// The vector register with these bytes.
fn elements(bytes: &[u8; BYTES]) -> Vector {
    core::array::from_fn(|index| u16::from_be_bytes([bytes[2 * index], bytes[2 * index + 1]]))
}

/// Replaces one byte of a vector register; `index` is below 16.
fn set_byte(vector: &mut Vector, index: usize, value: u8) {
    let mut pair = vector[index / 2].to_be_bytes();
    pair[index % 2] = value;
    vector[index / 2] = u16::from_be_bytes(pair);
}

/// Base-2 logarithm of the unit of the offset field.
const fn scale(form: Form) -> u32 {
    match form {
        Form::Byte => 0,
        Form::Short => 1,
        Form::Long => 2,
        Form::Double | Form::Packed | Form::UnsignedPacked => 3,
        Form::Quad | Form::Rest | Form::Half | Form::Fourth | Form::Wrap | Form::Transpose => 4,
    }
}

/// Data memory address of a vector load or store; `base` is the scalar
/// register that the instruction names.
const fn address(form: Form, word: u32, base: u32) -> usize {
    base.wrapping_add((offset(word) << scale(form)) as u32) as usize % MEMORY_BYTES
}

/// The 16-byte window of the packed, half, fourth, wrap and transpose forms.
#[derive(Clone, Copy)]
struct Window {
    start: usize,
    /// Position of the address in the window, 0 to 7.
    skew: usize,
}

impl Window {
    const fn new(address: usize) -> Self {
        Self {
            start: address & !7,
            skew: address & 7,
        }
    }

    /// Memory index of a position counted from the address.
    const fn at(self, position: usize) -> usize {
        (self.start + (self.skew + position) % BYTES) % MEMORY_BYTES
    }
}

/// Executes one vector load.
pub fn load(unit: &mut VectorUnit, memory: &Memory, form: Form, word: u32, base: u32) {
    let address = address(form, word, base);
    let e = move_element(word) as usize;
    let window = Window::new(address);
    let register = &mut unit.registers[vt(word) as usize];
    // Bytes `first..` of the register from consecutive memory bytes.
    let mut run = |first: usize, from: usize, count: usize| {
        let count = count.min(BYTES.saturating_sub(first));
        if count == 0 {
            // `first` can be past the end.
            return;
        }
        if let Some(source) = memory.get(from..from + count) {
            let mut bytes = bytes(register);
            bytes[first..first + count].copy_from_slice(source);
            *register = elements(&bytes);
            return;
        }
        for index in 0..count {
            set_byte(
                register,
                first + index,
                memory[(from + index) % MEMORY_BYTES],
            );
        }
    };
    // Whole elements from single bytes, `step` positions apart.
    let unpack = |step: usize, shift: u32| -> Vector {
        core::array::from_fn(|index| {
            u16::from(memory[window.at(BYTES - e + index * step)]) << shift
        })
    };
    match form {
        Form::Byte | Form::Short | Form::Long | Form::Double => run(e, address, 1 << scale(form)),
        Form::Quad => run(e, address, BYTES - address % BYTES),
        Form::Rest => {
            let before = address % BYTES;
            run(e + BYTES - before, address - before, before);
        }
        Form::Packed => *register = unpack(1, 8),
        Form::UnsignedPacked => *register = unpack(1, 7),
        Form::Half => *register = unpack(2, 7),
        Form::Fourth => {
            // Two groups of four elements. The positions differ from a plain
            // spacing of four when `e` is not zero.
            let position = [0, 4, 8, 12, 8, 12, 0, 4];
            let mut elements: Vector = core::array::from_fn(|index| {
                u16::from(memory[window.at(BYTES + position[index] - e)]) << 7
            });
            elements[0] = u16::from(memory[window.at(e)]) << 7;
            for index in e..BYTES.min(e + 8) {
                set_byte(register, index, byte(&elements, index));
            }
        }
        // No effect.
        Form::Wrap => {}
        Form::Transpose => load_transposed(unit, memory, word, address),
    }
}

/// `LTV`: one element to each register of a group of eight, along a
/// diagonal that starts at register `e / 2` of the group.
fn load_transposed(unit: &mut VectorUnit, memory: &Memory, word: u32, address: usize) {
    let e = move_element(word) as usize;
    let group = vt(word) as usize & !7;
    let start = address & !7;
    for index in 0..BYTES {
        let register = group + (e / 2 + index / 2) % 8;
        let from = start + ((address & 8) + e + index) % BYTES;
        let value = memory[from % MEMORY_BYTES];
        set_byte(&mut unit.registers[register], index, value);
    }
}

/// Source elements of `SFV` for each `e`. Values of `e` without a row store
/// zeros.
const fn fourth_sources(e: usize) -> Option<[usize; 4]> {
    match e {
        0 | 15 => Some([0, 1, 2, 3]),
        1 => Some([6, 7, 4, 5]),
        4 => Some([1, 2, 3, 0]),
        5 => Some([7, 4, 5, 6]),
        8 => Some([4, 5, 6, 7]),
        11 => Some([3, 0, 1, 2]),
        12 => Some([5, 6, 7, 4]),
        _ => None,
    }
}

/// Executes one vector store.
pub fn store(unit: &VectorUnit, memory: &mut Memory, form: Form, word: u32, base: u32) {
    let address = address(form, word, base);
    let e = move_element(word) as usize;
    let window = Window::new(address);
    let register = &unit.registers[vt(word) as usize];
    let mut run = |first: usize, to: usize, count: usize| {
        if let (Some(target), Some(source)) = (
            memory.get_mut(to..to + count),
            bytes(register).get(first..first + count),
        ) {
            target.copy_from_slice(source);
            return;
        }
        for index in 0..count {
            memory[(to + index) % MEMORY_BYTES] = byte(register, first + index);
        }
    };
    match form {
        Form::Byte | Form::Short | Form::Long | Form::Double => run(e, address, 1 << scale(form)),
        Form::Quad => run(e, address, BYTES - address % BYTES),
        Form::Rest => {
            let before = address % BYTES;
            run(e + BYTES - before, address - before, before);
        }
        Form::Packed | Form::UnsignedPacked => {
            // The upper eight positions use the shift of the other form.
            for index in 0..8 {
                let upper = (e + index) & 8 != 0;
                let shift = if upper == (form == Form::Packed) {
                    7
                } else {
                    8
                };
                memory[(address + index) % MEMORY_BYTES] =
                    (register[(e + index) % 8] >> shift) as u8;
            }
        }
        Form::Half => {
            for index in 0..8 {
                let first = e + 2 * index;
                let value = u16::from_be_bytes([byte(register, first), byte(register, first + 1)]);
                memory[window.at(2 * index)] = (value >> 7) as u8;
            }
        }
        Form::Fourth => {
            let sources = fourth_sources(e);
            for index in 0..4 {
                memory[window.at(4 * index)] =
                    sources.map_or(0, |from| (register[from[index]] >> 7) as u8);
            }
        }
        Form::Wrap => {
            for index in 0..BYTES {
                memory[window.at(index)] = byte(register, e + index);
            }
        }
        Form::Transpose => {
            let group = vt(word) as usize & !7;
            for index in 0..BYTES {
                let source = group + (index / 2 + e / 2) % 8;
                memory[window.at(index)] = byte(&unit.registers[source], index);
            }
        }
    }
}

/// `MFC2`: two bytes from byte `e` on, sign-extended. Byte 15 is followed by
/// byte 0.
pub fn move_from(vector: &Vector, e: usize) -> u32 {
    i16::from_be_bytes([byte(vector, e), byte(vector, e + 1)]) as u32
}

/// `MTC2`: the low half of `value` to the bytes from `e` on. With `e` = 15
/// the second byte is dropped.
pub fn move_to(vector: &mut Vector, e: usize, value: u32) {
    let [upper, lower] = (value as u16).to_be_bytes();
    set_byte(vector, e, upper);
    if e + 1 < BYTES {
        set_byte(vector, e + 1, lower);
    }
}
