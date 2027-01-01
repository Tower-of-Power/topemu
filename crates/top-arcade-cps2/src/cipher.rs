// SPDX-License-Identifier: MPL-2.0
//! Program decryption of the DL-1625, the custom 68000 of the B board.
//!
//! ## Overview
//! The program sockets hold encrypted words. The chip deciphers each word
//! that the processor reads in program space. Reads in data space return the
//! socket as it is, so a game keeps its tables and exception vectors plain.
//! The function code makes the choice: instruction words, PC-relative
//! operands and the two reset vectors are program space (FC = x10). The
//! other vectors are data space.
//!
//! A battery holds 20 bytes of configuration. Without it the chip passes
//! every word through, and a board with an encrypted program stays dead.
//!
//! ## Configuration image
//! Read the image as one 160-bit number, most significant byte first. Rotate
//! it right by two bits. Each field is then 16 bits, and its first bit is its
//! most significant one.
//! ```text
//! field 0..3  64-bit key: bits 31..16, 15..0, 63..48, 47..32
//!       4..6  instruction of the cipher watchdog, last word first
//!       7     bits 23..8 of the address of the OBJ output registers
//!       8     0900 on every known board, purpose unknown
//!       9     low ten bits: inverted number of the last encrypted 16 KiB block
//! ```
//! All ones are an erased configuration: no cipher.
//!
//! ## Cipher
//! Two Feistel networks of four rounds. Both split a word into two bytes
//! through fixed wires. A round mixes one byte into the other through four
//! S-boxes with six inputs and two outputs, and takes 24 key bits.
//! ```text
//! seed      = first(word address bits 15..0, select_1(key))
//! plaintext = second(ciphertext, select_2(key ^ expand(seed)))
//! ```
//! `expand` repeats the 16 seed bits four times in different orders. Each
//! `select` picks 96 key bits, some of them twice.
//!
//! ## Behaviour and quirks
//! 1. An S-box input takes one data bit XOR one key bit. Boxes with fewer
//!    than six data bits XOR a second key bit of their own instead. Model
//!    from single-source tables \[1]. The order of the inputs is arbitrary.
//! 2. The same seed serves every 128 KiB of the program, as only 16 address
//!    bits enter the cipher. Cross-checked \[1,2].
//! 3. The last block is included and the next one is plain. \[2] compares
//!    block numbers. \[1] also deciphers the first word of the next block,
//!    which looks like an inclusive bound and is not reproduced here.
//! 4. Function code x10 selects the cipher. Cross-checked \[2,3]: the reset
//!    vectors of every protected set decipher to a stack pointer and an entry
//!    point, while its other vectors are plain.
//! 5. The socket contents and the configuration never change while the board
//!    runs. The deciphered words are a pure function of both, so compute them
//!    once. They are not part of a savestate.
//!
//! ## Known unknowns
//! U-5643 covers the cipher watchdog, which stops the decryption when the
//! program does not run its instruction in time.
//!
//! ## References
//! - \[1] MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps2crypt.cpp:1-130 (description), 195-485 (S-boxes),
//!   501-590 (key wiring), 593-622 (network), 655-710 (second key inputs and
//!   bounds), cps2.cpp:144 (part) and 10909-10950 (configuration image).
//!   Single-source, derived from the hardware by the authors named there.
//! - \[2] JTCORES 559abcd0394fe5dc089321dde3a4717b1f26e77c,
//!   cores/cps2/hdl/jtcps2_dec_ctrl.v:20-32, jtcps2_keyload.v:30-45 and
//!   jtcps2_decrypt.v:48-80.
//! - \[3] Same MAME revision, src/devices/cpu/m68000/m68000gen.py:1380,2100-2190
//!   (program and data space of each bus cycle).

use crate::video::word;
use alloc::boxed::Box;

#[cfg(test)]
mod tests;

/// Bytes of the battery-backed configuration.
pub const KEY_LEN: usize = 20;
const BLOCK: usize = 0x4000;

