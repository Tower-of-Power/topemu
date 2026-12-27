// SPDX-License-Identifier: MPL-2.0
//! Portable `Pod` state snapshot and validation for the S+core 7 processor
//! (`SCR7` v1, registered in `schemas/shared.lock`). Cache line payloads live
//! in two separate 4 KiB memory blocks (I-cache and D-cache) while tags,
//! replacement/lock bits, registers, write buffer and restartable bus phases
//! live in [`Snapshot`].

use top_state::{Pod, StateError};

use crate::memory::{
    Access, AfterDrain, Cache, Fill, Line, Phase, Posted, Set, Target, WriteBuffer,
};
use crate::{Kind, Registers, Request, Score7, Site, Width};

/// Bytes in each 4 KiB cache data RAM (128 sets × 2 ways × 4 words × 4 bytes).
pub const CACHE_BYTES: usize = 128 * 2 * 4 * 4;

/// `Pod` encoding of a bus [`Request`], shared with board-level arbiter state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct RequestState {
    #[id(1)]
    pub address: u32,
    #[id(2)]
    pub kind: u8,
    #[id(3)]
    pub mask: u32,
    #[id(4)]
    pub data: u32,
}

// Bound state structs cannot derive Default (tools/arch_lint.py).
#[allow(clippy::derivable_impls)]
impl Default for RequestState {
    fn default() -> Self {
        Self {
            address: 0,
            kind: 0,
            mask: 0,
            data: 0,
        }
    }
}

impl RequestState {
    #[must_use]
    pub const fn from_request(req: Request) -> Self {
        Self {
            address: req.address,
            kind: match req.kind {
                Kind::Fetch => 0,
                Kind::Load => 1,
                Kind::Store => 2,
            },
            mask: req.mask,
            data: req.data,
        }
    }

