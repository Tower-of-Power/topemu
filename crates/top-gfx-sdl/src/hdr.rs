// SPDX-License-Identifier: MPL-2.0
//! Display policy for the window presenter. Read the SDL properties before
//! pacing each frame. Only a change of output or display needs a new device.
use crate::{Device, SdlBackend, device};
use sdl3::{render::create_renderer, video::Window};
use std::rc::Rc;
use top_gfx::{
    GfxBackend, GfxError, Rect, SurfaceConfig,
    hdr::{
        AutoHdrMode, DEFAULT_PAPER_WHITE_NITS, HdrCalibration, HdrOutputSpace, HdrParams,
        HdrSettings,
    },
};

/// What the window actually displays, after negotiation and calibration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HdrStatus {
    pub output: HdrOutputSpace,
    /// Peak as a multiple of the selected paper white. One for SDR.
    pub headroom: f32,
}

impl Default for HdrStatus {
    fn default() -> Self {
        Self {
            output: HdrOutputSpace::Sdr,
            headroom: 1.0,
        }
    }
}

/// Keep a failed claim or first presentation from replacing a working SDR
/// canvas on every frame. A successful HDR frame permits recovery after a
/// later device loss. Brightness changes alone do not repair a failed claim.
#[derive(Default)]
pub(crate) struct Claims(Option<(u32, u32, HdrSettings)>);

impl Claims {
    fn begin(&mut self, window: u32, display: Option<u32>, settings: HdrSettings) -> bool {
        let next = display.map(|id| (window, id, settings));
        let previous = std::mem::replace(&mut self.0, next);
        next.is_some() && next != previous
    }