/// Decoded configuration fields that the cipher uses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Security {
    pub key: u64,
    /// Bytes from address zero that hold ciphertext.
    pub encrypted: usize,
}

impl Security {
    /// None for an erased configuration.
    pub fn decode(image: &[u8; KEY_LEN]) -> Option<Self> {
        let bit = |n: usize| u16::from((image[KEY_LEN - 1 - n / 8] >> (n % 8)) & 1);
        let fields: [u16; 10] = core::array::from_fn(|field| {
            (0..16).fold(0, |value, i| {
                (value << 1) | bit((field * 16 + i + 2) % (KEY_LEN * 8))
            })
        });
        let range = fields[9];
        (range != 0xffff).then(|| Self {
            key: [2, 3, 0, 1].iter().fold(0, |key, &part: &usize| {
                (key << 16) | u64::from(fields[part])
            }),
            encrypted: (usize::from(!range & 0x3ff) + 1) * BLOCK,
        })
    }
}

/// Marks an S-box input without a data bit. The low three bits name the
/// key bit of the same box that it takes in exchange.
const K: u8 = 8;

/// The two output bits are 64-entry bit planes, indexed by the six inputs.
struct Sbox {
    planes: [u64; 2],
    inputs: [u8; 6],
    outputs: [u8; 2],
}

const fn sbox(planes: [u64; 2], inputs: [u8; 6], outputs: [u8; 2]) -> Sbox {
    Sbox {
        planes,
        inputs,
        outputs,
    }
}

/// Fixed wiring of one network.
struct Network {
    /// Word bits of the byte that the first round reads, and of the one that
    /// it changes. Each byte leaves on the wires of the other group.
    source: [u8; 8],
    target: [u8; 8],
    /// Key bit at each S-box input, six for a box.
    select: [u8; 96],
    boxes: [[Sbox; 4]; 4],
}

static FIRST: Network = Network {
    source: [10, 4, 6, 7, 2, 13, 15, 14],
    target: [0, 1, 3, 5, 8, 9, 11, 12],
    #[rustfmt::skip]
    select: [
        33, 58, 49, 36,  0, 31, 22, 30,  3, 16,  5, 53,
        10, 41, 23, 19, 27, 39, 43,  6, 34, 12, 61, 21,
        48, 13, 32, 35,  6, 42, 43, 14, 21, 41, 52, 25,
        18, 47, 46, 37, 57, 53, 20,  8, 55, 54, 59, 60,
        27, 33, 35, 18,  8, 15, 63,  1, 50, 44, 16, 46,
         5,  4, 45, 51, 38, 25, 13, 11, 62, 29, 48,  2,
        59, 61, 62, 56, 51, 57, 54,  9, 24, 63, 22,  7,
        26, 42, 45, 40, 23, 14,  2, 31, 52, 28, 44, 17,
    ],
    boxes: [
        [
            sbox(
                [0xce29_27f0_7637_69d0, 0x9bf6_0453_8fe8_ab06],
                [3, 4, 5, 6, K | 1, K | 2],
                [3, 6],
            ),
            sbox(
                [0x2e3d_a7f6_e90e_85e1, 0x3be7_487c_ee8b_c21d],
                [0, 1, 2, 4, 7, K | 2],
                [2, 7],
            ),
            sbox(
                [0x01fb_4a16_482a_b31d, 0x1a2d_214b_02b0_f5c5],
                [0, 1, 2, 3, 6, 7],
                [0, 1],
            ),
            sbox(
                [0xf4e3_27aa_0d5c_b589, 0xc4d7_7901_883b_6e6b],
                [0, 1, 3, 5, 6, 7],
                [4, 5],
            ),
        ],
        [
            sbox(
                [0x652d_5b28_65fb_cad3, 0x4ac9_b346_bfda_a257],
                [0, 1, 2, 3, 6, K],
                [1, 6],
            ),
            sbox(
                [0x14da_aa90_d54b_41b5, 0x5dac_95c7_b833_e42e],
                [2, 4, 5, 6, 7, K | 2],
                [5, 7],
            ),
            sbox(
                [0xe871_3777_1d8f_30b2, 0xb98e_0e54_fcf4_2e08],
                [1, 2, 3, 4, 5, 7],
                [0, 3],
            ),
            sbox(
                [0xd7ea_e22f_5457_dd3a, 0xe200_9d6e_5426_4279],
                [0, 1, 3, 4, 6, 7],
                [2, 4],
            ),
        ],
        [
            sbox(
                [0xfe08_e6d9_814a_4078, 0xfa21_cce1_c13c_c518],
                [0, 1, 5, 6, 7, K | 1],
                [0, 5],
            ),
            sbox(
                [0xf3c9_4d69_9279_144a, 0x8aae_2775_680c_b76f],
                [2, 3, 4, 6, 7, K | 2],
                [6, 7],
            ),
            sbox(
                [0x0847_6746_4306_8279, 0x1861_4989_4593_1da5],
                [0, 2, 3, 4, 5, 6],
                [1, 4],
            ),
            sbox(
                [0x74ce_4597_687b_eb62, 0x167e_3e56_e618_07d0],
                [0, 1, 2, 3, 5, 7],
                [2, 3],
            ),
        ],
        [
            sbox(
                [0x7760_4b6a_4aab_15df, 0x6551_9dd8_9ed3_a780],
                [1, 2, 3, 4, 5, 7],
                [0, 4],
            ),
            sbox(
                [0x4e7a_82a7_310c_6f21, 0x3c12_2ab4_3c47_ab81],
                [0, 1, 2, 3, 5, 6],
                [1, 3],
            ),
            sbox(
                [0x7dae_8309_4965_44e6, 0x4eb1_18ed_03f9_4d48],
                [0, 2, 4, 5, 6, 7],
                [2, 6],
            ),
            sbox(
                [0x2813_56df_e18e_1ca2, 0x3711_7e28_d3ec_b38c],
                [0, 1, 3, 4, 6, 7],
                [5, 7],
            ),
        ],
    ],
};

