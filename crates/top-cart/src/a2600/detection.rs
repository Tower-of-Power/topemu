// SPDX-License-Identifier: MPL-2.0
//! Ordered fallback probes from R-CART §§15–17.

use super::{MapperSource, Scheme, arm_elf_header};

pub(super) fn suffix(extension: &str) -> Option<Scheme> {
    let aliases = [
        ("03e", "03E0"),
        ("084", "0840"),
        ("0fa", "0FA0"),
        ("2n1", "2IN1"),
        ("4n1", "4IN1"),
        ("8n1", "8IN1"),
        ("16n", "16IN1"),
        ("16n1", "16IN1"),
        ("32n", "32IN1"),
        ("32n1", "32IN1"),
        ("64n", "64IN1"),
        ("64n1", "64IN1"),
        ("128", "128IN1"),
        ("128n1", "128IN1"),
        ("3ep", "3E+"),
        ("4a5", "4A50"),
        ("4ks", "4KSC"),
        ("bfs", "BFSC"),
        ("dfs", "DFSC"),
        ("dpp", "DPC+"),
        ("dpcp", "DPC+"),
        ("e78", "E7"),
        ("e78k", "E7"),
        ("efs", "EFSC"),
        ("f4s", "F4SC"),
        ("f6s", "F6SC"),
        ("f8s", "F8SC"),
        ("jan", "JANE"),
        ("tvb", "TVBOY"),
    ];
    let id = aliases
        .iter()
        .find(|(alias, _)| extension.eq_ignore_ascii_case(alias))
        .map_or(extension, |(_, id)| *id);
    Scheme::from_id(id)
}

struct Probes<'a>(&'a [u8]);

