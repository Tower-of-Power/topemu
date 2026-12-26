// SPDX-License-Identifier: MPL-2.0
//! Hosted third-party libretro memory adapter (`rc_libretro`) and ADR-0006 Q19
//! eligibility helpers.
//!
//! # Overview
//!
//! Hosted third-party libretro cores expose guest memory either through
//! `SET_MEMORY_MAPS` descriptors or via fallback `RETRO_MEMORY_SYSTEM_RAM` and
//! `RETRO_MEMORY_SAVE_RAM` buffers. This module provides:
//!
//! - [`HostedMemoryRegion`]: owned snapshot of one `SET_MEMORY_MAPS`
//!   descriptor and its backing bytes.
//! - [`HostedAchievementMemory`]: side-effect-free [`AchievementMemory`]
//!   implementation backed by `top_rcheevos::libretro`
//!   (`rc_libretro_memory_init` / `rc_libretro_memory_read`), with automatic
//!   fallback to raw `SYSTEM_RAM` / `SAVE_RAM` buffers when no memory map is
//!   published.
//! - [`hosted_console_for_core`]: case-insensitive mapping from standard
//!   libretro `.info` `systemname` strings and ROM file extensions to
//!   supported [`AchievementConsole`] variants (`None` for unsupported or
//!   ambiguous systems).
//! - [`evaluate_hosted_eligibility`]: helper that builds [`HostedCoreInfo`]
//!   and [`EligibilityRequest`] and delegates to [`EligibilityPolicy::evaluate`]
//!   so ADR-0006 Q19's empty-by-default Hardcore allowlist always runs ahead of
//!   `rc_libretro` denylist and disallowed-option checks.
//!
//! # Behaviour and quirks
//!
//! 1. **Zero `unsafe` code.** `top-achievements` declares
//!    `#![forbid(unsafe_code)]`. [`HostedAchievementMemory`] owns all region
//!    buffers directly and constructs transient
//!    [`top_rcheevos::libretro::LibretroMemoryRegions`] views strictly inside
//!    each initialization/read call, avoiding self-referential structs and
//!    dangling pointers \[3].
//! 2. **Descriptor bounds clamping.** Before handing a [`HostedMemoryRegion`]
//!    to `rc_libretro_memory_init`, `offset` and `len` are clamped against
//!    `data.len()` so malformed descriptors cannot cause out-of-bounds reads
//!    inside `rc_libretro` \[3].
//! 3. **Fallback raw RAM mapping.** Cores that omit `SET_MEMORY_MAPS` (or
//!    publish descriptors that `rc_libretro` cannot map) fall back to
//!    `rc_libretro_memory_init` via the unmapped `SYSTEM_RAM` / `SAVE_RAM`
//!    callback \[3].
//! 4. **Multi-system Sega disambiguation.** Unambiguous cartridge extensions
//!    are resolved before `.info` `systemname` strings so multi-system cores
//!    (such as `"Sega 8/16-bit"` and `"Sega MS/MD/CD/32X"`) select the active
//!    console without guessing when no distinguishing extension is present;
//!    32X CD maps to [`AchievementConsole::SegaCd`] (console ID 9, `U-0084`)
//!    \[2]\[4].
//! 5. **Q19 allowlist alignment.** [`evaluate_hosted_eligibility`] passes
//!    `core_version` into [`HostedCoreInfo::build_id`] so allowlist matching
//!    matches `HostedCoreEligibility::is_hardcore_eligible(core_name,
//!    core_version, console_id)` in `top-libretro-host` \[1]\[5]\[6].
//!
//! # Known unknowns
//!
//! - None specific to this adapter; see crate root for `U-3200` and `U-3201`.
//!
//! # References
//!
//! 1. `docs/adr/0006-frontend-core-contract-and-video-backends.md` §§1.5–1.6,
//!    Q19.
//! 2. `docs/adr/0022-retroachievements.md:1-222`.
//! 3. `crates/top-rcheevos/src/libretro.rs:1-173`.
//! 4. `crates/top-host-api/src/achievements.rs:1-121`.
//! 5. `crates/top-achievements/src/policy.rs:1-287`.
//! 6. `crates/top-libretro-host/src/eligibility.rs:1-168`.

use top_host_api::achievements::{AchievementConsole, AchievementMemory};
use top_host_api::wire::Entry;
use top_rcheevos::libretro::{LibretroMemoryRegions, MemoryDescriptor, memory_type};

use crate::media::ContentIdentity;
use crate::policy::{EligibilityDecision, EligibilityPolicy, EligibilityRequest, HostedCoreInfo};

/// Standard libretro `RETRO_MEMDESC_SYSTEM_RAM` flag (`1 << 2`).
const RETRO_MEMDESC_SYSTEM_RAM: u64 = 1 << 2;
/// Standard libretro `RETRO_MEMDESC_SAVE_RAM` flag (`1 << 3`).
const RETRO_MEMDESC_SAVE_RAM: u64 = 1 << 3;

/// Owned copy of one libretro `SET_MEMORY_MAPS` descriptor and its backing
/// byte buffer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostedMemoryRegion {
    /// Libretro `RETRO_MEMDESC_*` flag bitmask.
    pub flags: u64,
    /// Byte offset inside `data` corresponding to `start`.
    pub offset: usize,
    /// Guest bus start address of this memory region.
    pub start: usize,
    /// Libretro address-selection bitmask (`0` for direct `[start, start + len)` matching).
    pub select: usize,
    /// Libretro disconnected/mirrored address bits mask.
    pub disconnect: usize,
    /// Mapped byte length starting at `data[offset..]`.
    pub len: usize,
    /// Owned backing storage for this memory descriptor.
    pub data: Vec<u8>,
}

impl HostedMemoryRegion {
    /// Constructs a `SYSTEM_RAM` region owning `data` at `start = 0`.
    #[must_use]
    pub fn from_system_ram(data: Vec<u8>) -> Self {
        let len = data.len();
        Self {
            flags: RETRO_MEMDESC_SYSTEM_RAM,
            offset: 0,
            start: 0,
            select: 0,
            disconnect: 0,
            len,
            data,
        }
    }