static SECOND: Network = Network {
    source: [6, 0, 2, 13, 1, 4, 14, 7],
    target: [3, 5, 9, 10, 8, 15, 12, 11],
    #[rustfmt::skip]
    select: [
        34,  9, 32, 24, 44, 54, 38, 61, 47, 13, 28,  7,
        29, 58, 18,  1, 20, 60, 15,  6, 11, 43, 39, 19,
        63, 23, 16, 62, 54, 40, 31,  3, 56, 61, 17, 25,
        47, 38, 55, 57,  5,  4, 15, 42, 22,  7,  2, 19,
        46, 37, 29, 39, 12, 30, 49, 57, 31, 41, 26, 27,
        24, 36, 11, 63, 33, 16, 56, 62, 48, 60, 59, 32,
        12, 30, 53, 48, 10,  0, 50, 35,  3, 59, 14, 49,
        51, 45, 44,  2, 21, 33, 55, 52, 23, 28,  8, 26,
    ],
    boxes: [
        [
            sbox(
                [0xfce3_52ca_6404_9b90, 0x4b28_9af0_57a9_3095],
                [0, 3, 4, 5, 7, K],
                [6, 7],
            ),
            sbox(
                [0x7ce7_680f_fc03_318b, 0x47e9_83fa_39ee_0528],
                [1, 2, 3, 4, 6, K],
                [3, 5],
            ),
            sbox(
                [0xfb21_a80c_068d_a9f1, 0x9671_3c41_8b16_46fc],
                [1, 2, 4, 5, 6, 7],
                [1, 4],
            ),
            sbox(
                [0x1a37_09a2_b11a_bdd7, 0x722b_e143_318b_7376],
                [0, 2, 3, 5, 6, 7],
                [0, 2],
            ),
        ],
        [
            sbox(
                [0x6b06_3b78_83ab_b9d7, 0x1426_8567_ddf0_a155],
                [0, 2, 4, 6, K | 1, K],
                [4, 6],
            ),
            sbox(
                [0x27b3_88ca_45e6_8f5a, 0x44b9_d513_1bda_d1ba],
                [1, 3, 4, 5, 6, 7],
                [0, 3],
            ),
            sbox(
                [0x9505_a9d3_d969_b158, 0x4edd_b20f_611e_8e34],
                [0, 1, 3, 4, 5, 7],
                [1, 7],
            ),
            sbox(
                [0x24d7_d23e_40db_5304, 0x7880_760f_b36f_766a],
                [1, 2, 3, 5, 6, 7],
                [2, 5],
            ),
        ],
        [
            sbox(
                [0xe570_383b_5338_9cea, 0x7270_7ee4_b81a_1bb5],
                [2, 3, 4, 6, K | 3, K | 2],
                [3, 5],
            ),
            sbox(
                [0x21cf_0411_64af_5c5d, 0x3cda_2189_8fc5_414f],
                [0, 1, 3, 5, 7, K | 1],
                [0, 2],
            ),
            sbox(
                [0xe871_a641_09ae_5c64, 0x655f_748e_87ab_e873],
                [0, 1, 2, 3, 5, 7],
                [1, 6],
            ),
            sbox(
                [0xc4c1_42e7_7e6e_1bc5, 0x36f7_f113_8c90_61ae],
                [0, 2, 4, 5, 6, 7],
                [4, 7],
            ),
        ],
        [
            sbox(
                [0x7fcb_d8e1_9322_27ec, 0x18d0_61b5_3fb4_88d1],
                [0, 1, 3, 6, 7, K | 1],
                [0, 3],
            ),
            sbox(
                [0x2d64_6be4_d24b_50e9, 0x9be8_43bb_f920_0e66],
                [0, 1, 2, 4, 5, 6],
                [4, 7],
            ),
            sbox(
                [0xe954_d3e6_498b_4c5a, 0x98e8_8722_a771_c277],
                [0, 2, 3, 4, 5, 7],
                [1, 2],
            ),
            sbox(
                [0xb2d2_7ae3_4915_8f88, 0x63ba_c8da_5f4c_9379],
                [2, 3, 4, 5, 6, 7],
                [5, 6],
            ),
        ],
    ],
};