    pub fn clear(&mut self) {
        self.0 = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mapping {
    pub display: u32,
    pub params: HdrParams,
    pub game_scale: f32,
    pub ui_scale: f32,
}

pub(crate) type Uniforms = [[f32; 4]; 12];

impl Mapping {
    // SDL 3.4.22 SDL_windowsmodes.c:548-549 and SDL_waylandcolor.c:174-175
    // report SDR white in units of 80 nits. Cocoa reports 1.0 and relative
    // headroom (SDL_cocoamodes.m:309-324). On EDR, overrides are relative
    // to nominal reference white. The OS controls the actual luminance.
    pub fn resolve(
        settings: HdrSettings,
        display: u32,
        white: f32,
        headroom: f32,
        edr: bool,
    ) -> Option<Self> {
        if settings.mode == AutoHdrMode::Off
            || display == 0
            || !white.is_finite()
            || white <= 0.0
            || !headroom.is_finite()
            || headroom <= 1.0
        {
            return None;
        }
        let unit = if edr { DEFAULT_PAPER_WHITE_NITS } else { 80.0 };
        let peak = unit * white * headroom;
        if !peak.is_finite() {
            return None;
        }
        let paper_white_nits = settings
            .paper_white_nits
            .map_or(DEFAULT_PAPER_WHITE_NITS, f32::from);
        let params = HdrParams::new(
            settings.mode,
            HdrCalibration {
                paper_white_nits,
                peak_nits: peak.min(f32::from(settings.peak_nits.unwrap_or(10_000))),
            },
        );
        (params.headroom() > 1.0).then_some(Self {
            display,
            params,
            game_scale: paper_white_nits / unit,
            ui_scale: if edr { 1.0 } else { white },
        })
    }

    pub fn uniforms(self, output: HdrOutputSpace, games: [Option<Rect>; 2]) -> Uniforms {
        let mut rows = [[0.0; 4]; 12];
        rows[..9].copy_from_slice(&self.params.shader_uniforms());
        rows[9][0] = self.game_scale;
        rows[9][1] = f32::from(u8::from(output == HdrOutputSpace::Hdr10Pq));
        rows[9][2] = self.ui_scale;
        for (row, rect) in rows[10..].iter_mut().zip(games) {
            if let Some(r) = rect.map(crate::source_rect) {
                *row = [r.x, r.y, r.x + r.w, r.y + r.h];
            }
        }
        rows
    }
}

impl SdlBackend {
    /// Allow expansion in these physical game rectangles for the next
    /// presentation only. A preview or library frame has no game rectangles.
    pub fn set_hdr_game_viewports(&mut self, games: [Option<Rect>; 2]) {
        self.hdr_games = games;
    }

    /// Poll the attached window between frames, before selecting vsync.
    /// Returns true if the picture needs repainting. No window is created
    /// for a software surface. Missing headroom or an unsupported pipeline
    /// leaves the window on its SDR presenter.
    ///
    /// # Errors
    /// Returns an error if SDL cannot restore even the SDR canvas or its
    /// target. The shell can then use its normal device recovery.
    pub fn sync_hdr(&mut self, settings: HdrSettings) -> Result<bool, GfxError> {
        let (window, current) = match self.device.as_deref() {
            Some(Device::Window(canvas)) if settings.mode != AutoHdrMode::Off => {
                (canvas.window(), None)
            }
            Some(Device::Hdr(hdr)) => (hdr.window(), Some(hdr)),
            _ => {
                self.hdr_claims.clear();
                return Ok(false);
            }
        };
        let next = device::mapping(window, settings);
        if let (Some(hdr), Some(mapping)) = (current, next) {
            if hdr.mapping().display == mapping.display {
                return Ok(hdr.update(mapping));
            }
        }
        let claim =
            self.hdr_claims
                .begin(window.id(), next.map(|mapping| mapping.display), settings);
        if current.is_none() && !claim {
            return Ok(false);
        }

        let window = window.clone();
        let size = self.size;
        self.retire_surface();
        if let Some(mapping) = next {
            if self.start_hdr(&window, mapping, size).is_ok() {
                return Ok(true);
            }
            self.retire_surface();
        }
        let canvas = create_renderer(window, None).map_err(|_| GfxError::Unsupported)?;
        self.device = Some(Rc::new(Device::Window(canvas)));
        if let Some(size) = size {
            self.configure_surface(&SurfaceConfig { size })?;
        }
        Ok(true)
    }

    fn start_hdr(
        &mut self,
        window: &Window,
        mapping: Mapping,
        size: Option<[u32; 2]>,
    ) -> Result<(), GfxError> {
        self.device = Some(Rc::new(Device::hdr(window, mapping)?));
        if let Some(size) = size {
            self.configure_surface(&SurfaceConfig { size })?;
        }
        Ok(())
    }

    /// A preference alone never advertises an HDR output.
    #[must_use]
    pub fn hdr_status(&self) -> HdrStatus {
        match self.device.as_deref() {
            Some(Device::Hdr(hdr)) => HdrStatus {
                output: hdr.output(),
                headroom: hdr.mapping().params.headroom(),
            },
            _ => HdrStatus::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_gfx::{PresentRequest, ReadTarget, Vsync};

    const VIVID: HdrSettings = HdrSettings {
        mode: AutoHdrMode::Vivid,
        paper_white_nits: None,
        peak_nits: None,
    };

    #[test]
    fn retry_after_a_working_hdr_frame_but_never_loop_on_a_failed_claim() {
        let mut claims = Claims::default();
        assert!(claims.begin(1, Some(2), VIVID));
        claims.clear(); // A frame reached the swapchain before device loss.
        assert!(claims.begin(1, Some(2), VIVID));
        assert!(!claims.begin(1, Some(2), VIVID));
        assert!(!claims.begin(1, None, VIVID));
        assert!(claims.begin(1, Some(2), VIVID));
        assert!(claims.begin(1, Some(3), VIVID));
        assert!(claims.begin(4, Some(3), VIVID));
        let limited = HdrSettings {
            peak_nits: Some(600),
            ..VIVID
        };
        assert!(claims.begin(4, Some(3), limited));
        assert!(!claims.begin(4, Some(3), limited));
    }

    #[test]
    fn no_boost_without_valid_display_light_and_a_request() {
        assert!(Mapping::resolve(HdrSettings::default(), 1, 1.0, 5.0, true).is_none());
        assert!(Mapping::resolve(VIVID, 0, 1.0, 5.0, true).is_none());
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(Mapping::resolve(VIVID, 1, bad, 5.0, false).is_none());
            assert!(Mapping::resolve(VIVID, 1, 1.0, bad, true).is_none());
        }
        assert!(Mapping::resolve(VIVID, 1, 1.0, 1.0, true).is_none());
        assert!(Mapping::resolve(VIVID, 1, 1.0, 2.0, false).is_none());
    }

    #[test]
    fn edr_white_tracks_live_headroom_and_respects_the_user_limit() {
        let native = Mapping::resolve(VIVID, 1, 1.0, 5.0, true).unwrap();
        assert_eq!(native.game_scale.to_bits(), 1.0_f32.to_bits());
        assert_eq!(native.params.headroom().to_bits(), 5.0_f32.to_bits());
        let limited = HdrSettings {
            peak_nits: Some(609),
            ..VIVID
        };
        for (live, expected) in [(2.0, 2.0_f32), (5.0, 3.0)] {
            let map = Mapping::resolve(limited, 1, 1.0, live, true).unwrap();
            assert_eq!(map.params.headroom().to_bits(), expected.to_bits());
        }
    }

    #[test]
    fn linear_ui_white_follows_the_desktop_independently_of_game_settings() {
        for (edr, white) in [(true, 1.0_f32), (false, 2.0), (false, 2.5)] {
            for mode in [
                AutoHdrMode::Subtle,
                AutoHdrMode::Balanced,
                AutoHdrMode::Vivid,
            ] {
                for (paper_white_nits, peak_nits) in [(120, 400), (300, 900)] {
                    let settings = HdrSettings {
                        mode,
                        paper_white_nits: Some(paper_white_nits),
                        peak_nits: Some(peak_nits),
                    };
                    let map = Mapping::resolve(settings, 1, white, 8.0, edr).unwrap();
                    let rows = map.uniforms(HdrOutputSpace::ExtendedLinear, [None; 2]);
                    assert_eq!(rows[9][2].to_bits(), white.to_bits());
                    assert_ne!(rows[9][0].to_bits(), white.to_bits());
                }
            }
        }
    }

    #[test]
    fn scrgb_and_pq_agree_on_absolute_peak_after_a_white_override() {
        // The system is set to 160 nits and reports a 960 nit peak.
        let settings = HdrSettings {
            paper_white_nits: Some(240),
            ..VIVID
        };
        let map = Mapping::resolve(settings, 2, 2.0, 6.0, false).unwrap();
        let linear = map.uniforms(HdrOutputSpace::ExtendedLinear, [None; 2]);
        let pq = map.uniforms(HdrOutputSpace::Hdr10Pq, [None; 2]);
        assert_eq!(linear[9][0].to_bits(), 3.0_f32.to_bits());
        assert_eq!(linear[9][1].to_bits(), 0.0_f32.to_bits());
        assert_eq!(pq[9][1].to_bits(), 1.0_f32.to_bits());
        assert_eq!(
            (linear[0][2] * linear[9][0] * 80.0).to_bits(),
            960.0_f32.to_bits()
        );
        assert_eq!((pq[0][2] * pq[0][3]).to_bits(), 960.0_f32.to_bits());
    }

    #[test]
    fn a_headless_request_keeps_the_software_surface_in_sdr() {
        let mut backend = SdlBackend::default();
        backend
            .configure_surface(&SurfaceConfig { size: [2, 1] })
            .unwrap();
        for settings in [VIVID, HdrSettings::default()] {
            assert!(!backend.sync_hdr(settings).unwrap());
            assert_eq!(backend.hdr_status(), HdrStatus::default());
            assert!(!backend.caps().hdr);
            let frame = backend.begin_frame().unwrap();
            backend
                .end_frame(frame, PresentRequest { vsync: Vsync::Off })
                .unwrap();
            let mut pixels = [0; 8];
            backend
                .read_back(ReadTarget::Composed, &mut pixels)
                .unwrap();
            assert_eq!(pixels, [0, 0, 0, 255, 0, 0, 0, 255]);
        }
    }
}
