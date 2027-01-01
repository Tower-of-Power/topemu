// SPDX-License-Identifier: MPL-2.0
//! Dreamcast start for a desktop or headless host (ADR-0060): the boot ROM,
//! the console region and video cable, the clock date and the discs.
//!
//! # Rules
//!
//! 1. All sales regions share the same 2 MiB boot ROM image; the console's
//!    region is configured in flash. The boot ROM is a file of the player's,
//!    known by its SHA-1 digest.
//! 2. Unless the player chose a region, the console follows the first disc's
//!    IP.BIN area symbols (`U`, `J`, `E`), defaulting to North America when
//!    none matches (`choice`).
//! 3. Render tiles execute on the shared render worker pool (ADR-0068 §7.1).
//! 4. When Balanced resolves to the GPU renderer, the host opens it on the
//!    core thread with [`DcStart::renderer`] and the session owns it. A host
//!    without one, or one that fails to open it, runs in software and the
//!    session keeps the reason (ADR-0096).
//! 5. A scale above what the device draws is lowered to the device's limit.
//!    The GPU renderer stays on. The session gets the scale with the renderer,
//!    and shows native pixels when the software draws.
//! 6. With [`DcStart::native`] Balanced also runs SH-4 blocks as host code. The
//!    host makes the backend on the core thread ([`native_blocks`]). When the
//!    system refuses the memory or has no backend, the interpreter runs every
//!    block and the session keeps the reason (ADR-0095 §7). Off for every
//!    player until it was measured. The player has no setting for it: only a
//!    launch over MCP asks for it, with the option `dc.host_code`.

#[cfg(all(test, any(target_arch = "x86_64", target_arch = "aarch64")))]
mod native_tests;
mod storage;

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    dreamcast_area_symbols,
    firmware::{Folder, Slot, dc},
};
pub use top_core::dc::{Broadcast, Cable, ConsoleProfile, ConsoleRegion};
use top_core::{
    CdToc, Play, WithWorkers,
    dc::{DiscSet, FrameRenderer, NativeBlocks},
    work::Serial,
};
use top_gfx::{
    draw3d::{
        BackendKind, ExecutionProfile, MetalBackendPlan, MetalFallbackReason, MetalPipelineSpec,
        MetalProbe, ResolutionScale, TargetDesc, TargetPixelFormat,
    },
    pvr2::{Pvr2RenderOptions, TranslateConfig, TranslateError},
};
use top_jit::sh4::{Sh4NativeBlocks, Sh4NativeConfig};
use top_session::DcSession;
/// The settings key of the internal resolution, only for Balanced with the GPU
/// renderer (`DESK-04`, `GPU-07`, ADR-0096 §3.3).
pub use top_session::dc::INTERNAL_RESOLUTION_KEY;
pub use top_time::civil::CivilTime;

use crate::{Clock, FrameReceiver, Runtime, RuntimeOptions, render_pool};

/// The settings key of the console region.
pub const REGION_KEY: &str = "dc.region";
/// The values of [`REGION_KEY`] and their names. The first follows the disc.
pub const REGIONS: [(&str, &str); 4] = [
    ("auto", "Automatic"),
    ("japan", "Japan"),
    ("usa", "North America"),
    ("europe", "Europe"),
];

/// The settings key of the video cable.
pub const CABLE_KEY: &str = "dc.cable";
/// The values of [`CABLE_KEY`] and their names.
pub const CABLES: [(&str, &str); 3] = [("composite", "Composite"), ("rgb", "RGB"), ("vga", "VGA")];

/// The broadcast standard stored in the factory partition (plan D15).
pub const BROADCAST_KEY: &str = "dc.broadcast";
pub const BROADCASTS: [(&str, &str); 3] = [
    ("auto", "Automatic"),
    ("pal", "50 Hz (PAL)"),
    ("ntsc", "60 Hz (NTSC)"),
];

/// The settings key of the `PowerVR2` 3D renderer choice (`DESK-04`, ADR-0096).
pub const RENDERER_KEY: &str = "dc.renderer";
/// The values of [`RENDERER_KEY`] and their names.
pub const RENDERERS: [(&str, &str); 2] = [("software", "Software"), ("gpu", "GPU")];

/// The values of [`INTERNAL_RESOLUTION_KEY`] and their names, matching
/// [`Pvr2RenderOptions::SUPPORTED_FACTORS`] (`1x`..=`8x`).
pub const INTERNAL_RESOLUTIONS: [(&str, &str); 8] = [
    ("1x", "1× (Native)"),
    ("2x", "2×"),
    ("3x", "3×"),
    ("4x", "4×"),
    ("5x", "5×"),
    ("6x", "6×"),
    ("7x", "7×"),
    ("8x", "8×"),
];

/// Native Dreamcast framebuffer size used when negotiating host 3D backend
/// capabilities (`640x480`).
const NEGOTIATION_NATIVE_SIZE: (u32, u32) = (640, 480);

/// Selected Dreamcast `PowerVR2` renderer preference (`DESK-04`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RendererChoice {
    /// Exact software reference renderer (`top-pvr2`, mandatory in `Exact`).
    #[default]
    Software,
    /// Host 3D GPU renderer (`top-gfx` `Draw3d` translator + Metal/fallback
    /// bridge, eligible in `Play` with honest `K-07` fallback).
    Gpu,
}