    /// Constructs a `SAVE_RAM` region owning `data` at `start = 0`.
    #[must_use]
    pub fn from_save_ram(data: Vec<u8>) -> Self {
        let len = data.len();
        Self {
            flags: RETRO_MEMDESC_SAVE_RAM,
            offset: 0,
            start: 0,
            select: 0,
            disconnect: 0,
            len,
            data,
        }
    }

    /// Sets the guest bus start address for this descriptor.
    #[must_use]
    pub fn with_start(mut self, start: usize) -> Self {
        self.start = start;
        self
    }

    /// Translates this owned region into a safe borrowed [`MemoryDescriptor`],
    /// clamping `offset` and `len` against `self.data.len()`.
    fn as_libretro_descriptor(&self) -> MemoryDescriptor<'_> {
        let available = self.data.get(self.offset..).unwrap_or(&[]);
        let effective_len = self.len.min(available.len());
        MemoryDescriptor {
            flags: self.flags,
            data: &available[..effective_len],
            offset: 0,
            start: self.start,
            select: self.select,
            disconnect: self.disconnect,
            len: effective_len,
            addrspace: None,
        }
    }
}

/// Borrowed view of one libretro `SET_MEMORY_MAPS` descriptor and its backing
/// byte slice, used to capture only the `rc_libretro`-mapped blocks on the
/// core thread without copying unmapped descriptors such as large ROM windows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostedMemoryRegionSlice<'a> {
    /// Libretro `RETRO_MEMDESC_*` flag bitmask.
    pub flags: u64,
    /// Byte offset inside `data` corresponding to `start`.
    pub offset: usize,
    /// Guest bus start address of this memory region.
    pub start: usize,
    /// Libretro address-selection bitmask (`0` for direct `[start, start + len)` matching).
    pub select: usize,
    /// Libretro disconnected/mirrored address bits mask.
    pub disconnect: usize,
    /// Mapped byte length starting at `data[offset..]`.
    pub len: usize,
    /// Borrowed backing storage for this memory descriptor.
    pub data: &'a [u8],
    /// Optional libretro address space label.
    pub addrspace: Option<&'a str>,
}