/// Seed bit at each of the 64 key bits.
#[rustfmt::skip]
const EXPAND: [u8; 64] = [
     5, 10, 14,  9,  4,  0, 15,  6,  1,  8,  3,  2, 12,  7, 13, 11,
     5, 12,  7,  2, 13, 11,  9, 14,  4,  1,  6, 10,  8,  0, 15,  3,
     4, 10,  2,  0,  6,  9, 12,  1, 11,  7, 15,  8, 13,  5, 14,  3,
    14, 11, 12,  7,  4,  5,  2, 10,  1, 15,  0,  9,  8,  6, 13,  3,
];

/// Spread the bits of a byte pair. Output bit `n` copies input bit `from[n]`.
struct Wires([[u16; 256]; 2]);

impl Wires {
    fn new(from: impl Fn(usize) -> u8) -> Self {
        let mut tables = [[0; 256]; 2];
        for (half, table) in tables.iter_mut().enumerate() {
            for (value, out) in table.iter_mut().enumerate() {
                let input = value << (8 * half);
                *out = (0..16).fold(0, |bits, n| {
                    bits | u16::from((input >> from(n)) & 1 != 0) << n
                });
            }
        }
        Self(tables)
    }

    fn apply(&self, value: u16) -> [u8; 2] {
        let [low, high] = value.to_le_bytes();
        (self.0[0][usize::from(low)] | self.0[1][usize::from(high)]).to_le_bytes()
    }
}

/// One round with the four S-box indices packed in 24 bits, as the key is.
struct Round {
    index: [u32; 256],
    output: [[u8; 64]; 4],
}

/// A network expanded to byte lookups.
struct Engine {
    split: Wires,
    join: Wires,
    rounds: [Round; 4],
}