impl RendererChoice {
    /// Stable configuration key (`"software"` or `"gpu"`).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Software => "software",
            Self::Gpu => "gpu",
        }
    }

    /// English name for board status lines.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Software => "Software",
            Self::Gpu => "GPU",
        }
    }

    /// Parse a stored option value (`"software"` or `"gpu"`).
    #[must_use]
    pub fn parse(value: Option<&str>) -> Option<Self> {
        match value? {
            "software" => Some(Self::Software),
            "gpu" => Some(Self::Gpu),
            _ => None,
        }
    }
}

/// The renderer the player chose, defaulting to [`RendererChoice::Software`].
#[must_use]
pub fn chosen_renderer(value: Option<&str>) -> RendererChoice {
    RendererChoice::parse(value).unwrap_or_default()
}

/// Name of a renderer choice in the board status.
#[must_use]
pub const fn renderer_label(renderer: RendererChoice) -> &'static str {
    renderer.label()
}

/// Parse a stored internal resolution option key (`"1x"`..=`"8x"`) via
/// [`Pvr2RenderOptions::parse_scale_key`].
#[must_use]
pub fn parse_internal_resolution(value: Option<&str>) -> Option<ResolutionScale> {
    Pvr2RenderOptions::parse_scale_key(value?)
}

/// The internal resolution scale the player chose, defaulting to `1x` native.
#[must_use]
pub fn chosen_internal_resolution(value: Option<&str>) -> ResolutionScale {
    parse_internal_resolution(value).unwrap_or(ResolutionScale::NATIVE)
}

/// Validate a Dreamcast `(profile, scale)` pair strictly via
/// [`Pvr2RenderOptions::new`], refusing scales above `1x` outside `Play`
/// (`ADR-0096` §3.3).
///
/// # Errors
///
/// Returns [`TranslateError::ScaleForbiddenInExact`] when `profile` is
/// [`ExecutionProfile::Exact`] and `scale > 1x`, or
/// [`TranslateError::ScaleRequiresPlayProfile`] for any other non-`Play`
/// profile paired with `scale > 1x`.
pub const fn validate_render_options(
    profile: ExecutionProfile,
    scale: ResolutionScale,
) -> Result<Pvr2RenderOptions, TranslateError> {
    Pvr2RenderOptions::new(profile, scale)
}

/// Explicit reason why the effective Dreamcast renderer or internal resolution
/// differs from the player's saved preference (`DESK-04`, `K-07`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenderFallback {
    /// `ExecutionProfile::Exact` forbids GPU rendering and scales above `1x`,
    /// enforcing native `1x` software reference rendering (`ADR-0096` §3.1).
    ExactProfileForcesSoftwareNative,
    /// A non-`Play` profile (such as `Fast`) forbids GPU rendering and internal
    /// resolution scaling above `1x` (`ADR-0096` §3.3), forcing native `1x`
    /// software rendering.
    PlayProfileRequired,
    /// The reference `top-pvr2` software renderer runs at native `1x` only;
    /// scales above `1x` require the GPU renderer in `Play`.
    SoftwareRendererNativeOnly,
    /// The GPU renderer draws, at the largest scale that it supports.
    GpuScaleLimited,
    /// Requested GPU renderer fell back honestly to native `1x` software via
    /// `K-07` [`MetalBackendPlan`] negotiation.
    GpuBackendFallback(MetalFallbackReason),
}

impl RenderFallback {
    /// Fluent message id in `locales/<lang>/dc.ftl` explaining this fallback.
    #[must_use]
    pub const fn message_id(self) -> &'static str {
        match self {
            Self::ExactProfileForcesSoftwareNative
            | Self::GpuBackendFallback(MetalFallbackReason::ExactProfileRequiresSoftware) => {
                "dc-render-fallback-exact"
            }
            Self::PlayProfileRequired => "dc-render-fallback-play-only",
            Self::SoftwareRendererNativeOnly => "dc-render-fallback-software-native",
            Self::GpuScaleLimited => "dc-render-fallback-gpu-scale",
            Self::GpuBackendFallback(MetalFallbackReason::NoMetalDevice) => {
                "dc-render-fallback-gpu-unavailable"
            }
            Self::GpuBackendFallback(
                MetalFallbackReason::MissingFloat32DepthStencil
                | MetalFallbackReason::MissingTileMemoryForPerPixelSort,
            ) => "dc-render-fallback-gpu-features",
            Self::GpuBackendFallback(
                MetalFallbackReason::ScaleExceedsDeviceLimit { .. }
                | MetalFallbackReason::TargetExceedsDeviceLimit { .. }
                | MetalFallbackReason::InvalidTarget,
            ) => "dc-render-fallback-gpu-limits",
        }
    }

    /// Plain English fallback note for non-localized status reporting.
    #[must_use]
    pub const fn note(self) -> &'static str {
        match self {
            Self::ExactProfileForcesSoftwareNative
            | Self::GpuBackendFallback(MetalFallbackReason::ExactProfileRequiresSoftware) => {
                "Accurate enforces 1× native software rendering."
            }
            Self::PlayProfileRequired => {
                "GPU rendering and scales above 1× require Balanced; using 1× software."
            }
            Self::SoftwareRendererNativeOnly => {
                "The software renderer runs at 1× native resolution."
            }
            Self::GpuScaleLimited => {
                "The GPU renderer does not support the requested scale; using a lower one."
            }
            Self::GpuBackendFallback(MetalFallbackReason::NoMetalDevice) => {
                "GPU renderer unavailable; falling back to software."
            }
            Self::GpuBackendFallback(
                MetalFallbackReason::MissingFloat32DepthStencil
                | MetalFallbackReason::MissingTileMemoryForPerPixelSort,
            ) => "GPU lacks required PowerVR2 features; falling back to software.",
            Self::GpuBackendFallback(
                MetalFallbackReason::ScaleExceedsDeviceLimit { .. }
                | MetalFallbackReason::TargetExceedsDeviceLimit { .. }
                | MetalFallbackReason::InvalidTarget,
            ) => "Requested scale exceeds GPU limits; falling back to software.",
        }
    }
}