    /// # Errors
    /// Rejects unknown bus request kinds.
    pub const fn to_request(self) -> Result<Request, StateError> {
        let kind = match self.kind {
            0 => Kind::Fetch,
            1 => Kind::Load,
            2 => Kind::Store,
            _ => return Err(StateError::InvalidScalar),
        };
        Ok(Request {
            address: self.address,
            kind,
            mask: self.mask,
            data: self.data,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct SiteState {
    #[id(1)]
    pc: u32,
    #[id(2)]
    width: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct PostedState {
    #[id(1)]
    request: RequestState,
    #[id(2)]
    site: SiteState,
}

#[allow(clippy::derivable_impls)]
impl Default for PostedState {
    fn default() -> Self {
        Self {
            request: RequestState::default(),
            site: SiteState { pc: 0, width: 0 },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct AccessState {
    #[id(1)]
    request: RequestState,
    #[id(2)]
    target_tag: u8,
    #[id(3)]
    dst: u8,
    #[id(4)]
    dst_valid: bool,
    #[id(5)]
    bits: u8,
    #[id(6)]
    flag: bool,
    #[id(7)]
    extra: u32,
    #[id(8)]
    update_reg: u8,
    #[id(9)]
    update_val: u32,
    #[id(10)]
    update_valid: bool,
    #[id(11)]
    alignment: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct PhaseState {
    #[id(1)]
    tag: u8,
    #[id(2)]
    access: AccessState,
    #[id(3)]
    fill_words: [u32; 4],
    #[id(4)]
    fill_index: u8,
    #[id(5)]
    commit_word: u32,
    #[id(6)]
    after_drain: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct CacheSetMeta {
    #[id(1)]
    base0: Option<u32>,
    #[id(2)]
    base1: Option<u32>,
    #[id(3)]
    locked: bool,
    #[id(4)]
    victim: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct RegistersState {
    #[id(1)]
    pc: u32,
    #[id(2)]
    gpr: [u32; 32],
    #[id(3)]
    cr: [u32; 32],
    #[id(4)]
    sr: [u32; 3],
    #[id(5)]
    ceh: u32,
    #[id(6)]
    cel: u32,
}

/// Complete scalar state of [`Score7`], paired with the two 4 KiB cache data
/// blocks.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Snapshot {
    #[id(1)]
    regs: RegistersState,
    #[id(2)]
    phase: PhaseState,
    #[id(3)]
    width: u8,
    #[id(4)]
    icache: [CacheSetMeta; 128],
    #[id(5)]
    dcache: [CacheSetMeta; 128],
    #[id(6)]
    writes: [Option<PostedState>; 4],
    #[id(7)]
    writes_len: u8,
    #[id(8)]
    writes_age: u8,
    #[id(9)]
    atomic: bool,
    #[id(10)]
    sleeping: bool,
    #[id(11)]
    nmi: bool,
}

const ZERO_ACCESS: AccessState = AccessState {
    request: RequestState {
        address: 0,
        kind: 0,
        mask: 0,
        data: 0,
    },
    target_tag: 0,
    dst: 0,
    dst_valid: false,
    bits: 0,
    flag: false,
    extra: 0,
    update_reg: 0,
    update_val: 0,
    update_valid: false,
    alignment: 0,
};

const fn encode_width(width: Option<Width>) -> u8 {
    match width {
        None => 0,
        Some(Width::Compact) => 1,
        Some(Width::Long) => 2,
        Some(Width::Parallel(false)) => 3,
        Some(Width::Parallel(true)) => 4,
    }
}

const fn decode_width(raw: u8) -> Result<Option<Width>, StateError> {
    match raw {
        0 => Ok(None),
        1 => Ok(Some(Width::Compact)),
        2 => Ok(Some(Width::Long)),
        3 => Ok(Some(Width::Parallel(false))),
        4 => Ok(Some(Width::Parallel(true))),
        _ => Err(StateError::InvalidScalar),
    }
}

fn encode_access(access: Access) -> AccessState {
    let (target_tag, dst, dst_valid, bits, flag, extra) = match access.target {
        Target::Fetch => (0, 0, false, 0, false, 0),
        Target::Load { dst, bits, signed } => (
            1,
            u8::try_from(dst).unwrap_or(0),
            true,
            u8::try_from(bits).unwrap_or(0),
            signed,
            0,
        ),
        Target::Store => (2, 0, false, 0, false, 0),
        Target::Atomic(dst) => (3, u8::try_from(dst).unwrap_or(0), true, 0, false, 0),
        Target::LoadCombine { dst, shift } => (
            4,
            dst.map_or(0, |d| u8::try_from(d).unwrap_or(0)),
            dst.is_some(),
            u8::try_from(shift).unwrap_or(0),
            false,
            0,
        ),
        Target::StoreCombine(word) => (5, 0, false, 0, false, word),
        Target::Prefetch { instruction, lock } => (6, 0, false, 0, instruction, u32::from(lock)),
    };
    let (update_reg, update_val, update_valid) = match access.update {
        Some((reg, val)) => (u8::try_from(reg).unwrap_or(0), val, true),
        None => (0, 0, false),
    };
    AccessState {
        request: RequestState::from_request(access.request),
        target_tag,
        dst,
        dst_valid,
        bits,
        flag,
        extra,
        update_reg,
        update_val,
        update_valid,
        alignment: u8::try_from(access.alignment).unwrap_or(0),
    }
}

fn decode_access(s: AccessState) -> Result<Access, StateError> {
    let request = s.request.to_request()?;
    if !matches!(s.alignment, 0 | 1 | 3) {
        return Err(StateError::InvalidScalar);
    }
    let update = if s.update_valid {
        if s.update_reg >= 32 {
            return Err(StateError::InvalidScalar);
        }
        Some((usize::from(s.update_reg), s.update_val))
    } else {
        if s.update_reg != 0 || s.update_val != 0 {
            return Err(StateError::InvalidScalar);
        }
        None
    };
    let target = match s.target_tag {
        0 => Target::Fetch,
        1 => {
            if !s.dst_valid || s.dst >= 32 || !matches!(s.bits, 8 | 16 | 32) {
                return Err(StateError::InvalidScalar);
            }
            Target::Load {
                dst: usize::from(s.dst),
                bits: u32::from(s.bits),
                signed: s.flag,
            }
        }
        2 => Target::Store,
        3 => {
            if !s.dst_valid || s.dst >= 32 {
                return Err(StateError::InvalidScalar);
            }
            Target::Atomic(usize::from(s.dst))
        }
        4 => {
            if (s.dst_valid && s.dst >= 32)
                || (!s.dst_valid && s.dst != 0)
                || !matches!(s.bits, 0 | 8 | 16 | 24)
            {
                return Err(StateError::InvalidScalar);
            }
            Target::LoadCombine {
                dst: s.dst_valid.then_some(usize::from(s.dst)),
                shift: u32::from(s.bits),
            }
        }
        5 => Target::StoreCombine(s.extra),
        6 => {
            if s.extra > 1 {
                return Err(StateError::InvalidScalar);
            }
            Target::Prefetch {
                instruction: s.flag,
                lock: s.extra != 0,
            }
        }
        _ => return Err(StateError::InvalidScalar),
    };
    Ok(Access {
        request,
        target,
        update,
        alignment: u32::from(s.alignment),
    })
}

fn encode_phase(phase: Phase) -> PhaseState {
    match phase {
        Phase::Start => PhaseState {
            tag: 0,
            access: ZERO_ACCESS,
            fill_words: [0; 4],
            fill_index: 0,
            commit_word: 0,
            after_drain: 0,
        },
        Phase::Access(access) => PhaseState {
            tag: 1,
            access: encode_access(access),
            fill_words: [0; 4],
            fill_index: 0,
            commit_word: 0,
            after_drain: 0,
        },
        Phase::Fill(fill) => PhaseState {
            tag: 2,
            access: encode_access(fill.access),
            fill_words: fill.words,
            fill_index: u8::try_from(fill.index).unwrap_or(0),
            commit_word: 0,
            after_drain: 0,
        },
        Phase::Commit(access, word) => PhaseState {
            tag: 3,
            access: encode_access(access),
            fill_words: [0; 4],
            fill_index: 0,
            commit_word: word,
            after_drain: 0,
        },
        Phase::Drain(after) => PhaseState {
            tag: 4,
            access: ZERO_ACCESS,
            fill_words: [0; 4],
            fill_index: 0,
            commit_word: 0,
            after_drain: match after {
                AfterDrain::Continue => 0,
                AfterDrain::Toggle => 1,
                AfterDrain::Sleep => 2,
            },
        },
    }
}

fn decode_phase(s: PhaseState) -> Result<Phase, StateError> {
    match s.tag {
        0 => Ok(Phase::Start),
        1 => Ok(Phase::Access(decode_access(s.access)?)),
        2 => {
            if s.fill_index >= 4 {
                return Err(StateError::InvalidScalar);
            }
            Ok(Phase::Fill(Fill {
                access: decode_access(s.access)?,
                words: s.fill_words,
                index: u32::from(s.fill_index),
            }))
        }
        3 => Ok(Phase::Commit(decode_access(s.access)?, s.commit_word)),
        4 => {
            let after = match s.after_drain {
                0 => AfterDrain::Continue,
                1 => AfterDrain::Toggle,
                2 => AfterDrain::Sleep,
                _ => return Err(StateError::InvalidScalar),
            };
            Ok(Phase::Drain(after))
        }
        _ => Err(StateError::InvalidScalar),
    }
}

fn encode_cache_meta(cache: &Cache) -> [CacheSetMeta; 128] {
    core::array::from_fn(|i| {
        let set = &cache.0[i];
        CacheSetMeta {
            base0: set.ways[0].base,
            base1: set.ways[1].base,
            locked: set.locked,
            victim: u8::try_from(set.victim).unwrap_or(0),
        }
    })
}

fn write_cache_ram(cache: &Cache, out: &mut [u8; CACHE_BYTES]) {
    let mut offset = 0;
    for set in &cache.0 {
        for way in &set.ways {
            for word in way.words {
                out[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
                offset += 4;
            }
        }
    }
}

fn validate_cache_meta(meta: &[CacheSetMeta; 128]) -> Result<(), StateError> {
    for set in meta {
        if set.victim > 1
            || set.base0.is_some_and(|b| b & 15 != 0)
            || set.base1.is_some_and(|b| b & 15 != 0)
        {
            return Err(StateError::InvalidScalar);
        }
    }
    Ok(())
}

fn decode_cache(meta: &[CacheSetMeta; 128], ram: &[u8; CACHE_BYTES]) -> Result<Cache, StateError> {
    validate_cache_meta(meta)?;
    let mut sets = [Set::default(); 128];
    let mut offset = 0;
    for (set, m) in sets.iter_mut().zip(meta.iter()) {
        let mut read_words = || {
            let mut words = [0_u32; 4];
            for w in &mut words {
                *w = u32::from_le_bytes([
                    ram[offset],
                    ram[offset + 1],
                    ram[offset + 2],
                    ram[offset + 3],
                ]);
                offset += 4;
            }
            words
        };
        set.ways[0] = Line {
            base: m.base0,
            words: read_words(),
        };
        set.ways[1] = Line {
            base: m.base1,
            words: read_words(),
        };
        set.locked = m.locked;
        set.victim = usize::from(m.victim);
    }
    Ok(Cache(sets))
}

impl Score7 {
    /// Capture the processor scalar state (excluding the two 4 KiB cache data
    /// blocks).
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let writes = core::array::from_fn(|i| {
            self.writes.queue[i].map(|p| PostedState {
                request: RequestState::from_request(p.request),
                site: SiteState {
                    pc: p.site.pc,
                    width: encode_width(p.site.width),
                },
            })
        });
        Snapshot {
            regs: RegistersState {
                pc: self.regs.pc,
                gpr: self.regs.gpr,
                cr: self.regs.cr,
                sr: self.regs.sr,
                ceh: self.regs.ceh,
                cel: self.regs.cel,
            },
            phase: encode_phase(self.phase),
            width: encode_width(self.width),
            icache: encode_cache_meta(&self.instruction),
            dcache: encode_cache_meta(&self.data),
            writes,
            writes_len: u8::try_from(self.writes.len).unwrap_or(0),
            writes_age: self.writes.age,
            atomic: self.atomic,
            sleeping: self.sleeping,
            nmi: self.nmi,
        }
    }

    /// Export the 4 KiB instruction cache data array in little-endian word order.
    pub fn write_icache_ram(&self, out: &mut [u8; CACHE_BYTES]) {
        write_cache_ram(&self.instruction, out);
    }

    /// Export the 4 KiB data cache data array in little-endian word order.
    pub fn write_dcache_ram(&self, out: &mut [u8; CACHE_BYTES]) {
        write_cache_ram(&self.data, out);
    }

    /// Validate a [`Snapshot`] without requiring the cache data arrays.
    ///
    /// # Errors
    /// Rejects invalid phases, widths, write-buffer invariants or unaligned
    /// cache tags.
    pub fn validate_snapshot(s: &Snapshot) -> Result<(), StateError> {
        let _ = decode_width(s.width)?;
        let _ = decode_phase(s.phase)?;
        validate_cache_meta(&s.icache)?;
        validate_cache_meta(&s.dcache)?;
        if s.writes_len > 4 {
            return Err(StateError::InvalidScalar);
        }
        for (i, slot) in s.writes.iter().enumerate() {
            let expected = i < usize::from(s.writes_len);
            if slot.is_some() != expected {
                return Err(StateError::InvalidScalar);
            }
            if let Some(p) = slot {
                let _ = p.request.to_request()?;
                let _ = decode_width(p.site.width)?;
            }
        }
        Ok(())
    }

    /// Reconstruct a live processor from a validated [`Snapshot`] and the two
    /// 4 KiB cache data blocks.
    ///
    /// # Errors
    /// Rejects any scalar that fails [`Self::validate_snapshot`] or a cache
    /// slice whose length is not [`CACHE_BYTES`].
    pub fn from_snapshot(
        s: &Snapshot,
        icache_ram: &[u8],
        dcache_ram: &[u8],
    ) -> Result<Self, StateError> {
        let icache_ram: &[u8; CACHE_BYTES] =
            icache_ram.try_into().map_err(|_| StateError::Layout)?;
        let dcache_ram: &[u8; CACHE_BYTES] =
            dcache_ram.try_into().map_err(|_| StateError::Layout)?;
        Self::validate_snapshot(s)?;
        let width = decode_width(s.width)?;
        let phase = decode_phase(s.phase)?;
        let instruction = decode_cache(&s.icache, icache_ram)?;
        let data = decode_cache(&s.dcache, dcache_ram)?;
        let mut queue = [None; 4];
        for (dst, src) in queue.iter_mut().zip(s.writes.iter()) {
            if let Some(p) = src {
                *dst = Some(Posted {
                    request: p.request.to_request()?,
                    site: Site {
                        pc: p.site.pc,
                        width: decode_width(p.site.width)?,
                    },
                });
            }
        }
        Ok(Self {
            regs: Registers {
                pc: s.regs.pc,
                gpr: s.regs.gpr,
                cr: s.regs.cr,
                sr: s.regs.sr,
                ceh: s.regs.ceh,
                cel: s.regs.cel,
            },
            phase,
            width,
            instruction,
            data,
            writes: WriteBuffer {
                queue,
                len: usize::from(s.writes_len),
                age: s.writes_age,
            },
            atomic: s.atomic,
            sleeping: s.sleeping,
            nmi: s.nmi,
        })
    }
}
