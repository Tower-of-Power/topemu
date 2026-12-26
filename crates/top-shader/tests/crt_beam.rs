// SPDX-License-Identifier: MPL-2.0
#![cfg(any(target_os = "linux", target_os = "macos"))]

use librashader::{
    FilterMode, ImageFormat,
    reflect::{
        CompilePresetTarget, CompileShader, ReflectShader, SpirvCompilation,
        cross::{GlslVersion, SpirvCross},
        targets::GLSL,
    },
    runtime::gl::error::FilterChainError,
};
use top_shader::{BuiltIn, Preset};

#[test]
fn both_passes_compile_for_both_desktop_presenters() {
    let preset = Preset::BuiltIn(BuiltIn::CrtBeam);
    assert_eq!(preset.scale(), None);
    for version in [GlslVersion::Glsl330, GlslVersion::Glsl410] {
        let pack = preset.load().unwrap();
        assert_eq!(pack.pass_count, 2);
        let [decode, beam] = &pack.passes[..] else {
            panic!("expected two passes")
        };
        assert!(decode.meta.scaling.valid && decode.meta.float_framebuffer);
        assert_eq!(decode.data.format, ImageFormat::R16G16B16A16Sfloat);
        assert_eq!(decode.meta.filter, FilterMode::Nearest);
        assert_eq!(beam.meta.filter, FilterMode::Linear);
        assert!(!beam.meta.scaling.valid && !beam.meta.srgb_framebuffer);
        let (passes, semantics) =
            GLSL::compile_preset_passes::<SpirvCompilation, SpirvCross, FilterChainError>(
                pack.passes,
                pack.textures.iter().map(|texture| &texture.meta),
            )
            .unwrap();
        for (index, (_, mut compiler)) in passes.into_iter().enumerate() {
            compiler.validate().unwrap();
            compiler.reflect(index, &semantics).unwrap();
            let shader = compiler.compile(version).unwrap();
            assert!(shader.vertex.contains("void main()"));
            assert!(shader.fragment.contains("void main()"));
        }
    }
}

// Independently integrate the spot by midpoint quadrature. The GL corpus
// checks the analytic pixel averages from the actual shader by readback.
fn spot(distance: f64, radius: f64) -> f64 {
    let u = (distance.abs() / radius).min(1.0);
    (1.0 - u).powi(2) * (1.0 + 2.0 * u) / radius
}

#[test]
fn widening_spreads_one_unit_of_energy_at_every_drive() {
    let mut previous_width = 0;
    for drive in [0.0_f64, 0.01, 0.18, 0.5, 1.0] {
        let radius = 0.52 + 0.34 * drive.sqrt();
        let samples = (-1000..1000).map(|i| spot((f64::from(i) + 0.5) / 1000.0, radius));
        let width = samples.clone().filter(|&v| v >= 0.5 / radius).count();
        assert!(width > previous_width);
        previous_width = width;
        assert!((samples.sum::<f64>() / 1000.0 - 1.0).abs() < 1e-8);
    }
}

#[test]
fn sdr_shoulder_and_proposed_linear_hdr_budget_bound_every_stripe() {
    // At fixed channel peak the narrowest permitted spot is the worst
    // case at the centre. Also check the envelope out to its edges.
    for code in 0..=255 {
        let peak = f64::from(code) / 255.0;
        for radius in [0.52 + 0.306 * peak, 0.52 + 0.34 * peak.sqrt()] {
            for i in 0..=100 {
                let d = f64::from(i) / 100.0;
                assert!(peak * spot(d, radius) <= spot(d, 1.0) / 0.826 + 1e-12);
            }
        }
        let light = peak / 0.826;
        for headroom in [1.0_f64, 2.5, 3.0, 4.0] {
            let t = ((light - 0.35) / 0.65).clamp(0.0, 1.0);
            let depth = if headroom > 1.0 {
                ((0.826 * headroom - 1.0) / 2.0).min(1.0)
            } else {
                0.14 - 0.112 * t * t * (3.0 - 2.0 * t)
            };
            let limit = light * (1.0 + 2.0 * depth);
            let mapped = if headroom <= 1.0 && limit > 0.82 {
                light * (1.0 - 0.18_f64.powi(2) / (limit - 0.64)) / limit
            } else {
                light
            };
            let high = mapped * (1.0 + 2.0 * depth);
            let low = mapped * (1.0 - depth);
            assert!(high.is_finite() && low >= 0.0 && high <= headroom + 1e-12);
            assert!(((high + 2.0 * low) / 3.0 - mapped).abs() < 1e-12);
            assert!(code == 0 || high > 0.0);
        }
    }
}