/// Validated effective Dreamcast renderer and internal resolution configuration
/// (`DESK-04`, `GPU-07`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResolvedRenderConfig {
    pub requested_renderer: RendererChoice,
    pub requested_scale: ResolutionScale,
    pub effective_renderer: RendererChoice,
    pub effective_backend: BackendKind,
    pub render_options: Pvr2RenderOptions,
    pub fallback: Option<RenderFallback>,
}

impl Default for ResolvedRenderConfig {
    fn default() -> Self {
        Self {
            requested_renderer: RendererChoice::Software,
            requested_scale: ResolutionScale::NATIVE,
            effective_renderer: RendererChoice::Software,
            effective_backend: BackendKind::SoftwareReference,
            render_options: Pvr2RenderOptions::exact(),
            fallback: None,
        }
    }
}

impl ResolvedRenderConfig {
    /// Resolve and validate a Dreamcast renderer and internal resolution
    /// preference under `profile` against `probe`.
    ///
    /// Never silently claims GPU execution or upscaling under `Exact`, `Fast`,
    /// or when the probed backend lacks required capabilities (`ADR-0096`
    /// §§2–3). Whenever software fallback is selected, `effective_scale()` is
    /// downgraded to `1x` native (`ResolutionScale::NATIVE`) while preserving
    /// `requested_scale` and the explicit [`RenderFallback`] reason.
    #[must_use]
    pub fn resolve(
        profile: ExecutionProfile,
        requested_renderer: RendererChoice,
        requested_scale: ResolutionScale,
        probe: &dyn MetalProbe,
    ) -> Self {
        if matches!(profile, ExecutionProfile::Exact) {
            let fallback = (requested_renderer == RendererChoice::Gpu
                || !requested_scale.is_exact_compatible())
            .then_some(RenderFallback::ExactProfileForcesSoftwareNative);
            return Self {
                requested_renderer,
                requested_scale,
                effective_renderer: RendererChoice::Software,
                effective_backend: BackendKind::SoftwareReference,
                render_options: Pvr2RenderOptions::exact(),
                fallback,
            };
        }

        let native_options = || {
            Pvr2RenderOptions::new(profile, ResolutionScale::NATIVE)
                .unwrap_or_else(|_| Pvr2RenderOptions::exact())
        };

        // Per ADR-0096 §3.3, both GPU rendering and >1x internal resolution are
        // strictly Play-only; Fast falls back honestly to native 1x software.
        if !matches!(profile, ExecutionProfile::Play) {
            let fallback = (requested_renderer == RendererChoice::Gpu
                || !requested_scale.is_exact_compatible())
            .then_some(RenderFallback::PlayProfileRequired);
            return Self {
                requested_renderer,
                requested_scale,
                effective_renderer: RendererChoice::Software,
                effective_backend: BackendKind::SoftwareReference,
                render_options: native_options(),
                fallback,
            };
        }

        if requested_renderer == RendererChoice::Software {
            let fallback = if requested_scale.is_exact_compatible() {
                None
            } else {
                Some(RenderFallback::SoftwareRendererNativeOnly)
            };
            return Self {
                requested_renderer,
                requested_scale,
                effective_renderer: RendererChoice::Software,
                effective_backend: BackendKind::SoftwareReference,
                render_options: native_options(),
                fallback,
            };
        }

        let device = probe.probe();
        let limited = device.available && requested_scale > device.max_scale;
        let play_options = Pvr2RenderOptions::play(if limited {
            device.max_scale
        } else {
            requested_scale
        });
        let target = TargetDesc::new(
            NEGOTIATION_NATIVE_SIZE.0,
            NEGOTIATION_NATIVE_SIZE.1,
            play_options.resolution_scale(),
            TargetPixelFormat::Rgba8888,
        );
        let plan = MetalPipelineSpec::for_pvr2_exact(target)
            .map(|spec| MetalBackendPlan::negotiate_for_profile(probe, spec, profile));
        match plan {
            Ok(plan) if plan.uses_metal() => Self {
                requested_renderer,
                requested_scale,
                effective_renderer: RendererChoice::Gpu,
                effective_backend: BackendKind::Metal,
                render_options: play_options,
                fallback: limited.then_some(RenderFallback::GpuScaleLimited),
            },
            Ok(plan) => Self {
                requested_renderer,
                requested_scale,
                effective_renderer: RendererChoice::Software,
                effective_backend: BackendKind::SoftwareReference,
                render_options: native_options(),
                fallback: plan.fallback_reason.map(RenderFallback::GpuBackendFallback),
            },
            Err(_) => Self {
                requested_renderer,
                requested_scale,
                effective_renderer: RendererChoice::Software,
                effective_backend: BackendKind::SoftwareReference,
                render_options: native_options(),
                fallback: Some(RenderFallback::GpuBackendFallback(
                    MetalFallbackReason::InvalidTarget,
                )),
            },
        }
    }