impl Probes<'_> {
    fn hits(&self, pattern: &[u8], needed: usize) -> bool {
        self.0
            .windows(pattern.len())
            .filter(|bytes| *bytes == pattern)
            .nth(needed - 1)
            .is_some()
    }

    fn any(&self, patterns: &[&[u8]]) -> bool {
        patterns.iter().any(|pattern| self.hits(pattern, 1))
    }

    fn abs(&self, opcodes: &[u8], addresses: &[u16]) -> bool {
        opcodes.iter().any(|&op| {
            addresses.iter().any(|&addr| {
                let [lo, hi] = addr.to_le_bytes();
                self.hits(&[op, lo, hi], 1)
            })
        })
    }

    fn sc(&self) -> bool {
        self.0
            .chunks_exact(4096)
            .all(|bank| bank[..128] == bank[128..256])
    }

    fn mirror(&self) -> bool {
        let (low, high) = self.0.split_at(self.0.len() / 2);
        low == high
    }

    fn three_e(&self) -> Option<Scheme> {
        if self.hits(b"3EX", 2) {
            Some(Scheme::ThreeEx)
        } else if self.hits(&[0x85, 0x3f], 2) && self.hits(&[0x85, 0x3e], 1) {
            Some(Scheme::ThreeE)
        } else {
            None
        }
    }

    fn three_f(&self) -> bool {
        self.0.len() >= 8192 && self.hits(&[0x85, 0x3f], 2)
    }

    fn cv(&self) -> bool {
        self.any(&[&[0x9d, 0xff, 0xf3], &[0x99, 0x00, 0xf4]])
    }

    fn fc(&self) -> bool {
        self.0
            .windows(6)
            .any(|bytes| bytes == [0x8d, 0xf8, 0x1f, 0x4a, 0x4a, 0x8d])
            || self.any(&[
                &[0x8d, 0xf8, 0xff, 0x8d, 0xfc, 0xff],
                &[0x8c, 0xf9, 0xff, 0xad, 0xfc, 0xff],
            ])
    }

    fn e7(&self) -> bool {
        self.abs(&[0xad], &[0xffe2, 0xffe5, 0x1fe5, 0x1fe7])
            || self.abs(&[0x0c], &[0x1fe7])
            || self.abs(&[0x8d], &[0xffe7, 0x1fe7])
    }

    fn e0(&self) -> bool {
        self.abs(&[0x8d, 0xad, 0x0c], &[0x1fe0])
            || self.abs(&[0x8d], &[0x5fe0])
            || self.abs(&[0x8d, 0xad], &[0xffe9])
            || self.abs(&[0xad], &[0xffed, 0xbff3])
    }

    fn f8(&self) -> bool {
        self.hits(&[0x8d, 0xf9, 0x1f], 2) || self.hits(&[0x8d, 0xf9, 0xff], 2)
    }

    fn fe(&self) -> bool {
        self.any(&[
            &[0x20, 0x00, 0xd0, 0xc6, 0xc5],
            &[0x20, 0xc3, 0xf8, 0xa5, 0x82],
            &[0xd0, 0xfb, 0x20, 0x73, 0xfe],
            &[0xd0, 0xfb, 0x20, 0x68, 0xfe],
            &[0x20, 0x00, 0xf0, 0x84, 0xd6],
        ]) && !self.f8()
    }

    fn s0840(&self) -> bool {
        [[0xad, 0, 8], [0xad, 0x40, 8], [0x2c, 0, 8]]
            .iter()
            .any(|pattern| self.hits(pattern, 2))
            || self.hits(&[0x0c, 0, 8, 0x4c], 2)
            || self.hits(&[0x0c, 0xff, 0x0f, 0x4c], 2)
    }

    fn eight_kib(&self) -> Option<Scheme> {
        use Scheme::{E0, E7, F8, F8Sc, Fc, Fe, Rom4K, S0FA0, S03E0, S0840, ThreeF, Ua, Wd};
        if self.sc() {
            Some(F8Sc)
        } else if self.mirror() {
            Some(Rom4K)
        } else if self.e0() {
            Some(E0)
        } else if let Some(scheme) = self.three_e() {
            Some(scheme)
        } else if self.three_f() {
            Some(ThreeF)
        } else if self.abs(&[0x8d, 0xad], &[0x0240])
            || self.abs(&[0xbd], &[0x021f])
            || self.abs(&[0x2c, 0x8d, 0xad], &[0x02c0])
            || self.hits(&[0x2c, 0xb0, 0x0f], 2)
        {
            Some(Ua)
        } else if self.abs(&[0x2c, 0x8d, 0xad], &[0x0fc0]) || self.abs(&[0x2c], &[0xefc0]) {
            Some(S0FA0)
        } else if self.fe() {
            Some(Fe)
        } else if self.s0840() {
            Some(S0840)
        } else if self.abs(&[0xad], &[0xffe4, 0xffe5, 0xffe6]) {
            Some(E7)
        } else if self.hits(&[0xa5, 0x39, 0x4c], 1) {
            Some(Wd)
        } else if self.fc() {
            Some(Fc)
        } else if self.any(&[&[0x0d, 0xe0, 3, 0x0d], &[0xad, 0xe0, 3, 0xad]]) {
            Some(S03E0)
        } else if self.f8() {
            Some(F8)
        } else {
            None
        }
    }

    fn cdf(&self) -> Option<Scheme> {
        if self.hits(b"PLUSCDFJ", 1) {
            Some(Scheme::CdfJPlus)
        } else if self.hits(b"CDF", 3) {
            Some(Scheme::Cdf)
        } else {
            None
        }
    }

    fn four_a_fifty(&self) -> bool {
        let end = self.0.len();
        if self.0[end - 6..end - 4] == [0x50, 0x4a] {
            return true;
        }
        let reset = usize::from(u16::from_le_bytes([self.0[end - 4], self.0[end - 3]]));
        reset & 0x1f00 == 0x1f00
            && matches!(self.0.get(reset..reset + 3), Some([0x0c, _, 0x6e | 0x6f]))
    }

    fn large(&self) -> Option<Scheme> {
        use Scheme::{Bf, BfSc, Df, DfSc, Ef, EfSc, Eff, S4A50, ThreeF, TvBoy, X07};
        let end = self.0.len();
        let tail = Probes(&self.0[end - 8..]);
        if end == 65_536
            && (tail.hits(b"EFFB", 1)
                || self.abs(&[0x0c], &[0xffe0])
                    && self.abs(&[0x0c], &[0x1ff0])
                    && self.abs(&[0xad], &[0x1ff4]))
        {
            return Some(Eff);
        }
        if end == 524_288 && self.hits(&[0x91, 0x82, 0x6c, 0xfc, 0xff], 1) {
            return Some(TvBoy);
        }
        self.cdf().or_else(|| self.three_e()).or_else(|| match end {
            65_536 if self.three_f() => Some(ThreeF),
            65_536 if self.four_a_fifty() => Some(S4A50),
            65_536 if tail.hits(b"EFSC", 1) => Some(EfSc),
            65_536 if tail.hits(b"EFEF", 1) => Some(Ef),
            65_536 if self.abs(&[0xad, 0x0c], &[0x1fe0, 0xffe0]) => {
                Some(if self.sc() { EfSc } else { Ef })
            }
            65_536 if self.abs(&[0xad, 0x0c], &[0x080d, 0x081d, 0x082d]) => Some(X07),
            131_072 if tail.hits(b"DFSC", 1) => Some(DfSc),
            131_072 if tail.hits(b"DFDF", 1) => Some(Df),
            262_144 if tail.hits(b"BFSC", 1) => Some(BfSc),
            262_144 if tail.hits(b"BFBF", 1) => Some(Bf),
            _ if self.three_f() => Some(ThreeF),
            131_072 if self.four_a_fifty() => Some(S4A50),
            _ => None,
        })
    }

    fn signature(&self) -> Option<Scheme> {
        use Scheme::{
            Bus, Cty, Cv, Devc, DpcPlus, E7, F4Sc, F6Sc, Fa2, Fc, Gl, Jane, Rom2K, Rom4KSc, ThreeF,
        };
        let len = self.0.len();
        match len {
            0 => None,
            1..=2048 => self.cv().then_some(Cv),
            4096 if self.cv() => Some(Cv),
            4096 if self.0[..256].iter().all(|&b| b == self.0[0])
                && self.0[len - 6..len - 4] == *b"SC" =>
            {
                Some(Rom4KSc)
            }
            4096 if self.fc() => Some(Fc),
            4096 if self.abs(&[0xad], &[0x0cb8]) => Some(Gl),
            4096 if self.mirror() => Some(Rom2K),
            8192 => self.eight_kib(),
            12_288 => self.e7().then_some(E7),
            16_384 if self.sc() => Some(F6Sc),
            16_384 if self.e7() => Some(E7),
            16_384 if self.fc() => Some(Fc),
            16_384 => self
                .three_e()
                .or_else(|| self.hits(&[0xad, 0xf1, 0xff, 0x60], 1).then_some(Jane)),
            24_576 | 28_672 => self.hits(&[0xa9, 0xfd, 0x85, 8], 1).then_some(Devc),
            29_696 => Probes(&self.0[..1024])
                .any(&[&[0xa0, 0xc1, 0x1f, 0xe0], &[0x00, 0x80, 0x02, 0xe0]])
                .then_some(Fa2),
            32_768 | 61_440 if self.hits(b"LENIN", 1) => Some(Cty),
            32_768 => self.cdf().or_else(|| {
                if self.hits(b"DPC+", 2) {
                    Some(DpcPlus)
                } else if self.sc() {
                    Some(F4Sc)
                } else if let Some(scheme) = self.three_e() {
                    Some(scheme)
                } else if self.three_f() {
                    Some(ThreeF)
                } else if self.hits(b"BUS", 2) {
                    Some(Bus)
                } else if self.0[29_696..].iter().all(|&byte| byte == 0) {
                    Some(Fa2)
                } else if self.fc() {
                    Some(Fc)
                } else {
                    None
                }
            }),
            65_536 | 131_072 | 262_144 | 524_288 => self.large(),
            _ => self.three_e().or_else(|| self.three_f().then_some(ThreeF)),
        }
    }
}

