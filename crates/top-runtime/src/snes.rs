// SPDX-License-Identifier: MPL-2.0
//! Shared SNES runtime loader and session builder for desktop and headless
//! frontends (D8 loader parity, ADR-0028 §§7–8).

use std::{fmt, num::NonZeroU64, path::Path};

use top_content::snes::{
    SnesContentError, SnesLoadOptions, SnesLoaderKind, SnesResolvedContent, resolve_snes_bytes,
    resolve_snes_file,
};
pub use top_core::snes::{Board, BootMode, IplRequest, board::PowerOnPolicy};
use top_session::{SnesBoot, SnesBootError, SnesSession};

/// Parameters for launching a resolved SNES cartridge into a [`SnesSession`].
#[derive(Clone, Debug)]
pub struct SnesLaunch<'a> {
    pub board: Board,
    pub power: PowerOnPolicy,
    pub instance: NonZeroU64,
    pub ipl: IplRequest<'a>,
    pub mode: BootMode,
    pub multitap_port2: bool,
    pub initial_sram: Option<&'a [u8]>,
    pub machine_altering_options: Vec<String>,
}

impl Default for SnesLaunch<'_> {
    fn default() -> Self {
        Self {
            board: Board::default(),
            power: PowerOnPolicy::Zeroed,
            instance: NonZeroU64::MIN,
            ipl: IplRequest::OpenIpl,
            mode: BootMode::Play,
            multitap_port2: false,
            initial_sram: None,
            machine_altering_options: Vec::new(),
        }
    }
}

/// Combined content-resolution and machine-boot error for SNES launches.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SnesLaunchError {
    Content(SnesContentError),
    Boot(SnesBootError),
}

impl fmt::Display for SnesLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Content(err) => err.fmt(f),
            Self::Boot(err) => write!(f, "Could not boot SNES session: {err:?}"),
        }
    }
}

impl std::error::Error for SnesLaunchError {}

/// Resolve raw SNES cartridge bytes via the shared D8 pipeline for either
/// desktop or headless callers.
///
/// # Errors
/// Returns typed D8 layout, patch, or board diagnostics.
pub fn resolve_snes_for_loader(
    bytes: &[u8],
    options: &SnesLoadOptions,
    loader: SnesLoaderKind,
) -> Result<SnesResolvedContent, SnesContentError> {
    match loader {
        SnesLoaderKind::Desktop => top_content::snes::resolve_snes_desktop(bytes, options),
        SnesLoaderKind::Headless => top_content::snes::resolve_snes_headless(bytes, options),
    }
}

/// Resolve an on-disk SNES image and build a [`SnesSession`] through the exact
/// same D8 pipeline used by both desktop and headless loaders.
///
/// # Errors
/// Reports I/O, D8 content resolution, IPL verification, or boot failures
/// without mutating durable saves.
pub fn build_snes_session_from_path(
    path: &Path,
    options: &SnesLoadOptions,
    launch: &SnesLaunch<'_>,
    loader: SnesLoaderKind,
) -> Result<(SnesSession, SnesResolvedContent), SnesLaunchError> {
    let resolved = resolve_snes_file(path, options, loader).map_err(SnesLaunchError::Content)?;
    let session = build_snes_session(&resolved, launch).map_err(SnesLaunchError::Boot)?;
    Ok((session, resolved))
}

/// Resolve in-memory SNES bytes and build a [`SnesSession`].
///
/// # Errors
/// Reports D8 content resolution, IPL verification, or boot failures.
pub fn build_snes_session_from_bytes(
    bytes: &[u8],
    options: &SnesLoadOptions,
    launch: &SnesLaunch<'_>,
) -> Result<(SnesSession, SnesResolvedContent), SnesLaunchError> {
    let resolved = resolve_snes_bytes(bytes, options).map_err(SnesLaunchError::Content)?;
    let session = build_snes_session(&resolved, launch).map_err(SnesLaunchError::Boot)?;
    Ok((session, resolved))
}

/// Build a [`SnesSession`] from an already resolved [`SnesResolvedContent`].
///
/// # Errors
/// Reports IPL verification, cartridge extent, or initial SRAM errors.
pub fn build_snes_session(
    resolved: &SnesResolvedContent,
    launch: &SnesLaunch<'_>,
) -> Result<SnesSession, SnesBootError> {
    SnesSession::boot(SnesBoot {
        board: launch.board,
        mapper: resolved.board.mapper,
        rom: resolved.rom.clone(),
        sram_len: resolved.board.sram.bytes(),
        battery_backed: resolved.board.battery_bytes() != 0,
        initial_sram: launch.initial_sram,
        power: launch.power,
        instance: launch.instance,
        ipl: launch.ipl,
        mode: launch.mode,
        multitap_port2: launch.multitap_port2,
        machine_altering_options: launch.machine_altering_options.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RuntimeSession;
    use top_host_api::AchievementConsole;

    fn synthetic_lorom_with_sram() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        // Reset code at $00:8000: SEI; STP
        rom[0] = 0x78;
        rom[1] = 0xdb;
        // Internal LoROM header at $007FC0
        rom[0x7FC0..0x7FD5].copy_from_slice(b"TOPEMU RUNTIME TEST  ");
        rom[0x7FD5] = 0x20; // LoROM SlowROM
        rom[0x7FD6] = 0x02; // ROM + Battery SRAM
        rom[0x7FD7] = 0x05; // 32 KiB
        rom[0x7FD8] = 0x03; // 8 KiB SRAM
        rom[0x7FDC..0x7FDE].copy_from_slice(&0xAA55u16.to_le_bytes());
        rom[0x7FDE..0x7FE0].copy_from_slice(&0x55AAu16.to_le_bytes());
        rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
        rom
    }

    #[test]
    fn desktop_and_headless_loaders_reach_identical_resolution_and_runtime_session() {
        let raw = synthetic_lorom_with_sram();
        let mut smc = vec![0u8; 512];
        smc.extend_from_slice(&raw);

        let opts = SnesLoadOptions {
            file_name: Some("test.smc".into()),
            ..SnesLoadOptions::default()
        };
        let desktop = resolve_snes_for_loader(&smc, &opts, SnesLoaderKind::Desktop).unwrap();
        let headless = resolve_snes_for_loader(&smc, &opts, SnesLoaderKind::Headless).unwrap();
        assert_eq!(desktop, headless);
        assert_eq!(desktop.rom.as_ref(), raw.as_slice());
        assert_ne!(
            desktop.digests.source_sha256,
            desktop.digests.final_canonical_sha256
        );

        let (mut session, resolved) =
            build_snes_session_from_bytes(&smc, &opts, &SnesLaunch::default()).unwrap();
        assert_eq!(resolved, desktop);
        assert_eq!(
            session
                .achievement_memory()
                .and_then(top_host_api::AchievementMemory::achievement_console),
            Some(AchievementConsole::Snes)
        );
        assert_eq!(session.ticks_per_second_ratio().numerator, 236_250_000);
        assert_eq!(session.ticks_per_second_ratio().denominator.get(), 11);
        assert!(session.rewind_session().is_some());
    }
}