    /// Effective internal resolution scale after profile and backend checks.
    #[must_use]
    pub const fn effective_scale(self) -> ResolutionScale {
        self.render_options.resolution_scale()
    }

    /// Build a validated [`TranslateConfig`] for native render target
    /// `(width, height)`.
    ///
    /// # Errors
    ///
    /// Propagates any validation error from
    /// [`Pvr2RenderOptions::to_translate_config`].
    pub const fn to_translate_config(
        self,
        width: u32,
        height: u32,
    ) -> Result<TranslateConfig, TranslateError> {
        self.render_options.to_translate_config(width, height)
    }

    /// English fallback note when the effective configuration differs from the
    /// requested preference, or `None` when running as requested.
    #[must_use]
    pub const fn fallback_note(self) -> Option<&'static str> {
        match self.fallback {
            Some(reason) => Some(reason.note()),
            None => None,
        }
    }
}

/// The console's television standard. Automatic follows the sales region.
/// This selects the factory profile, not a forced output rate. VGA has
/// its own timing and software can reprogram the display.
#[must_use]
pub fn chosen_broadcast(value: Option<&str>) -> Option<Broadcast> {
    match value? {
        "pal" => Some(Broadcast::Pal),
        "ntsc" => Some(Broadcast::Ntsc),
        _ => None,
    }
}

/// Construct the same factory profile for a launch and for the saves page.
/// Unless explicitly overridden, keep the region's original TV standard.
#[must_use]
pub const fn console_profile(region: ConsoleRegion, standard: Option<Broadcast>) -> ConsoleProfile {
    let mut profile = ConsoleProfile::retail(region);
    if let Some(standard) = standard {
        profile.broadcast = standard;
    }
    profile
}

/// The region the player chose. `None` follows the disc.
#[must_use]
pub fn chosen_region(value: Option<&str>) -> Option<ConsoleRegion> {
    match value? {
        "japan" => Some(ConsoleRegion::Japan),
        "usa" => Some(ConsoleRegion::NorthAmerica),
        "europe" => Some(ConsoleRegion::Europe),
        _ => None,
    }
}

/// The region that a disc declares in its IP.BIN area symbols (`0x30..0x38`).
#[must_use]
pub fn disc_region(disc: &CdToc) -> Option<ConsoleRegion> {
    let symbols = dreamcast_area_symbols(disc)?;
    if symbols.contains(&b'U') {
        Some(ConsoleRegion::NorthAmerica)
    } else if symbols.contains(&b'J') {
        Some(ConsoleRegion::Japan)
    } else if symbols.contains(&b'E') {
        Some(ConsoleRegion::Europe)
    } else {
        None
    }
}

/// Name of a region in the board status.
#[must_use]
pub const fn region_label(region: ConsoleRegion) -> &'static str {
    match region {
        ConsoleRegion::Japan => "Japan",
        ConsoleRegion::NorthAmerica => "North America",
        ConsoleRegion::Europe => "Europe",
    }
}

/// The video cable the player chose, defaulting to composite.
#[must_use]
pub fn chosen_cable(value: Option<&str>) -> Cable {
    match value {
        Some("rgb") => Cable::Rgb,
        Some("vga") => Cable::Vga,
        _ => Cable::Composite,
    }
}

/// Name of a video cable in the board status.
#[must_use]
pub const fn cable_label(cable: Cable) -> &'static str {
    match cable {
        Cable::Composite => "Composite",
        Cable::Rgb => "RGB",
        Cable::Vga => "VGA",
    }
}

/// Why there is no boot ROM. The text names the image by length and digest and
/// never by a file path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    /// No known boot ROM image was found.
    Missing,
    /// The chosen file is not a known boot ROM, or cannot be read.
    Unusable { detail: String },
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("Missing Dreamcast boot ROM")?,
            Self::Unusable { detail } => {
                write!(f, "Unusable Dreamcast boot ROM: {detail}")?;
            }
        }
        let digests = dc::digests().join(", ");
        write!(
            f,
            " {} ({} bytes, SHA-1 one of {digests})",
            Slot::DcBoot.key(),
            Slot::DcBoot.size()
        )
    }
}

impl std::error::Error for FirmwareError {}

/// A verified Dreamcast boot ROM image.
#[derive(Clone)]
pub struct BootFirmware {
    pub bytes: Arc<[u8]>,
    /// Revision string such as `"1.01d"`.
    pub revision: &'static str,
    pub path: PathBuf,
}

/// Read the Dreamcast boot ROM: the explicitly chosen file, or else the BIOS
/// folder's detected image.
///
/// # Errors
/// Names the image that is missing, or says why the chosen file is refused.
pub fn resolve_firmware(
    explicit: Option<&Path>,
    bios_dir: &Path,
) -> Result<BootFirmware, FirmwareError> {
    let slot = Slot::DcBoot;
    let path = explicit
        .map(Path::to_owned)
        .or_else(|| {
            let folder = Folder::scan_for(bios_dir, &[slot]).ok()?;
            folder.detected(slot).map(|dump| dump.path.clone())
        })
        .ok_or(FirmwareError::Missing)?;
    let unusable = |detail: String| FirmwareError::Unusable { detail };
    let (bytes, dump) = slot
        .read_identified(&path)
        .map_err(|error| unusable(error.to_string()))?;
    let revision = dump
        .revision()
        .ok_or_else(|| unusable("Not a known image.".into()))?;
    Ok(BootFirmware {
        bytes: bytes.into(),
        revision,
        path,
    })
}

