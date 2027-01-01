// SPDX-License-Identifier: MPL-2.0
//! The block cipher: one 16-bit word at a time, in counter mode.

use crate::tables::{FIRST, OUTPUT, SECOND};

/// Marks an S-box input without a key bit.
pub const NO: u8 = 0xff;

/// Two output bits as 64-entry planes, indexed by up to six data bits that
/// are each combined with a key bit.
pub struct Sbox {
    planes: [u64; 2],
    inputs: &'static [u8],
    outputs: [u8; 2],
}

pub const fn sbox(planes: [u64; 2], inputs: &'static [u8], outputs: [u8; 2]) -> Sbox {
    Sbox {
        planes,
        inputs,
        outputs,
    }
}

/// Four S-boxes expanded to byte lookups. Their indices sit side by side in
/// 24 bits, in the order of the key bits.
struct Round {
    index: [u32; 256],
    output: [[u8; 64]; 4],
}

impl Round {
    const fn new(boxes: &[Sbox; 4]) -> Self {
        let mut round = Self {
            index: [0; 256],
            output: [[0; 64]; 4],
        };
        let mut b = 0;
        while b < boxes.len() {
            let Sbox {
                planes,
                inputs,
                outputs,
            } = &boxes[b];
            let mut i = 0;
            while i < inputs.len() {
                let mut data = 0;
                while data < round.index.len() {
                    if (data >> inputs[i]) & 1 != 0 {
                        round.index[data] |= 1 << (6 * b + i);
                    }
                    data += 1;
                }
                i += 1;
            }
            let mut n = 0;
            while n < 64 {
                let mut bit = 0;
                while bit < planes.len() {
                    if (planes[bit] >> n) & 1 != 0 {
                        round.output[b][n] |= 1 << outputs[bit];
                    }
                    bit += 1;
                }
                n += 1;
            }
            b += 1;
        }
        round
    }

    fn mix(&self, data: u8, key: u32) -> u8 {
        let index = self.index[usize::from(data)] ^ key;
        self.output.iter().enumerate().fold(0, |out, (b, table)| {
            out | table[((index >> (6 * b)) & 63) as usize]
        })
    }
}

/// Key bits of the four rounds, one for each S-box input.
pub type Schedule = [u32; 4];

/// A Feistel network of four rounds on two bytes.
pub struct Network {
    /// Word bit on each wire of the two bytes, the changed byte first.
    input: [u8; 16],
    /// Key bit at each S-box input, six for a box.
    select: [u8; 96],
    rounds: [Round; 4],
}

impl Network {
    pub const fn new(input: &[u8; 16], select: &[u8; 96], boxes: &[[Sbox; 4]; 4]) -> Self {
        Self {
            input: *input,
            select: *select,
            rounds: [
                Round::new(&boxes[0]),
                Round::new(&boxes[1]),
                Round::new(&boxes[2]),
                Round::new(&boxes[3]),
            ],
        }
    }

    fn schedule(&self, key: u64) -> Schedule {
        let mut rounds = [0; 4];
        for (round, select) in rounds.iter_mut().zip(self.select.chunks_exact(24)) {
            for (i, &bit) in select.iter().enumerate().filter(|(_, bit)| **bit != NO) {
                *round |= u32::from((key >> bit) & 1 != 0) << i;
            }
        }
        rounds
    }

    fn run(&self, value: u16, keys: Schedule) -> u16 {
        let [mut target, mut source] = wires(value, &self.input).to_le_bytes();
        for (round, key) in self.rounds.iter().zip(keys) {
            target ^= round.mix(source, key);
            core::mem::swap(&mut source, &mut target);
        }
        u16::from_le_bytes([target, source])
    }

    /// Undo [`Self::run`], so that tests can write their own streams.
    #[cfg(test)]
    fn undo(&self, value: u16, keys: Schedule) -> u16 {
        let [mut target, mut source] = value.to_le_bytes();
        for (round, key) in self.rounds.iter().zip(keys).rev() {
            core::mem::swap(&mut source, &mut target);
            target ^= round.mix(source, key);
        }
        unwires(u16::from_le_bytes([target, source]), &self.input)
    }
}

fn wires(value: u16, from: &[u8; 16]) -> u16 {
    from.iter().enumerate().fold(0, |out, (n, &bit)| {
        out | u16::from((value >> bit) & 1 != 0) << n
    })
}

#[cfg(test)]
fn unwires(value: u16, from: &[u8; 16]) -> u16 {
    from.iter().enumerate().fold(0, |out, (n, &bit)| {
        out | u16::from((value >> n) & 1 != 0) << bit
    })
}

/// Both networks with the keys of one stream.
#[derive(Clone, Copy, Debug)]
pub struct Cipher {
    first: Schedule,
    second: Schedule,
}

impl Cipher {
    /// The game key has 30 bits. Higher ones are ignored.
    pub fn new(game: u32, sequence: u16) -> Self {
        let key = u64::from(game & super::KEY_MASK) | u64::from(sequence) << 32;
        Self {
            first: FIRST.schedule(key),
            second: SECOND.schedule(key),
        }
    }

    fn seeded(&self, counter: u16) -> Schedule {
        let seed = SECOND.schedule(u64::from(FIRST.run(counter, self.first)) << 48);
        core::array::from_fn(|round| self.second[round] ^ seed[round])
    }

    pub fn decipher(&self, counter: u16, word: u16) -> u16 {
        wires(SECOND.run(word, self.seeded(counter)), &OUTPUT)
    }

    #[cfg(test)]
    pub fn encipher(&self, counter: u16, word: u16) -> u16 {
        SECOND.undo(unwires(word, &OUTPUT), self.seeded(counter))
    }
}