fn valid_ar_block(block: &[u8]) -> bool {
    let header = &block[0x2000..];
    let page_count = usize::from(header[3]);
    let checksum = |bytes: &[u8]| bytes.iter().fold(0_u8, |sum, &byte| sum.wrapping_add(byte));
    (1..=24).contains(&page_count)
        && checksum(&header[..8]) == 0x55
        && (0..page_count).all(|page| {
            let map = header[0x10 + page];
            let stored = header[0x40 + page];
            let payload = &block[page * 256..][..256];
            map & 3 != 3 && checksum(payload).wrapping_add(map).wrapping_add(stored) == 0x55
        })
}

pub(super) fn probe(image: &[u8]) -> Option<(Scheme, MapperSource)> {
    use Scheme::{
        Ar, Dpc, DpcPlus, Elf, F0, F4, F6, F8, Fa, Fa2, Gl, Mdm, Mvc, Rom2K, Rom4K, Sb, ThreeEPlus,
        WdSw,
    };
    let len = image.len();
    let probes = Probes(image);
    let signature = |scheme| (scheme, MapperSource::Signature);
    let size = |scheme| (scheme, MapperSource::Size);
    if arm_elf_header(image) {
        return Some(signature(Elf));
    }
    if len == 6144 {
        return Some(if probes.abs(&[0xad], &[0x0cb8]) {
            signature(Gl)
        } else {
            size(Ar)
        });
    }
    if len > 0 && len % 8448 == 0 && image.chunks_exact(8448).all(valid_ar_block) {
        return Some(signature(Ar));
    }
    let prefix = Probes(&image[..len.min(8192)]);
    if probes.hits(b"TJ3E", 1) {
        return Some(signature(ThreeEPlus));
    }
    if prefix.hits(b"MDMC", 1) {
        return Some(signature(Mdm));
    }
    if image.starts_with(b"MovieCart")
        || image.starts_with(b"MVC\0")
        || image
            .get(1..)
            .is_some_and(|bytes| bytes.starts_with(b"MVC\0"))
    {
        return Some(signature(Mvc));
    }
    probes.signature().map(signature).or_else(|| {
        Some(size(match len {
            1..=2048 => Rom2K,
            4096 => Rom4K,
            8192 => F8,
            8195 => WdSw,
            10_240..=10_496 => Dpc,
            12_288 => Fa,
            16_384 => F6,
            24_576 | 28_672 => Fa2,
            29_696 => DpcPlus,
            32_768 => F4,
            65_536 => F0,
            131_072 | 262_144 => Sb,
            // This includes unmatched 60 KiB images. F4 requires exactly 32 KiB,
            // and R-CART §16 leaves images without a valid fallback unresolved.
            _ => return None,
        }))
    })
}