/// A standard controller with a persistent unit ID for each occupied socket.
/// An empty controller port has no controller and therefore no sockets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DcController {
    pub units: [Option<[u8; 16]>; 2],
}

/// Opens the renderer of the host. It runs on the core thread, once for each
/// session, and its error is the reason that the player sees.
pub type RendererFactory = fn() -> Result<Box<dyn FrameRenderer>, String>;

/// Everything a Dreamcast console starts with. It can start any number of times.
#[derive(Clone)]
pub struct DcStart {
    pub firmware: BootFirmware,
    pub profile: ConsoleProfile,
    /// The discs of the game.
    pub discs: Vec<CdToc>,
    /// The disc in the drive when the power comes on.
    pub initial: usize,
    /// Initial date for the console's real-time clock and flash witness.
    pub date: CivilTime,
    /// Validated host renderer and internal resolution configuration
    /// (`DESK-04`, ADR-0096 §3.4 — never enters `top-core` or savestate identity).
    pub render: ResolvedRenderConfig,
    /// Balanced runs the block engine. Anything else is Accurate.
    pub execution: ExecutionProfile,
    /// The GPU renderer of this host. `None` when it has none.
    pub renderer: Option<RendererFactory>,
    /// Balanced runs SH-4 blocks as host code (rule 6). Accurate ignores it.
    pub native: bool,
}

/// Makes the backend that runs SH-4 blocks as host code. Call it on the thread
/// that runs the session.
///
/// # Errors
/// Says why this host has none: no backend for its processor, or no executable
/// memory from the system.
pub fn native_blocks() -> Result<Box<dyn NativeBlocks>, String> {
    match Sh4NativeBlocks::new(Sh4NativeConfig::new()) {
        Ok(backend) => Ok(Box::new(backend)),
        Err(error) => Err(error.to_string()),
    }
}

/// How a console runs without a session, for measurements. `shared` draws with
/// the threads that draw for a session, and not only with the calling thread.
#[must_use]
pub fn drawing(shared: bool) -> WithWorkers<'static, Play> {
    WithWorkers {
        exec: Play,
        workers: if shared { render_pool() } else { &Serial },
    }
}

impl DcStart {
    /// Switch the console on.
    ///
    /// # Errors
    /// Refuses too many discs, a boot ROM of another size, or an invalid
    /// initial disc index.
    pub fn open(&self) -> io::Result<DcSession> {
        let discs = self.disc_set()?;
        let mut session = DcSession::boot_console(
            self.profile,
            self.firmware.bytes.to_vec().into(),
            discs,
            self.date,
            NonZeroU64::MIN,
            render_pool(),
        )
        .map_err(|error| io::Error::other(format!("Dreamcast: {error}")))?;
        self.select_disc(&mut session)?;
        self.select_execution(&mut session);
        Ok(session)
    }

    /// Set the profile, and give Balanced the renderer that the player chose
    /// and the host code of the launch.
    pub(crate) fn select_execution(&self, session: &mut DcSession) {
        let play = self.execution == ExecutionProfile::Play;
        session.set_play(play);
        if play && self.render.effective_renderer == RendererChoice::Gpu {
            session.set_renderer(self.renderer.map_or_else(
                || Err("This host has no GPU renderer.".into()),
                |open| open(),
            ));
            session.set_internal_resolution(self.render.effective_scale().factor().into());
        }
        if play && self.native {
            session.set_native_blocks(native_blocks());
        }
    }

    pub(crate) fn disc_set(&self) -> io::Result<DiscSet> {
        if self.discs.is_empty() {
            Ok(DiscSet::default())
        } else {
            DiscSet::new(self.discs.clone().into())
                .ok_or_else(|| io::Error::other("A game has at most 255 discs."))
        }
    }

    pub(crate) fn select_disc(&self, session: &mut DcSession) -> io::Result<()> {
        if self.initial > 0 {
            use top_host_api::MediaControl as _;
            u32::try_from(self.initial)
                .map_err(|_| top_host_api::ControlError::Invalid)
                .and_then(|disc| {
                    session.set_ejected(true)?;
                    session.set_image_index(disc)?;
                    session.set_ejected(false)
                })
                .map_err(|error| io::Error::other(format!("Dreamcast lid: {error:?}")))?;
        }
        Ok(())
    }

