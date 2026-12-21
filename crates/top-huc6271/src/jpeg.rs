// SPDX-License-Identifier: MPL-2.0
use top_state::{pod_enum, pod_struct};

use crate::{
    AC_CHROMA, AC_END_OF_BLOCK, AC_LUMA, COLUMNS, DC_CHROMA, DC_LUMA, DC_NULL_RUN, HuffmanTable,
    IDCT_BASIS, ZIGZAG,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Code {
    #[default]
    Dc,
    DcValue,
    Null,
    NullValue,
    Ac,
    AcValue,
}

pod_enum!(Code: u8 { Dc = 0, DcValue = 1, Null = 2, NullValue = 3, Ac = 4, AcValue = 5 });

#[derive(Clone, Copy)]
pub(crate) struct Jpeg {
    pub column: u8,
    pub block: u8,
    pub bit_count: u8,
    bits: u32,
    code: Code,
    symbol: u8,
    zigzag: u8,
    predictor: [i32; 3],
    coefficients: [i16; 64],
}

impl Default for Jpeg {
    fn default() -> Self {
        Self {
            column: 0,
            block: 0,
            bit_count: 0,
            bits: 0,
            code: Code::Dc,
            symbol: 0,
            zigzag: 0,
            predictor: [0; 3],
            coefficients: [0; 64],
        }
    }
}

pod_struct!(Jpeg {
    1 => column: u8, 2 => block: u8, 3 => bit_count: u8, 4 => bits: u32,
    5 => code: Code, 6 => symbol: u8, 7 => zigzag: u8, 8 => predictor: [i32; 3],
    9 => coefficients: [i16; 64],
});

pub(crate) enum Output {
    Samples {
        column: usize,
        block: usize,
        samples: [[u8; 8]; 8],
    },
    Null {
        start: usize,
        end: usize,
    },
}

impl Jpeg {
    pub fn valid(&self) -> bool {
        usize::from(self.column) <= COLUMNS
            && self.block < 6
            && self.bit_count <= 11
            && self.bits < 1 << self.bit_count
            && self.zigzag < 63
            && (self.code != Code::DcValue || self.symbol <= 9)
            && (self.code != Code::NullValue || self.symbol & 15 <= 9)
            && (self.code != Code::AcValue || (1..=9).contains(&(self.symbol & 15)))
    }

    pub fn complete(&self) -> bool {
        usize::from(self.column) == COLUMNS
    }

    pub fn feed(
        &mut self,
        byte: u8,
        base: &[[u8; 64]; 2],
        quant: &mut [[u8; 64]; 2],
        mut emit: impl FnMut(&Output),
    ) {
        if self.complete() {
            return;
        }
        self.bits = (self.bits << 8) | u32::from(byte);
        self.bit_count += 8;
        while !self.complete() && self.step(base, quant, &mut emit) {}
        if self.complete() {
            self.bits = 0;
            self.bit_count = 0;
        }
    }

    fn step(
        &mut self,
        base: &[[u8; 64]; 2],
        quant: &mut [[u8; 64]; 2],
        emit: &mut impl FnMut(&Output),
    ) -> bool {
        let component = usize::from(self.block.saturating_sub(3));
        match self.code {
            Code::Dc => {
                let table = if component == 0 { &DC_LUMA } else { &DC_CHROMA };
                let Some(symbol) = self.huffman(table, false) else {
                    return false;
                };
                match symbol {
                    DC_NULL_RUN => self.code = Code::Null,
                    0x10..=0x1f => rescale(base, quant, symbol - 0x10),
                    _ => {
                        self.symbol = symbol;
                        self.code = Code::DcValue;
                    }
                }
            }
            Code::DcValue => {
                let Some(value) = self.value(self.symbol) else {
                    return false;
                };
                self.predictor[component] = self.predictor[component].wrapping_add(value);
                self.start_ac(quant);
            }
            Code::Null => {
                let Some(symbol) = self.huffman(&AC_LUMA, true) else {
                    return false;
                };
                self.symbol = symbol;
                self.code = Code::NullValue;
            }
            Code::NullValue => {
                if self.value(self.symbol & 15).is_none() {
                    return false;
                }
                if self.block == 0 {
                    let start = usize::from(self.column);
                    self.column = (self.column + (self.symbol >> 4) + 1).min(16);
                    self.predictor = [0; 3];
                    self.code = Code::Dc;
                    emit(&Output::Null {
                        start,
                        end: usize::from(self.column),
                    });
                } else {
                    self.start_ac(quant);
                }
            }
            Code::Ac => {
                let table = if component == 0 { &AC_LUMA } else { &AC_CHROMA };
                let Some(symbol) = self.huffman(table, true) else {
                    return false;
                };
                match symbol {
                    0 => self.finish_block(emit),
                    0x10 => self.advance_ac(16, emit),
                    _ => {
                        self.symbol = symbol;
                        self.code = Code::AcValue;
                    }
                }
            }
            Code::AcValue => {
                let Some(value) = self.value(self.symbol & 15) else {
                    return false;
                };
                let position = usize::from(self.zigzag) + usize::from(self.symbol >> 4);
                if let Some(&index) = ZIGZAG.get(position) {
                    let index = usize::from(index);
                    self.coefficients[index] =
                        dequant(quant[usize::from(component != 0)][index], value);
                }
                self.advance_ac((self.symbol >> 4) + 1, emit);
            }
        }
        true
    }

    fn start_ac(&mut self, quant: &[[u8; 64]; 2]) {
        let component = usize::from(self.block.saturating_sub(3));
        self.coefficients = [0; 64];
        self.coefficients[0] = dequant(
            quant[usize::from(component != 0)][0],
            self.predictor[component],
        );
        self.zigzag = 0;
        self.code = Code::Ac;
    }

    fn advance_ac(&mut self, count: u8, emit: &mut impl FnMut(&Output)) {
        self.zigzag += count;
        if usize::from(self.zigzag) >= ZIGZAG.len() {
            self.finish_block(emit);
        } else {
            self.code = Code::Ac;
        }
    }

    fn finish_block(&mut self, emit: &mut impl FnMut(&Output)) {
        emit(&Output::Samples {
            column: usize::from(self.column),
            block: usize::from(self.block),
            samples: idct(&self.coefficients),
        });
        self.block += 1;
        if self.block == 6 {
            self.block = 0;
            self.column += 1;
        }
        self.code = Code::Dc;
        self.zigzag = 0;
    }

    fn huffman(&mut self, table: &HuffmanTable, ac: bool) -> Option<u8> {
        let mut first = 0;
        let mut offset = 0;
        for (index, &count) in table.counts.iter().enumerate() {
            let length = u8::try_from(index + 1).ok()?;
            if self.bit_count < length {
                break;
            }
            let code = usize::try_from(self.bits >> (self.bit_count - length)).ok()?;
            if ac && length == 5 && code == usize::from(AC_END_OF_BLOCK) {
                self.take(length);
                return Some(0);
            }
            let count = usize::from(count);
            if (first..first + count).contains(&code) {
                self.take(length);
                return Some(table.symbols[offset + code - first]);
            }
            first = (first + count) * 2;
            offset += count;
        }
        None
    }

    fn value(&mut self, length: u8) -> Option<i32> {
        if length == 0 {
            return Some(0);
        }
        if self.bit_count < length {
            return None;
        }
        let raw = i32::try_from(self.take(length)).ok()?;
        if raw < (1 << (length - 1)) {
            Some(raw - ((1 << length) - 1))
        } else {
            Some(raw)
        }
    }

    fn take(&mut self, length: u8) -> u32 {
        self.bit_count -= length;
        let value = self.bits >> self.bit_count;
        self.bits &= (1 << self.bit_count) - 1;
        value
    }
}

fn dequant(q: u8, value: i32) -> i16 {
    let [a, b, _, _] = i32::from(q).wrapping_mul(value).to_le_bytes();
    i16::from_le_bytes([a, b])
}

fn rescale(base: &[[u8; 64]; 2], quant: &mut [[u8; 64]; 2], scale: u8) {
    for (working, original) in quant.iter_mut().zip(base) {
        for (q, &b) in working.iter_mut().zip(original) {
            let value = (u16::from(b) * u16::from(scale)) >> 2;
            *q = u8::try_from(value.clamp(1, 254)).unwrap_or(254);
        }
    }
    quant[1][0] = (base[1][0] >> 2).max(1);
}

fn idct(coefficients: &[i16; 64]) -> [[u8; 8]; 8] {
    // Separate the two sums while retaining full precision until the final shift.
    let horizontal: [[i64; 8]; 8] = core::array::from_fn(|v| {
        IDCT_BASIS.map(|basis| {
            (0..8)
                .map(|u| i64::from(coefficients[v * 8 + u]) * i64::from(basis[u]))
                .sum()
        })
    });
    IDCT_BASIS.map(|basis| {
        core::array::from_fn(|x| {
            let sum: i64 = (0..8).map(|v| horizontal[v][x] * i64::from(basis[v])).sum();
            u8::try_from((((sum + (1 << 23)) >> 24) + 128).clamp(0, 255)).unwrap_or(255)
        })
    })
}
