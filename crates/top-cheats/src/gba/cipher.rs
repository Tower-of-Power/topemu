// SPDX-License-Identifier: MPL-2.0

const V1: [u32; 4] = [0x09f4_fbbd, 0x9681_884a, 0x3520_27e9, 0xf3de_e5a7];
const V3: [u32; 4] = [0x7aa9_648f, 0x7fae_6994, 0xc0ef_aad5, 0x4271_2c57];

pub(super) fn action_replay([mut a, mut v]: [u32; 2], v3: bool) -> [u32; 2] {
    let [s0, s1, s2, s3] = if v3 { V3 } else { V1 };
    for cycle in (1_u32..=32).rev() {
        let d = cycle.wrapping_mul(0x9e37_79b9);
        let mix = |word: u32, left, right| {
            (word << 4).wrapping_add(left) ^ word.wrapping_add(d) ^ (word >> 5).wrapping_add(right)
        };
        v = v.wrapping_sub(mix(a, s2, s3));
        a = a.wrapping_sub(mix(v, s0, s1));
    }
    [a, v]
}

struct Generator(u32);

impl Generator {
    fn step(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
        self.0
    }

    fn next(&mut self) -> u32 {
        let high = (self.step() << 14) & 0xc000_0000;
        let mid = (self.step() >> 1) & 0x3fff_8000;
        high | mid | ((self.step() >> 16) & 0x7fff)
    }

    fn keys(seed: u32, advances: u8) -> [u32; 2] {
        let mut generator = Self(seed);
        for _ in 0..advances {
            generator.0 = generator.next();
        }
        [generator.next(), generator.next() & 0xffff]
    }
}

pub(super) struct CodeBreaker {
    perm: [usize; 48],
    key: [u32; 2],
    first: [u32; 2],
    second: [u32; 2],
}

impl CodeBreaker {
    pub(super) fn seed([word, half]: [u32; 2]) -> Self {
        let mut perm = core::array::from_fn(|i| i);
        let [lo, hi, _, top] = word.to_le_bytes();
        let [low, high, ..] = half.to_le_bytes();
        let mut generator = Generator(0x1111 ^ u32::from(low));
        for _ in 0..80 {
            let a = (generator.next() % 48) as usize;
            let b = (generator.next() % 48) as usize;
            perm.swap(a, b);
        }
        Self {
            perm,
            key: [u32::from(lo), u32::from(hi)],
            first: Generator::keys(0x4efa_d1c3, top - 0x90),
            second: Generator::keys(0xf254 ^ u32::from(high), high),
        }
    }

    pub(super) fn decrypt(&self, [word, half]: [u32; 2]) -> [u32; 2] {
        // Put the bytes in shuffle order, with the first printed byte at index zero.
        let mut bytes = [0; 6];
        bytes[..4].copy_from_slice(&word.to_be_bytes());
        bytes[4..].copy_from_slice(&half.to_be_bytes()[2..]);
        for (i, &j) in self.perm.iter().enumerate().rev() {
            if (bytes[i / 8] >> (i % 8)) & 1 != (bytes[j / 8] >> (j % 8)) & 1 {
                bytes[i / 8] ^= 1 << (i % 8);
                bytes[j / 8] ^= 1 << (j % 8);
            }
        }
        let [word0, word1, word2, word3, half0, half1] = bytes;
        let [c0, c1, c2, c3] = (u32::from_be_bytes([word0, word1, word2, word3]) ^ self.second[0])
            .to_le_bytes()
            .map(u32::from);
        let [c4, c5, ..] = (u32::from(u16::from_be_bytes([half0, half1])) ^ self.second[1])
            .to_le_bytes()
            .map(u32::from);
        let [a, b] = self.first;
        let [k0, k1] = self.key;
        let mid = c1 | (c2 << 8);
        [
            (mid * 0x0001_0001)
                ^ a
                ^ (c3 * 0x0101_0000 + (c0 << 8) + c5)
                ^ (k0 * 0x0101_0101)
                ^ (k1 << 24),
            (c5 | ((c0 ^ c4) << 8)) ^ (k0 * 0x0101) ^ b,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codebreaker_published_vectors() {
        // Super Mario Advance and Advance Wars 1.1. The first pair in
        // each list is the clear seed and must survive unchanged.
        for list in [
            &[
                ([0x971c_ef98, 0xa128], [0x971c_ef98, 0xa128]),
                ([0x60e3_9595, 0x617c], [0x0000_42e1, 0x000a]),
                ([0x37fd_cd4a, 0xcf53], [0x1000_1306, 0x0007]),
            ][..],
            &[
                ([0x9f50_a234, 0x5e0d], [0x9f50_a234, 0x5e0d]),
                ([0xc509_1d9c, 0x0f9c], [0x0000_317d, 0x000a]),
                ([0x941a_1aee, 0x77b1], [0x1006_c9e4, 0x0007]),
                ([0x0e5b_395c, 0x1a96], [0x3300_4420, 0x0001]),
            ][..],
        ] {
            let mut cipher: Option<CodeBreaker> = None;
            for &(input, expected) in list {
                let plain = cipher.as_ref().map_or(input, |seed| seed.decrypt(input));
                assert_eq!(plain, expected, "{input:08X?}");
                if plain[0] >> 28 == 9 {
                    cipher = Some(CodeBreaker::seed(plain));
                }
            }
        }
    }

    #[test]
    fn action_replay_v1_published_vectors() {
        for (input, plain) in [
            ([0x40ca_9c2c, 0x0425_b83a], [0x454b_4d41, 0x001d_c0de]),
            ([0x89ec_6f20, 0x9693_b97d], [0xf802_d80a, 0x0000_0101]),
            ([0xc050_ab08, 0x880e_c237], [0x454d_4141, 0x001d_c0de]),
            ([0x15b2_d50a, 0xffa3_2f8e], [0xf800_07e8, 0x0000_0001]),
            ([0x147a_74c4, 0xeb37_be2b], [0x0300_1c76, 0x0000_003f]),
            ([0xf3a3_59d3, 0x07e3_72a3], [0xd400_0130, 0x0000_03f9]),
            ([0x361e_3586, 0xcd38_ba79], [0x1202_5bcc, 0x0000_0044]),
        ] {
            assert_eq!(action_replay(input, false), plain, "{input:08X?}");
        }
    }

    #[test]
    fn action_replay_v3_published_vectors() {
        for (input, plain) in [
            ([0xd8ba_e4d9, 0x4864_dce5], [0xc400_05ec, 0x0000_8401]),
            ([0xa86c_dba5, 0x19ba_49b3], [0x4545_5042, 0x001d_c0de]),
            ([0xbff9_56fa, 0x2f9e_c50d], [0x0222_5ee0, 0x0000_0044]),
            ([0xbb0c_2ffa, 0xd249_02d2], [0x0000_0000, 0x1804_2785]),
            ([0x78da_95df, 0x4401_8cb4], [0x0000_2100, 0x0000_0000]),
        ] {
            assert_eq!(action_replay(input, true), plain, "{input:08X?}");
        }
    }
}