impl<'a> HostedMemoryRegionSlice<'a> {
    /// Translates this borrowed region into a safe [`MemoryDescriptor`],
    /// clamping `offset` and `len` against `self.data.len()`.
    fn as_libretro_descriptor(&self) -> MemoryDescriptor<'a> {
        let available = self.data.get(self.offset..).unwrap_or(&[]);
        let effective_len = self.len.min(available.len());
        MemoryDescriptor {
            flags: self.flags,
            data: &available[..effective_len],
            offset: 0,
            start: self.start,
            select: self.select,
            disconnect: self.disconnect,
            len: effective_len,
            addrspace: self.addrspace,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct CapturedBlock {
    size: usize,
    data: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum BackingMemory {
    MemoryMap(Vec<HostedMemoryRegion>),
    RawBuffers {
        system_ram: Vec<u8>,
        save_ram: Vec<u8>,
    },
    CapturedBlocks(Vec<CapturedBlock>),
}

/// Side-effect-free [`AchievementMemory`] adapter for hosted third-party
/// libretro cores backed by `top_rcheevos::libretro` (`rc_libretro_memory_init`).
///
/// Owns all backing region buffers in safe Rust and borrows them strictly for
/// the duration of each `rc_libretro` call, avoiding self-referential lifetimes
/// and dangling pointers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostedAchievementMemory {
    console: AchievementConsole,
    backing: BackingMemory,
    is_mapped: bool,
    mapped_region_count: u32,
    total_size: usize,
}

impl HostedAchievementMemory {
    /// Initializes a hosted achievement memory adapter from libretro
    /// `SET_MEMORY_MAPS` descriptors.
    ///
    /// If `regions` is empty or `rc_libretro_memory_init` maps no valid regions
    /// for `console`, the adapter stays valid with `is_mapped() == false` and
    /// safely returns `0` bytes from
    /// [`AchievementMemory::read_achievement_memory`].
    #[must_use]
    pub fn from_memory_map(
        console: AchievementConsole,
        regions: impl Into<Vec<HostedMemoryRegion>>,
    ) -> Self {
        Self::new_with_backing(console, BackingMemory::MemoryMap(regions.into()))
    }

    /// Initializes a hosted achievement memory adapter from raw libretro
    /// `SYSTEM_RAM` and `SAVE_RAM` byte buffers (fallback when a core does not
    /// publish `SET_MEMORY_MAPS`).
    #[must_use]
    pub fn from_raw_memory(
        console: AchievementConsole,
        system_ram: impl Into<Vec<u8>>,
        save_ram: impl Into<Vec<u8>>,
    ) -> Self {
        Self::new_with_backing(
            console,
            BackingMemory::RawBuffers {
                system_ram: system_ram.into(),
                save_ram: save_ram.into(),
            },
        )
    }

    /// Initializes from `SET_MEMORY_MAPS` descriptors when non-empty and
    /// mappable by `rc_libretro`, otherwise falls back to raw `SYSTEM_RAM` and
    /// `SAVE_RAM` buffers.
    #[must_use]
    pub fn from_memory_map_or_raw(
        console: AchievementConsole,
        regions: impl Into<Vec<HostedMemoryRegion>>,
        system_ram: impl Into<Vec<u8>>,
        save_ram: impl Into<Vec<u8>>,
    ) -> Self {
        let regions = regions.into();
        if !regions.is_empty() {
            let mapped = Self::from_memory_map(console, regions);
            if mapped.is_mapped() {
                return mapped;
            }
        }
        Self::from_raw_memory(console, system_ram, save_ram)
    }

    /// Resolves `SET_MEMORY_MAPS` slices (or falls back to raw `SYSTEM_RAM` /
    /// `SAVE_RAM` slices) through `rc_libretro_memory_init` and copies only the
    /// mapped region blocks into owned storage, preserving null-filler gaps.
    #[must_use]
    pub fn capture_from_slices(
        console: AchievementConsole,
        regions: &[HostedMemoryRegionSlice<'_>],
        system_ram: &[u8],
        save_ram: &[u8],
    ) -> Self {
        let console_id = console.console_id();
        let mapped = if regions.is_empty() {
            None
        } else {
            let descs: Vec<MemoryDescriptor<'_>> = regions
                .iter()
                .map(HostedMemoryRegionSlice::as_libretro_descriptor)
                .collect();
            LibretroMemoryRegions::from_memory_map(console_id, &descs)
        }
        .or_else(|| {
            if system_ram.is_empty() && save_ram.is_empty() {
                return None;
            }
            LibretroMemoryRegions::from_core_memory(console_id, |mem_type| match mem_type {
                memory_type::SYSTEM_RAM if !system_ram.is_empty() => Some(system_ram),
                memory_type::SAVE_RAM if !save_ram.is_empty() => Some(save_ram),
                _ => None,
            })
        });
        if let Some(mapped) = mapped {
            let blocks = mapped
                .blocks()
                .map(|(size, slice)| CapturedBlock {
                    size,
                    data: slice.map(<[u8]>::to_vec),
                })
                .collect();
            Self {
                console,
                backing: BackingMemory::CapturedBlocks(blocks),
                is_mapped: true,
                mapped_region_count: mapped.count(),
                total_size: mapped.total_size(),
            }
        } else {
            Self {
                console,
                backing: BackingMemory::CapturedBlocks(Vec::new()),
                is_mapped: false,
                mapped_region_count: 0,
                total_size: 0,
            }
        }
    }

    /// Returns the target `RetroAchievements` console.
    #[must_use]
    pub const fn console(&self) -> AchievementConsole {
        self.console
    }

    /// Returns `true` if `rc_libretro_memory_init` mapped at least one valid
    /// memory region for this adapter.
    #[must_use]
    pub const fn is_mapped(&self) -> bool {
        self.is_mapped
    }

    /// Returns the number of region slots populated by `rc_libretro`.
    #[must_use]
    pub const fn mapped_region_count(&self) -> u32 {
        self.mapped_region_count
    }

    /// Returns the total byte span exposed across mapped `rc_libretro` slots.
    #[must_use]
    pub const fn total_size(&self) -> usize {
        self.total_size
    }

    fn new_with_backing(console: AchievementConsole, backing: BackingMemory) -> Self {
        let mut memory = Self {
            console,
            backing,
            is_mapped: false,
            mapped_region_count: 0,
            total_size: 0,
        };
        if let Some((count, total_size)) =
            memory.with_regions(|mapped| (mapped.count(), mapped.total_size()))
        {
            memory.is_mapped = true;
            memory.mapped_region_count = count;
            memory.total_size = total_size;
        }
        memory
    }

    fn with_regions<R>(&self, f: impl FnOnce(&LibretroMemoryRegions<'_>) -> R) -> Option<R> {
        let console_id = self.console.console_id();
        match &self.backing {
            BackingMemory::MemoryMap(regions) => {
                if regions.is_empty() {
                    return None;
                }
                let descs: Vec<MemoryDescriptor<'_>> = regions
                    .iter()
                    .map(HostedMemoryRegion::as_libretro_descriptor)
                    .collect();
                let mapped = LibretroMemoryRegions::from_memory_map(console_id, &descs)?;
                Some(f(&mapped))
            }
            BackingMemory::RawBuffers {
                system_ram,
                save_ram,
            } => {
                let sys = system_ram.as_slice();
                let save = save_ram.as_slice();
                if sys.is_empty() && save.is_empty() {
                    return None;
                }
                let mapped =
                    LibretroMemoryRegions::from_core_memory(
                        console_id,
                        |mem_type| match mem_type {
                            memory_type::SYSTEM_RAM if !sys.is_empty() => Some(sys),
                            memory_type::SAVE_RAM if !save.is_empty() => Some(save),
                            _ => None,
                        },
                    )?;
                Some(f(&mapped))
            }
            BackingMemory::CapturedBlocks(_) => None,
        }
    }
}

impl AchievementMemory for HostedAchievementMemory {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(self.console)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        if !self.is_mapped || out.is_empty() {
            return 0;
        }
        let Ok(mut remaining_addr) = usize::try_from(address) else {
            return 0;
        };
        if remaining_addr >= self.total_size {
            return 0;
        }
        if let BackingMemory::CapturedBlocks(blocks) = &self.backing {
            // Mirrors `rc_libretro_memory_read` (`rc_libretro.c:400-438`):
            // advance across blocks, stop at null-filler gaps, and preserve
            // trailing bytes of `out`.
            let mut copied = 0usize;
            for block in blocks {
                if remaining_addr >= block.size {
                    remaining_addr -= block.size;
                    continue;
                }
                let Some(data) = block.data.as_deref() else {
                    break;
                };
                let avail = data.len().saturating_sub(remaining_addr);
                if avail == 0 {
                    break;
                }
                let count = avail.min(out.len() - copied);
                out[copied..copied + count]
                    .copy_from_slice(&data[remaining_addr..remaining_addr + count]);
                copied += count;
                if copied == out.len() {
                    break;
                }
                remaining_addr = 0;
            }
            return copied;
        }
        self.with_regions(|mapped| {
            let read = mapped.read(address, out);
            usize::try_from(read).unwrap_or(0)
        })
        .unwrap_or(0)
    }
}

/// Maps a hosted libretro core's `.info` `systemname` and ROM file extension
/// (case-insensitively, stripping any optional leading `.` from `extension`)
/// to a supported [`AchievementConsole`].
///
/// Unambiguous cartridge extensions take precedence so multi-system Sega cores
/// (such as `"Sega 8/16-bit"` or `"Sega MS/MD/CD/32X"`) resolve to the active
/// console. Unknown, unsupported, or ambiguous systems return `None` so
/// `RetroAchievements` disables gracefully without guessing.
#[must_use]
pub fn hosted_console_for_core(system_name: &str, extension: &str) -> Option<AchievementConsole> {
    let ext = extension
        .trim()
        .trim_start_matches('.')
        .trim()
        .to_ascii_lowercase();

    if let Some(console) = console_for_extension(&ext) {
        return Some(console);
    }

    let sys = system_name.trim().to_ascii_lowercase();
    if sys.is_empty() {
        return None;
    }

    let is_disc_ext = matches!(ext.as_str(), "cue" | "chd" | "iso" | "m3u" | "ccd" | "toc");
    console_for_system_name(&sys, is_disc_ext)
}

fn console_for_extension(ext: &str) -> Option<AchievementConsole> {
    match ext {
        "md" | "gen" | "smd" | "mdx" | "68k" => Some(AchievementConsole::MegaDrive),
        "32x" => Some(AchievementConsole::Sega32x),
        "sms" | "bms" => Some(AchievementConsole::MasterSystem),
        "gg" => Some(AchievementConsole::GameGear),
        "sg" | "sc" => Some(AchievementConsole::Sg1000),
        "sfc" | "smc" | "swc" | "fig" => Some(AchievementConsole::Snes),
        "lnx" | "lyx" => Some(AchievementConsole::AtariLynx),
        "ngp" | "ngc" | "ngpc" | "npc" => Some(AchievementConsole::NeoGeoPocket),
        "a26" => Some(AchievementConsole::Atari2600),
        "vb" => Some(AchievementConsole::VirtualBoy),
        "chf" => Some(AchievementConsole::ChannelF),
        _ => None,
    }
}

fn console_for_system_name(sys: &str, is_disc_ext: bool) -> Option<AchievementConsole> {
    // Check compound / specific system names before shorter substrings.
    if sys.contains("neo geo cd")
        || sys.contains("neogeo cd")
        || sys.contains("neo-geo cd")
        || sys.contains("neocd")
        || sys.contains("ngcd")
    {
        return Some(AchievementConsole::NeoGeoCd);
    }
    if sys.contains("neo geo pocket")
        || sys.contains("neogeo pocket")
        || sys.contains("neo-geo pocket")
        || sys.contains("ngpc")
        || sys == "ngp"
    {
        return Some(AchievementConsole::NeoGeoPocket);
    }
    // Per U-0084, 32X CD shares RC_CONSOLE_SEGA_CD (9).
    if sys.contains("32x cd")
        || sys.contains("sega cd")
        || sys.contains("mega-cd")
        || sys.contains("mega cd")
        || sys.contains("segacd")
        || sys.contains("megacd")
    {
        return Some(AchievementConsole::SegaCd);
    }

    // Multi-system Sega cores cannot be disambiguated without an extension
    // (except disc containers on CD-capable cores).
    let is_multi_sega = sys.contains("8/16-bit")
        || sys.contains("ms/md")
        || sys.contains("ms/gg")
        || sys.contains("md/cd")
        || sys.contains("cd/32x");
    if is_multi_sega {
        return (is_disc_ext && (sys.contains("cd") || sys.contains("8/16-bit")))
            .then_some(AchievementConsole::SegaCd);
    }

    if sys.contains("32x") {
        return Some(AchievementConsole::Sega32x);
    }
    if sys.contains("mega drive") || sys.contains("megadrive") || sys.contains("genesis") {
        return Some(AchievementConsole::MegaDrive);
    }
    if sys.contains("master system") || sys.contains("mark iii") || sys.contains("power base") {
        return Some(AchievementConsole::MasterSystem);
    }
    if sys.contains("game gear") || sys.contains("gamegear") {
        return Some(AchievementConsole::GameGear);
    }
    if sys.contains("sg-1000")
        || sys.contains("sg1000")
        || sys.contains("sc-3000")
        || sys.contains("sc3000")
    {
        return Some(AchievementConsole::Sg1000);
    }
    if sys.contains("super nintendo")
        || sys.contains("super famicom")
        || sys.contains("snes")
        || sys.contains("sfc")
    {
        return Some(AchievementConsole::Snes);
    }
    if sys.contains("atari lynx") || sys.contains("atari - lynx") || sys == "lynx" {
        return Some(AchievementConsole::AtariLynx);
    }
    if sys.contains("atari 2600")
        || sys.contains("atari - 2600")
        || sys.contains("atari vcs")
        || sys == "2600"
        || sys == "vcs"
    {
        return Some(AchievementConsole::Atari2600);
    }
    if sys.contains("channel f") || sys.contains("channelf") {
        return Some(AchievementConsole::ChannelF);
    }
    if sys.contains("virtual boy") || sys.contains("virtualboy") {
        return Some(AchievementConsole::VirtualBoy);
    }

    None
}

/// Evaluates `RetroAchievements` eligibility for a hosted third-party libretro
/// core session, ensuring ADR-0006 Q19 (empty-by-default Hardcore allowlist)
/// plus `rc_libretro` system and core-option denylist checks always run.
///
/// `core_version` is passed into [`HostedCoreInfo::build_id`] so allowlist
/// matching aligns with `HostedCoreEligibility::is_hardcore_eligible(core_name,
/// core_version, console_id)` in `top-libretro-host`.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn evaluate_hosted_eligibility(
    policy: &EligibilityPolicy,
    build_id: &str,
    core_name: &str,
    core_version: &str,
    console: Option<AchievementConsole>,
    content: &ContentIdentity,
    entries: &[Entry],
    hardcore_blocker: Option<&str>,
    core_options: &[(String, String)],
) -> EligibilityDecision {
    let hosted_info = HostedCoreInfo {
        library_name: core_name.to_owned(),
        build_id: core_version.to_owned(),
        settings: core_options.to_vec(),
    };
    let request = EligibilityRequest {
        build_id,
        console,
        content,
        entries,
        hardcore_blocker,
        hosted_core: Some(&hosted_info),
    };
    policy.evaluate(&request)
}

#[cfg(test)]
mod tests {
    use top_host_api::{EnhancementClass, IntegrityReport, entry_list};

    use super::*;
    use crate::policy::HostedCoreAllowlistEntry;

    fn pattern(len: usize, mul: usize, add: usize) -> Vec<u8> {
        (0..len)
            .map(|i| {
                let value = (i.wrapping_mul(mul).wrapping_add(add) ^ (i >> 8).wrapping_mul(13))
                    & usize::from(u8::MAX);
                u8::try_from(value).unwrap_or(0)
            })
            .collect()
    }

    #[test]
    fn q19_empty_allowlist_forces_softcore_only_for_hosted_cores() {
        let policy = EligibilityPolicy::new().with_release_approval(true);
        let content = ContentIdentity::from_resolved_bytes("game.md", b"synthetic-rom", false);

        for (core_name, core_version) in [
            ("Genesis Plus GX", "1.7.4"),
            ("UnknownHostedCore", "0.1.0"),
            ("", "1.0.0"),
        ] {
            let decision = evaluate_hosted_eligibility(
                &policy,
                "topemu-1.0",
                core_name,
                core_version,
                Some(AchievementConsole::MegaDrive),
                &content,
                &[],
                None,
                &[],
            );
            assert!(
                matches!(decision, EligibilityDecision::SoftcoreOnly { .. }),
                "expected SoftcoreOnly for '{core_name}', got {decision:?}"
            );
            assert!(!decision.hardcore_allowed());
            assert!(decision.softcore_allowed());
            assert!(
                decision
                    .reason()
                    .is_some_and(|reason| reason.contains("Q19")),
                "expected Q19 refusal reason for '{core_name}', got {:?}",
                decision.reason()
            );
        }
    }

    #[test]
    fn explicit_allowlist_and_rc_libretro_options_gate_hardcore() {
        let content = ContentIdentity::from_resolved_bytes("game.md", b"synthetic-rom", false);

        let base_policy = EligibilityPolicy::new().with_hosted_core(HostedCoreAllowlistEntry {
            library_name: "Genesis Plus GX".to_owned(),
            build_id: "1.7.4".to_owned(),
            console: AchievementConsole::MegaDrive,
        });

        // Default release approval gate is false (ADR-0022 §5).
        let unapproved = evaluate_hosted_eligibility(
            &base_policy,
            "topemu-1.0",
            "Genesis Plus GX",
            "1.7.4",
            Some(AchievementConsole::MegaDrive),
            &content,
            &[],
            None,
            &[],
        );
        assert!(matches!(
            unapproved,
            EligibilityDecision::SoftcoreOnly { .. }
        ));

        let approved_policy = base_policy.with_release_approval(true);
        let allowed_options = vec![(
            "genesis_plus_gx_region_detect".to_owned(),
            "auto".to_owned(),
        )];
        let allowed = evaluate_hosted_eligibility(
            &approved_policy,
            "topemu-1.0",
            "Genesis Plus GX",
            "1.7.4",
            Some(AchievementConsole::MegaDrive),
            &content,
            &[],
            None,
            &allowed_options,
        );
        assert_eq!(allowed, EligibilityDecision::HardcoreAllowed);

        // Disallowed rc_libretro core option downgrades to SoftcoreOnly.
        let bad_options = vec![("genesis_plus_gx_region_detect".to_owned(), "pal".to_owned())];
        let downgraded = evaluate_hosted_eligibility(
            &approved_policy,
            "topemu-1.0",
            "Genesis Plus GX",
            "1.7.4",
            Some(AchievementConsole::MegaDrive),
            &content,
            &[],
            None,
            &bad_options,
        );
        assert!(matches!(
            downgraded,
            EligibilityDecision::SoftcoreOnly { .. }
        ));
    }

    #[test]
    fn allowlisted_hosted_core_enforces_integrity_and_tuple_matching() {
        let content = ContentIdentity::from_resolved_bytes("game.md", b"synthetic-rom", false);
        let approved_policy = EligibilityPolicy::new()
            .with_hosted_core(HostedCoreAllowlistEntry {
                library_name: "Genesis Plus GX".to_owned(),
                build_id: "1.7.4".to_owned(),
                console: AchievementConsole::MegaDrive,
            })
            .with_release_approval(true);

        // Disallowed option reported via IntegrityReport::options downgrades.
        let integrity_bad_opt = IntegrityReport {
            options: vec![("genesis_plus_gx_region_detect".to_owned(), "pal".to_owned())],
            hacks: Vec::new(),
            enhancements: Vec::new(),
        };
        assert!(matches!(
            evaluate_hosted_eligibility(
                &approved_policy,
                "topemu-1.0",
                "Genesis Plus GX",
                "1.7.4",
                Some(AchievementConsole::MegaDrive),
                &content,
                &entry_list(&[], &integrity_bad_opt),
                None,
                &[],
            ),
            EligibilityDecision::SoftcoreOnly { .. }
        ));

        // Mismatched core_version or console refuses Hardcore.
        assert!(matches!(
            evaluate_hosted_eligibility(
                &approved_policy,
                "topemu-1.0",
                "Genesis Plus GX",
                "1.7.5",
                Some(AchievementConsole::MegaDrive),
                &content,
                &[],
                None,
                &[],
            ),
            EligibilityDecision::SoftcoreOnly { .. }
        ));
        assert!(matches!(
            evaluate_hosted_eligibility(
                &approved_policy,
                "topemu-1.0",
                "Genesis Plus GX",
                "1.7.4",
                Some(AchievementConsole::MasterSystem),
                &content,
                &[],
                None,
                &[],
            ),
            EligibilityDecision::SoftcoreOnly { .. }
        ));

        // MachineAltering enhancement still downgrades allowlisted hosted cores.
        let altered = IntegrityReport {
            options: Vec::new(),
            hacks: Vec::new(),
            enhancements: vec![EnhancementClass::MachineAltering],
        };
        assert!(matches!(
            evaluate_hosted_eligibility(
                &approved_policy,
                "topemu-1.0",
                "Genesis Plus GX",
                "1.7.4",
                Some(AchievementConsole::MegaDrive),
                &content,
                &entry_list(&[], &altered),
                None,
                &[],
            ),
            EligibilityDecision::SoftcoreOnly { .. }
        ));
    }

    #[test]
    fn unsupported_console_returns_disabled() {
        let policy = EligibilityPolicy::new().with_release_approval(true);
        let content = ContentIdentity::from_resolved_bytes("disc.iso", b"synthetic", false);

        let decision = evaluate_hosted_eligibility(
            &policy,
            "topemu-1.0",
            "Example Core",
            "1.0.0",
            None,
            &content,
            &[],
            None,
            &[],
        );
        assert!(matches!(decision, EligibilityDecision::Disabled { .. }));
        assert!(!decision.hardcore_allowed());
        assert!(!decision.softcore_allowed());
    }

    #[test]
    fn hosted_console_for_core_maps_extensions_and_multi_system_cores() {
        // Unambiguous extensions (case-insensitive, with or without leading dot).
        assert_eq!(
            hosted_console_for_core("", ".MD"),
            Some(AchievementConsole::MegaDrive)
        );
        assert_eq!(
            hosted_console_for_core("", "gen"),
            Some(AchievementConsole::MegaDrive)
        );
        assert_eq!(
            hosted_console_for_core("", ".32X"),
            Some(AchievementConsole::Sega32x)
        );
        assert_eq!(
            hosted_console_for_core("", "sms"),
            Some(AchievementConsole::MasterSystem)
        );
        assert_eq!(
            hosted_console_for_core("", ".gg"),
            Some(AchievementConsole::GameGear)
        );
        assert_eq!(
            hosted_console_for_core("", ".sg"),
            Some(AchievementConsole::Sg1000)
        );
        assert_eq!(
            hosted_console_for_core("", ".SFC"),
            Some(AchievementConsole::Snes)
        );
        assert_eq!(
            hosted_console_for_core("", "lnx"),
            Some(AchievementConsole::AtariLynx)
        );
        assert_eq!(
            hosted_console_for_core("", ".ngpc"),
            Some(AchievementConsole::NeoGeoPocket)
        );
        assert_eq!(
            hosted_console_for_core("", "a26"),
            Some(AchievementConsole::Atari2600)
        );

        // Multi-system Sega cores disambiguated by extension, None if ambiguous.
        assert_eq!(
            hosted_console_for_core("Sega 8/16-bit", ".cue"),
            Some(AchievementConsole::SegaCd)
        );
        assert_eq!(
            hosted_console_for_core("Sega 8/16-bit", "gg"),
            Some(AchievementConsole::GameGear)
        );
        assert_eq!(hosted_console_for_core("Sega 8/16-bit", "zip"), None);
        assert_eq!(
            hosted_console_for_core("Sega MS/MD/CD/32X", ".32x"),
            Some(AchievementConsole::Sega32x)
        );
        assert_eq!(
            hosted_console_for_core("Sega MS/MD/CD/32X", "chd"),
            Some(AchievementConsole::SegaCd)
        );
        assert_eq!(hosted_console_for_core("Sega MS/MD/CD/32X", ""), None);
    }

    #[test]
    fn hosted_console_for_core_maps_system_names_and_rejects_unsupported() {
        // System names with generic or empty extensions.
        assert_eq!(
            hosted_console_for_core("Sega - Mega Drive - Genesis", "bin"),
            Some(AchievementConsole::MegaDrive)
        );
        assert_eq!(
            hosted_console_for_core("Super Nintendo Entertainment System", "zip"),
            Some(AchievementConsole::Snes)
        );
        assert_eq!(
            hosted_console_for_core("Sega - Mega-CD - Sega CD", "cue"),
            Some(AchievementConsole::SegaCd)
        );
        assert_eq!(
            hosted_console_for_core("Sega 32X CD", "chd"),
            Some(AchievementConsole::SegaCd)
        );
        assert_eq!(
            hosted_console_for_core("Sega - 32X", "bin"),
            Some(AchievementConsole::Sega32x)
        );
        assert_eq!(
            hosted_console_for_core("Sega - Master System - Mark III", ""),
            Some(AchievementConsole::MasterSystem)
        );
        assert_eq!(
            hosted_console_for_core("Atari - Lynx", "zip"),
            Some(AchievementConsole::AtariLynx)
        );
        assert_eq!(
            hosted_console_for_core("SNK - Neo Geo Pocket Color", ""),
            Some(AchievementConsole::NeoGeoPocket)
        );
        assert_eq!(
            hosted_console_for_core("Sega - Game Gear", ""),
            Some(AchievementConsole::GameGear)
        );
        assert_eq!(
            hosted_console_for_core("Atari - 2600", ".bin"),
            Some(AchievementConsole::Atari2600)
        );
        assert_eq!(
            hosted_console_for_core("Sega - SG-1000", "rom"),
            Some(AchievementConsole::Sg1000)
        );
        assert_eq!(
            hosted_console_for_core("SNK - Neo Geo CD", ".chd"),
            Some(AchievementConsole::NeoGeoCd)
        );

        // Unsupported and unknown systems return None.
        for (system_name, ext) in [
            ("Sony - PlayStation", "cue"),
            ("Nintendo - Nintendo Entertainment System", "nes"),
            ("Nintendo - Game Boy", "gb"),
            ("Sega - Saturn", "chd"),
            ("SNK - Neo Geo AES / MVS", "zip"),
            ("Pioneer - LaserActive", "iso"),
            ("Mega LD", "iso"),
            ("", ""),
            ("", "bin"),
        ] {
            assert_eq!(
                hosted_console_for_core(system_name, ext),
                None,
                "expected None for ({system_name:?}, {ext:?})"
            );
        }
    }

    #[test]
    fn hosted_memory_reads_across_memory_map_regions_and_clamps_bounds() {
        let wram = pattern(0x1_0000, 37, 0x11);
        let sram = pattern(0x1_0000, 53, 0x5a);

        let regions = vec![
            HostedMemoryRegion::from_system_ram(wram.clone()).with_start(0x00ff_0000),
            HostedMemoryRegion::from_save_ram(sram.clone()),
        ];
        let mem = HostedAchievementMemory::from_memory_map(AchievementConsole::MegaDrive, regions);
        assert_eq!(
            mem.achievement_console(),
            Some(AchievementConsole::MegaDrive)
        );
        assert!(mem.is_mapped());
        assert_eq!(mem.total_size(), 0x2_0000);
        assert!(mem.mapped_region_count() >= 1);

        // Direct reads inside WRAM and SRAM plus cross-region boundary read.
        assert_eq!(mem.read_achievement_byte(0x0000), Some(wram[0]));
        assert_eq!(mem.read_achievement_byte(0x1_0000), Some(sram[0]));

        let mut boundary = [0u8; 4];
        assert_eq!(mem.read_achievement_memory(0x00_fffe, &mut boundary), 4);
        assert_eq!(boundary, [wram[0xfffe], wram[0xffff], sram[0], sram[1]]);

        // Out-of-range reads return 0 and leave destination bytes unmodified.
        let mut sentinel = [0xeeu8; 4];
        assert_eq!(mem.read_achievement_memory(0x2_0000, &mut sentinel), 0);
        assert_eq!(mem.read_achievement_memory(u32::MAX, &mut sentinel), 0);
        assert_eq!(sentinel, [0xee; 4]);
        assert_eq!(mem.read_achievement_memory(0, &mut []), 0);

        // Descriptor with non-zero offset and SMS select/disconnect masks.
        let sms_wram_padded = {
            let mut buf = vec![0xaau8; 16];
            buf.extend_from_slice(&pattern(0x2000, 23, 0x05));
            buf
        };
        let sms_sram = pattern(0x8000, 31, 0x67);
        let sms_mem = HostedAchievementMemory::from_memory_map(
            AchievementConsole::MasterSystem,
            vec![
                HostedMemoryRegion {
                    flags: RETRO_MEMDESC_SYSTEM_RAM,
                    offset: 16,
                    start: 0xc000,
                    select: 0xc000,
                    disconnect: 0x2000,
                    len: 0x2000,
                    data: sms_wram_padded.clone(),
                },
                HostedMemoryRegion::from_save_ram(sms_sram.clone()).with_start(0x01_0000),
            ],
        );
        assert!(sms_mem.is_mapped());
        assert_eq!(sms_mem.total_size(), 0xa000);
        assert_eq!(
            sms_mem.read_achievement_byte(0x0000),
            Some(sms_wram_padded[16])
        );
        assert_eq!(sms_mem.read_achievement_byte(0x2000), Some(sms_sram[0]));

        // Malformed offset/len beyond buffer bounds clamps safely without panicking.
        let malformed = HostedAchievementMemory::from_memory_map(
            AchievementConsole::MegaDrive,
            vec![HostedMemoryRegion {
                flags: RETRO_MEMDESC_SYSTEM_RAM,
                offset: 512,
                start: 0x00ff_0000,
                select: 0,
                disconnect: 0,
                len: 0x1_0000,
                data: vec![0x42; 16],
            }],
        );
        assert!(!malformed.is_mapped());
        assert_eq!(malformed.read_achievement_memory(0, &mut sentinel), 0);
    }

    #[test]
    fn hosted_memory_raw_fallback_and_empty_maps() {
        let wram = pattern(0x1_0000, 19, 0x22);
        let sram = pattern(0x1_0000, 41, 0x77);

        let raw_mem = HostedAchievementMemory::from_raw_memory(
            AchievementConsole::MegaDrive,
            wram.clone(),
            sram.clone(),
        );
        assert_eq!(
            raw_mem.achievement_console(),
            Some(AchievementConsole::MegaDrive)
        );
        assert!(raw_mem.is_mapped());
        assert_eq!(raw_mem.total_size(), 0x2_0000);
        assert_eq!(raw_mem.read_achievement_byte(0x0000), Some(wram[0]));
        assert_eq!(raw_mem.read_achievement_byte(0x0123), Some(wram[0x0123]));
        assert_eq!(raw_mem.read_achievement_byte(0x1_0000), Some(sram[0]));
        assert_eq!(raw_mem.read_achievement_byte(0x1_ffff), Some(sram[0xffff]));

        // Empty descriptors fall back to raw SYSTEM_RAM + SAVE_RAM.
        let fallback_empty = HostedAchievementMemory::from_memory_map_or_raw(
            AchievementConsole::MegaDrive,
            Vec::new(),
            wram.clone(),
            sram.clone(),
        );
        assert!(fallback_empty.is_mapped());
        assert_eq!(fallback_empty.read_achievement_byte(0x0000), Some(wram[0]));
        assert_eq!(
            fallback_empty.read_achievement_byte(0x1_0000),
            Some(sram[0])
        );

        // Unmappable descriptors also fall back cleanly to raw buffers.
        let unmatched = vec![HostedMemoryRegion {
            flags: RETRO_MEMDESC_SYSTEM_RAM,
            offset: 0,
            start: 0xdead_0000,
            select: 0,
            disconnect: 0,
            len: 64,
            data: vec![0x99; 64],
        }];
        let fallback_unmatched = HostedAchievementMemory::from_memory_map_or_raw(
            AchievementConsole::MegaDrive,
            unmatched,
            wram.clone(),
            sram,
        );
        assert!(fallback_unmatched.is_mapped());
        assert_eq!(
            fallback_unmatched.read_achievement_byte(0x0000),
            Some(wram[0])
        );

        // Empty map and empty raw buffers stay safe and return 0 bytes read.
        let empty_map =
            HostedAchievementMemory::from_memory_map(AchievementConsole::MegaDrive, Vec::new());
        assert_eq!(
            empty_map.achievement_console(),
            Some(AchievementConsole::MegaDrive)
        );
        assert!(!empty_map.is_mapped());
        assert_eq!(empty_map.total_size(), 0);
        assert_eq!(empty_map.mapped_region_count(), 0);
        let mut out = [0x55u8; 8];
        assert_eq!(empty_map.read_achievement_memory(0, &mut out), 0);
        assert_eq!(out, [0x55; 8]);

        let empty_raw = HostedAchievementMemory::from_raw_memory(
            AchievementConsole::MegaDrive,
            Vec::new(),
            Vec::new(),
        );
        assert!(!empty_raw.is_mapped());
        assert_eq!(empty_raw.read_achievement_memory(0, &mut out), 0);
    }

    #[test]
    fn capture_from_slices_maps_blocks_and_skips_unmapped_rom() {
        let wram_padded = pattern(0x1_0010, 29, 0x33);
        let huge_rom = vec![0xaa; 0x20_0000];
        let sram = vec![0x77; 0x4000];
        let regions = [
            HostedMemoryRegionSlice {
                flags: 0,
                offset: 0,
                start: 0x0040_0000,
                select: 0,
                disconnect: 0,
                len: huge_rom.len(),
                data: &huge_rom,
                addrspace: Some("ROM"),
            },
            HostedMemoryRegionSlice {
                flags: RETRO_MEMDESC_SYSTEM_RAM,
                offset: 16,
                start: 0x00ff_0000,
                select: 0,
                disconnect: 0,
                len: 0x1_0000,
                data: &wram_padded,
                addrspace: Some("WRAM"),
            },
        ];
        let captured = HostedAchievementMemory::capture_from_slices(
            AchievementConsole::MegaDrive,
            &regions,
            &[],
            &sram,
        );
        assert!(captured.is_mapped());
        assert_eq!(captured.total_size(), 0x02_0000);
        assert_eq!(captured.read_achievement_byte(0), Some(wram_padded[16]));
        assert_eq!(
            captured.read_achievement_byte(0xffff),
            Some(wram_padded[0x1_000f])
        );
        // Neither SRAM nor the unmapped ROM window at 0x0040_0000 matched the
        // console map, so offset 0x01_0000 is null filler.
        let mut out = [0xee; 4];
        assert_eq!(captured.read_achievement_memory(0x0000_fffe, &mut out), 2);
        assert_eq!(
            out,
            [wram_padded[0x1_000e], wram_padded[0x1_000f], 0xee, 0xee]
        );
        assert_eq!(captured.read_achievement_memory(0x01_0000, &mut out), 0);
    }

    #[test]
    fn capture_from_slices_respects_gaps_and_raw_fallback() {
        let wram_padded = pattern(0x1_0010, 29, 0x33);
        let mut sram = vec![0x77; 0x4000];
        sram[0] = 0x5c;
        sram[1] = 0xc5;
        // Null-filler gap between mapped WRAM (partial 0x8000) and mapped SRAM.
        let gap_regions = [
            HostedMemoryRegionSlice {
                flags: RETRO_MEMDESC_SYSTEM_RAM,
                offset: 0,
                start: 0x00ff_0000,
                select: 0,
                disconnect: 0,
                len: 0x8000,
                data: &wram_padded[..0x8000],
                addrspace: None,
            },
            HostedMemoryRegionSlice {
                flags: RETRO_MEMDESC_SAVE_RAM,
                offset: 0,
                start: 0,
                select: 0,
                disconnect: 0,
                len: sram.len(),
                data: &sram,
                addrspace: Some("SRAM"),
            },
        ];
        let gapped = HostedAchievementMemory::capture_from_slices(
            AchievementConsole::MegaDrive,
            &gap_regions,
            &[],
            &[],
        );
        assert!(gapped.is_mapped());
        assert_eq!(gapped.total_size(), 0x02_0000);
        let mut gap_out = [0xdd; 4];
        assert_eq!(gapped.read_achievement_memory(0x7ffe, &mut gap_out), 2);
        assert_eq!(
            gap_out,
            [wram_padded[0x7ffe], wram_padded[0x7fff], 0xdd, 0xdd]
        );
        assert_eq!(gapped.read_achievement_memory(0x8000, &mut gap_out), 0);
        assert_eq!(gapped.read_achievement_memory(0x1_0000, &mut gap_out), 4);
        assert_eq!(gap_out, [0x5c, 0xc5, 0x77, 0x77]);

        // Empty or unmappable descriptors fall back to raw RAM buffers.
        let fallback_wram = pattern(0x1_0000, 11, 0x05);
        let fallback_save = pattern(0x1_0000, 13, 0x09);
        let fallback = HostedAchievementMemory::capture_from_slices(
            AchievementConsole::MegaDrive,
            &[HostedMemoryRegionSlice {
                flags: RETRO_MEMDESC_SYSTEM_RAM,
                offset: 0,
                start: 0xdead_0000,
                select: 0,
                disconnect: 0,
                len: 64,
                data: &fallback_wram[..64],
                addrspace: None,
            }],
            &fallback_wram,
            &fallback_save,
        );
        assert!(fallback.is_mapped());
        assert_eq!(fallback.read_achievement_byte(0), Some(fallback_wram[0]));
        assert_eq!(
            fallback.read_achievement_byte(0x1_0000),
            Some(fallback_save[0])
        );

        let unmapped = HostedAchievementMemory::capture_from_slices(
            AchievementConsole::MegaDrive,
            &[],
            &[],
            &[],
        );
        assert!(!unmapped.is_mapped());
        assert_eq!(unmapped.total_size(), 0);
        assert_eq!(unmapped.read_achievement_memory(0, &mut gap_out), 0);
    }
}