impl Engine {
    fn new(network: &Network) -> Self {
        let Network { source, target, .. } = network;
        let split = Wires::new(|n| if n < 8 { source[n] } else { target[n - 8] });
        let join = Wires::new(|n| {
            let find =
                |group: &[u8; 8]| (0..8_u8).find(|&i| usize::from(group[usize::from(i)]) == n);
            find(target).unwrap_or_else(|| find(source).unwrap_or_default() + 8)
        });
        let rounds = core::array::from_fn(|r| {
            let boxes = &network.boxes[r];
            let mut round = Round {
                index: [0; 256],
                output: [[0; 64]; 4],
            };
            for (b, sbox) in boxes.iter().enumerate() {
                for (i, &input) in sbox.inputs.iter().enumerate().filter(|(_, i)| **i < K) {
                    for (data, index) in round.index.iter_mut().enumerate() {
                        *index |= u32::from((data >> input) & 1 != 0) << (6 * b + i);
                    }
                }
                for (i, out) in round.output[b].iter_mut().enumerate() {
                    for (plane, bit) in sbox.planes.iter().zip(sbox.outputs) {
                        *out |= u8::from((plane >> i) & 1 != 0) << bit;
                    }
                }
            }
            round
        });
        Self {
            split,
            join,
            rounds,
        }
    }

    fn run(&self, value: u16, keys: [u32; 4]) -> u16 {
        let [mut source, mut target] = self.split.apply(value);
        for (round, key) in self.rounds.iter().zip(keys) {
            let index = round.index[usize::from(source)] ^ key;
            for (b, output) in round.output.iter().enumerate() {
                target ^= output[((index >> (6 * b)) & 63) as usize];
            }
            core::mem::swap(&mut source, &mut target);
        }
        u16::from_le_bytes(self.join.apply(u16::from_le_bytes([source, target])))
    }
}

impl Network {
    /// Key bits of the four rounds, second key inputs included.
    fn schedule(&self, key: u64) -> [u32; 4] {
        core::array::from_fn(|r| {
            let mut bits = 0;
            for (b, sbox) in self.boxes[r].iter().enumerate() {
                let at = |i: usize| (key >> self.select[24 * r + 6 * b + i]) & 1 != 0;
                for (i, &input) in sbox.inputs.iter().enumerate() {
                    let second = input >= K && at(usize::from(input & 7));
                    bits |= u32::from(at(i) ^ second) << (6 * b + i);
                }
            }
            bits
        })
    }
}

fn xor(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    core::array::from_fn(|i| a[i] ^ b[i])
}

fn expand(seed: u16) -> u64 {
    EXPAND
        .iter()
        .enumerate()
        .fold(0, |key, (n, &bit)| key | u64::from((seed >> bit) & 1) << n)
}

/// Words that the processor sees in program space, from address zero to the
/// end of the encrypted range or of the sockets.
pub(super) fn decipher(program: &[u8], security: Security) -> Box<[u8]> {
    let mut plain: Box<[u8]> = program[..program.len().min(security.encrypted)].into();
    let first = Engine::new(&FIRST);
    let second = Engine::new(&SECOND);
    let first_keys = FIRST.schedule(security.key);
    let base = SECOND.schedule(security.key);
    // Every key wire is linear, so tabulate the seed's share by byte.
    let share = |shift: u32| -> Box<[[u32; 4]]> {
        (0..=255_u16)
            .map(|byte| SECOND.schedule(expand(byte << shift)))
            .collect()
    };
    let (low, high) = (share(0), share(8));
    for address in 0..=u16::MAX {
        let start = usize::from(address) * 2;
        if start >= plain.len() {
            break;
        }
        let [l, h] = first.run(address, first_keys).to_le_bytes();
        let keys = xor(base, xor(low[usize::from(l)], high[usize::from(h)]));
        for offset in (start..plain.len()).step_by(0x2_0000) {
            let value = second.run(word(program, offset), keys);
            plain[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
        }
    }
    plain
}