    /// # Errors
    /// Returns the errors of [`Self::open`] and of the runtime.
    pub fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| start.open())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A console with a 2 MiB boot ROM that loops in place, and no disc.
    pub(crate) fn start() -> DcStart {
        let mut bytes = vec![0u8; 0x20_0000];
        // BRA -2; NOP (tight idle loop at reset vector 0xA000_0000).
        bytes[0..4].copy_from_slice(&[0xFE, 0xAF, 0x09, 0x00]);
        DcStart {
            firmware: BootFirmware {
                bytes: bytes.into(),
                revision: "test",
                path: PathBuf::new(),
            },
            profile: ConsoleProfile::retail(ConsoleRegion::NorthAmerica),
            discs: Vec::new(),
            initial: 0,
            date: CivilTime::Y2000,
            render: ResolvedRenderConfig::default(),
            execution: ExecutionProfile::Exact,
            renderer: None,
            native: false,
        }
    }

    pub(crate) fn session() -> DcSession {
        start().open().unwrap()
    }

    #[test]
    fn a_refusal_names_the_slot_the_length_and_the_digests() {
        let dir = tempfile::tempdir().unwrap();
        let error = resolve_firmware(None, dir.path()).err().unwrap();
        assert_eq!(error, FirmwareError::Missing);
        let text = error.to_string();
        assert!(
            text.contains(Slot::DcBoot.key()) && text.contains("2097152"),
            "{text}"
        );
        for sha1 in dc::digests() {
            assert!(text.contains(sha1), "{text}");
        }
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, vec![0; 0x20_0000]).unwrap();
        assert_eq!(
            resolve_firmware(None, dir.path()).err().unwrap(),
            FirmwareError::Missing
        );
        let chosen = resolve_firmware(Some(&path), dir.path()).err().unwrap();
        assert!(matches!(chosen, FirmwareError::Unusable { .. }));
        assert!(!chosen.to_string().contains("private-name"), "{chosen}");
    }

    #[test]
    fn television_standard_selects_the_starting_rate_without_overriding_vga() {
        use top_host_api::CoreSession as _;
        assert_eq!(chosen_broadcast(Some("invalid")), None);
        assert_eq!(chosen_broadcast(None), None);
        assert_eq!(
            BROADCASTS.map(|(key, _)| chosen_broadcast(Some(key))),
            [None, Some(Broadcast::Pal), Some(Broadcast::Ntsc)]
        );
        let mut start = start();
        for (region, choice, cable, fifty) in [
            (ConsoleRegion::Japan, None, Cable::Composite, false),
            (ConsoleRegion::NorthAmerica, None, Cable::Rgb, false),
            (ConsoleRegion::Europe, None, Cable::Composite, true),
            (ConsoleRegion::Europe, Some("auto"), Cable::Vga, false),
            (ConsoleRegion::NorthAmerica, Some("pal"), Cable::Rgb, true),
            (ConsoleRegion::Europe, Some("ntsc"), Cable::Composite, false),
            (ConsoleRegion::Europe, Some("pal"), Cable::Vga, false),
        ] {
            start.profile = console_profile(region, chosen_broadcast(choice));
            if choice.is_none() || choice == Some("auto") {
                assert_eq!(start.profile, ConsoleProfile::retail(region));
            }
            start.profile.cable = cable;
            let fps = start.open().unwrap().av_info().fps;
            let denominator = fps.denominator.get();
            if fifty {
                assert_eq!(fps.numerator, 50 * denominator);
            } else {
                assert_eq!(fps.numerator * 1001, 60_000 * denominator);
            }
        }
    }

    #[test]
    fn region_and_cable_parsers_handle_all_choices() {
        assert_eq!(chosen_region(None), None);
        assert_eq!(
            REGIONS.map(|(key, _)| chosen_region(Some(key))),
            [
                None,
                Some(ConsoleRegion::Japan),
                Some(ConsoleRegion::NorthAmerica),
                Some(ConsoleRegion::Europe),
            ]
        );
        assert_eq!(
            CABLES.map(|(key, _)| chosen_cable(Some(key))),
            [Cable::Composite, Cable::Rgb, Cable::Vga]
        );
        assert_eq!(chosen_cable(None), Cable::Composite);
    }

    #[test]
    fn renderer_and_internal_resolution_parsers_round_trip_every_choice() {
        assert_eq!(chosen_renderer(None), RendererChoice::Software);
        assert_eq!(chosen_renderer(Some("invalid")), RendererChoice::Software);
        assert_eq!(RendererChoice::parse(Some("invalid")), None);
        assert_eq!(
            RENDERERS.map(|(key, _)| chosen_renderer(Some(key))),
            [RendererChoice::Software, RendererChoice::Gpu]
        );
        for renderer in [RendererChoice::Software, RendererChoice::Gpu] {
            assert_eq!(RendererChoice::parse(Some(renderer.key())), Some(renderer));
            assert_eq!(renderer_label(renderer), renderer.label());
        }

        assert_eq!(chosen_internal_resolution(None), ResolutionScale::NATIVE);
        assert_eq!(
            chosen_internal_resolution(Some("invalid")),
            ResolutionScale::NATIVE
        );
        assert_eq!(parse_internal_resolution(Some("0x")), None);
        assert_eq!(parse_internal_resolution(Some("9x")), None);
        assert_eq!(
            INTERNAL_RESOLUTIONS.len(),
            Pvr2RenderOptions::SUPPORTED_FACTORS.len()
        );
        for ((key, _), factor) in INTERNAL_RESOLUTIONS
            .iter()
            .zip(Pvr2RenderOptions::SUPPORTED_FACTORS)
        {
            let scale = parse_internal_resolution(Some(key)).expect("valid scale key");
            assert_eq!(scale.factor(), factor);
            assert_eq!(scale.to_string(), *key);
            assert_eq!(chosen_internal_resolution(Some(key)), scale);
        }
    }

    #[test]
    fn exact_and_fast_profiles_refuse_scaled_options_and_play_allows_full_ladder() {
        use top_gfx::draw3d::{MetalDeviceCapabilities, StaticMetalProbe};

        let scale_4x = ResolutionScale::new(4).unwrap();
        assert_eq!(
            validate_render_options(ExecutionProfile::Exact, ResolutionScale::NATIVE),
            Ok(Pvr2RenderOptions::exact())
        );
        assert_eq!(
            validate_render_options(ExecutionProfile::Exact, scale_4x),
            Err(TranslateError::ScaleForbiddenInExact(scale_4x))
        );
        assert_eq!(
            validate_render_options(ExecutionProfile::Fast, scale_4x),
            Err(TranslateError::ScaleRequiresPlayProfile {
                scale: scale_4x,
                profile: ExecutionProfile::Fast,
            })
        );
        for factor in Pvr2RenderOptions::SUPPORTED_FACTORS {
            let scale = ResolutionScale::new(factor).unwrap();
            let opts = validate_render_options(ExecutionProfile::Play, scale).unwrap();
            assert_eq!(opts.profile(), ExecutionProfile::Play);
            assert_eq!(opts.resolution_scale(), scale);
            let cfg = opts.to_translate_config(640, 480).unwrap();
            assert_eq!(cfg.scale, scale);
            assert!(!cfg.exact_profile);
        }

        let metal_probe = StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE);

        // Exact enforces 1x software even when Metal is available.
        let exact_forced = ResolvedRenderConfig::resolve(
            ExecutionProfile::Exact,
            RendererChoice::Gpu,
            scale_4x,
            &metal_probe,
        );
        assert_eq!(exact_forced.effective_renderer, RendererChoice::Software);
        assert_eq!(
            exact_forced.effective_backend,
            BackendKind::SoftwareReference
        );
        assert_eq!(exact_forced.effective_scale(), ResolutionScale::NATIVE);
        assert_eq!(
            exact_forced.fallback,
            Some(RenderFallback::ExactProfileForcesSoftwareNative)
        );
        assert!(exact_forced.fallback_note().is_some());

        // Play + GPU + Apple Silicon Metal enables Metal at requested scale.
        let play_metal = ResolvedRenderConfig::resolve(
            ExecutionProfile::Play,
            RendererChoice::Gpu,
            scale_4x,
            &metal_probe,
        );
        assert_eq!(play_metal.effective_renderer, RendererChoice::Gpu);
        assert_eq!(play_metal.effective_backend, BackendKind::Metal);
        assert_eq!(play_metal.effective_scale(), scale_4x);
        assert_eq!(play_metal.fallback, None);
        assert_eq!(
            play_metal.to_translate_config(640, 480).unwrap().scale,
            scale_4x
        );
    }

    #[test]
    fn fast_and_unavailable_gpu_fall_back_to_native_software() {
        use top_gfx::draw3d::{MetalDeviceCapabilities, NullMetalProbe, StaticMetalProbe};

        let scale_4x = ResolutionScale::new(4).unwrap();
        let metal_probe = StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE);

        // Play + GPU without Metal honestly falls back to native 1x SoftwareReference
        // while preserving requested_scale and the fallback reason.
        let play_fallback = ResolvedRenderConfig::resolve(
            ExecutionProfile::Play,
            RendererChoice::Gpu,
            scale_4x,
            &NullMetalProbe,
        );
        assert_eq!(play_fallback.requested_renderer, RendererChoice::Gpu);
        assert_eq!(play_fallback.requested_scale, scale_4x);
        assert_eq!(play_fallback.effective_renderer, RendererChoice::Software);
        assert_eq!(
            play_fallback.effective_backend,
            BackendKind::SoftwareReference
        );
        assert_eq!(play_fallback.effective_scale(), ResolutionScale::NATIVE);
        assert_eq!(
            play_fallback.fallback,
            Some(RenderFallback::GpuBackendFallback(
                MetalFallbackReason::NoMetalDevice
            ))
        );

        // Fast enforces 1x software for both GPU and >1x scaling even when Metal is available.
        let fast_gpu = ResolvedRenderConfig::resolve(
            ExecutionProfile::Fast,
            RendererChoice::Gpu,
            ResolutionScale::NATIVE,
            &metal_probe,
        );
        assert_eq!(fast_gpu.effective_renderer, RendererChoice::Software);
        assert_eq!(fast_gpu.effective_backend, BackendKind::SoftwareReference);
        assert_eq!(fast_gpu.effective_scale(), ResolutionScale::NATIVE);
        assert_eq!(fast_gpu.fallback, Some(RenderFallback::PlayProfileRequired));

        let fast_scaled = ResolvedRenderConfig::resolve(
            ExecutionProfile::Fast,
            RendererChoice::Gpu,
            scale_4x,
            &metal_probe,
        );
        assert_eq!(fast_scaled.effective_renderer, RendererChoice::Software);
        assert_eq!(
            fast_scaled.effective_backend,
            BackendKind::SoftwareReference
        );
        assert_eq!(fast_scaled.effective_scale(), ResolutionScale::NATIVE);
        assert_eq!(
            fast_scaled.fallback,
            Some(RenderFallback::PlayProfileRequired)
        );

        let fast_software_native = ResolvedRenderConfig::resolve(
            ExecutionProfile::Fast,
            RendererChoice::Software,
            ResolutionScale::NATIVE,
            &metal_probe,
        );
        assert_eq!(
            fast_software_native.effective_renderer,
            RendererChoice::Software
        );
        assert_eq!(
            fast_software_native.effective_scale(),
            ResolutionScale::NATIVE
        );
        assert_eq!(fast_software_native.fallback, None);

        // Play + Software stays native 1x with an honest note when scale > 1x is configured.
        let play_sw = ResolvedRenderConfig::resolve(
            ExecutionProfile::Play,
            RendererChoice::Software,
            scale_4x,
            &metal_probe,
        );
        assert_eq!(play_sw.effective_renderer, RendererChoice::Software);
        assert_eq!(play_sw.effective_scale(), ResolutionScale::NATIVE);
        assert_eq!(
            play_sw.fallback,
            Some(RenderFallback::SoftwareRendererNativeOnly)
        );
    }

    #[test]
    fn a_scale_above_the_device_keeps_the_gpu_at_its_limit() {
        use top_gfx::draw3d::{MetalDeviceCapabilities, StaticMetalProbe};

        let native_only = StaticMetalProbe(MetalDeviceCapabilities {
            max_scale: ResolutionScale::NATIVE,
            ..MetalDeviceCapabilities::APPLE_SILICON_REFERENCE
        });
        let resolve = |factor| {
            ResolvedRenderConfig::resolve(
                ExecutionProfile::Play,
                RendererChoice::Gpu,
                ResolutionScale::new(factor).unwrap(),
                &native_only,
            )
        };
        assert_eq!(resolve(1).fallback, None);
        let limited = resolve(4);
        assert_eq!(limited.requested_scale, ResolutionScale::new(4).unwrap());
        assert_eq!(limited.effective_renderer, RendererChoice::Gpu);
        assert_eq!(limited.effective_backend, BackendKind::Metal);
        assert_eq!(limited.effective_scale(), ResolutionScale::NATIVE);
        assert_eq!(limited.fallback, Some(RenderFallback::GpuScaleLimited));
    }

    /// What draws in a new session, which says it once. A session is large, so
    /// each has a call of its own on the small stack of a test.
    fn renderer_of(start: &DcStart) -> Option<top_session::dc::DrawnBy> {
        let mut session = start.open().unwrap();
        let drawn_by = session.renderer();
        assert_eq!(session.take_renderer_news(), drawn_by);
        assert_eq!(session.take_renderer_news(), None);
        drawn_by
    }

    #[test]
    fn only_balanced_with_the_gpu_choice_opens_the_renderer_of_the_host() {
        use top_gfx::draw3d::{MetalDeviceCapabilities, StaticMetalProbe};
        use top_session::dc::DrawnBy;

        let gpu = |profile| {
            ResolvedRenderConfig::resolve(
                profile,
                RendererChoice::Gpu,
                ResolutionScale::NATIVE,
                &StaticMetalProbe(MetalDeviceCapabilities::APPLE_SILICON_REFERENCE),
            )
        };
        let mut start = start();
        start.renderer = Some(|| Err("no device".into()));
        start.execution = ExecutionProfile::Play;
        assert_eq!(renderer_of(&start), None, "software choice");

        start.render = gpu(ExecutionProfile::Play);
        let refused = DrawnBy::Software("no device".into());
        assert_eq!(renderer_of(&start), Some(refused));

        start.renderer = None;
        assert!(matches!(renderer_of(&start), Some(DrawnBy::Software(_))));

        start.renderer = Some(|| panic!("Accurate does not open a renderer"));
        start.execution = ExecutionProfile::Exact;
        start.render = gpu(ExecutionProfile::Exact);
        assert_eq!(renderer_of(&start), None);
    }

    /// The scale of a new session, in a call of its own as in [`renderer_of`].
    fn scale_of(start: &DcStart) -> u32 {
        start.open().unwrap().internal_resolution()
    }

    /// A renderer that never has to draw.
    struct Idle;

    impl FrameRenderer for Idle {
        fn name(&self) -> String {
            "idle".into()
        }

        fn render(
            &self,
            _: &top_core::dc::graphics::Snapshot<'_>,
            _: &mut dyn FnMut(usize, &[u8]),
        ) -> Result<top_core::dc::Drawn, top_core::dc::Declined> {
            Err(top_core::dc::Declined::Frame)
        }
    }

    #[test]
    fn the_session_gets_the_scale_that_the_device_draws() {
        use top_gfx::draw3d::{MetalDeviceCapabilities, StaticMetalProbe};

        let mut start = start();
        start.execution = ExecutionProfile::Play;
        let probe = StaticMetalProbe(MetalDeviceCapabilities {
            max_scale: ResolutionScale::new(4).unwrap(),
            ..MetalDeviceCapabilities::APPLE_SILICON_REFERENCE
        });
        for (chosen, renderer, expected) in [
            (1, RendererChoice::Gpu, 1),
            (3, RendererChoice::Gpu, 3),
            (8, RendererChoice::Gpu, 4),
            (3, RendererChoice::Software, 1),
        ] {
            let chosen = ResolutionScale::new(chosen).unwrap();
            start.render =
                ResolvedRenderConfig::resolve(ExecutionProfile::Play, renderer, chosen, &probe);
            start.renderer = Some(|| Ok(Box::new(Idle)));
            assert_eq!(scale_of(&start), expected, "{chosen} {renderer:?}");
            start.renderer = Some(|| Err("no device".into()));
            assert_eq!(scale_of(&start), 1);
        }
    }
}
