// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_core::{
    LdLine, LdMix, LdRegion, LdRun, PictureKey,
    av::{Aperture, FieldInfo, Parity, PixelCode, SourceId, SourceLine, SourceSpan, VideoStandard},
};

const KEY: PictureKey = PictureKey {
    side: [0xab; 32],
    region: LdRegion::Active,
    index: 0,
};
const MIX: LdMix = LdMix {
    picture: Some(KEY),
    second: false,
    mode: 2,
    graphics: 63,
    backdrop: 0,
    blank: false,
    hold: true,
};

fn field() -> Field<'static> {
    Field {
        info: FieldInfo {
            index: 42,
            start: 0,
            end: 10260,
            complete: true,
            aligned: true,
            parity: Parity::Even,
            start_cut: None,
            standard: VideoStandard::Ntsc,
            aperture: Aperture::FullRaster,
        },
        source: SourceId::MegaDrive,
        lines: &[SourceLine {
            raster: 0,
            origin: 0,
            first_span: 0,
            span_count: 1,
        }],
        spans: &[SourceSpan {
            first: 0,
            start: 1470,
            count: 2,
            period: 30,
        }],
        codes: &[PixelCode(0xeee); 2],
        select: &[],
    }
}

fn tracks() -> LdVideo<'static> {
    LdVideo {
        backdrop: &[0, 1],
        lines: &[LdLine {
            raster: 0,
            runs: 0..1,
        }],
        runs: &[LdRun {
            start: 0,
            len: 1530,
            mix: MIX,
        }],
    }
}

#[test]
fn mld1_pins_full_vid2_and_counted_controls_in_span_order() {
    let mut f = field();
    let mut video = tracks();
    let mut bytes = alloc::vec::Vec::from(&b"MLD1VID2"[..]);
    bytes.extend([1, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1]);
    for value in [1470u32, 30, 2, 0xeee, 0xeee, 0] {
        bytes.extend(value.to_be_bytes());
    }
    bytes.extend([0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 5, 250, 1]);
    bytes.extend(KEY.side);
    bytes.extend([1, 0, 0, 0, 0, 0, 2, 63, 0, 0, 1]);
    assert_eq!(digest(&f, video), Some(top_state::xxh64(0, &bytes)));
    let short = [LdRun {
        len: 1529,
        ..video.runs[0]
    }];
    assert_eq!(
        digest(
            &f,
            LdVideo {
                runs: &short,
                ..video
            }
        ),
        None
    );
    video.backdrop = &[1, 0];
    assert_ne!(digest(&f, video), digest(&f, tracks()));
    video.backdrop = &[0];
    assert_eq!(digest(&f, video), None);
    f.info.complete = false;
    assert_eq!(digest(&f, tracks()), None);
}

struct Source(Option<alloc::vec::Vec<u8>>);
impl Decoder for Source {
    fn picture(&mut self, key: PictureKey) -> Option<&[u8]> {
        assert_eq!(key, KEY);
        self.0.as_deref()
    }
}
fn source() -> Source {
    use top_mmi_synth::video::{
        PictureParams, VideoDimensions, VideoRegion, synthesize_picture_rgb24,
    };
    Source(Some(synthesize_picture_rgb24(PictureParams {
        dimensions: VideoDimensions::NTSC_FULL,
        side_no: 1,
        is_clv: false,
        qon_index: 3,
        region: VideoRegion::Active,
        region_local_index: 0,
        vbi: top_mmi_synth::vbi::PictureVbi::default(),
    })))
}

const SETTINGS: Settings = Settings {
    dac: crate::MEASURED,
    active: true,
    h40: false,
};
const CONTROL: top_host_api::RunControl = top_host_api::RunControl {
    video: true,
    audio: false,
    audio_never_needed: true,
    phase: top_host_api::ExecutionPhase::Retained,
};
fn pixel(image: &Projection, x: usize, y: usize) -> u32 {
    let f = image.frame();
    let n = y * f.pitch as usize + 4 * x;
    u32::from_ne_bytes(f.pixels[n..n + 4].try_into().unwrap())
}

#[test]
fn t2b_equal_codes_use_different_faders_and_pass_identity_is_exclusive() {
    let mut output = Output::default();
    let mut decoder = source();
    let mut previous = None;
    for _ in 0..2 {
        output.finish(&field(), Some(tracks()), Some(7), CONTROL, SETTINGS);
        let old = output.packet.take().unwrap();
        output.finish(&field(), Some(tracks()), Some(7), CONTROL, SETTINGS);
        assert!(!output.accept(old.project(&mut decoder)));
        let packet = output.packet.take().unwrap();
        assert!(output.accept(packet.project(&mut decoder)));
        let image = output.result.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(pixel(image, 0, 0), 0x00ff_ffff);
        assert_eq!(pixel(image, 5, 0), 0x0001_0000);
        let pair = (output.evidence.unwrap(), image.digest());
        assert_eq!(*previous.get_or_insert(pair), pair);
    }
    output.finish(&field(), Some(tracks()), Some(7), CONTROL, SETTINGS);
    let stale = output.packet.take().unwrap();
    output.begin(false);
    output.finish(
        &field(),
        Some(tracks()),
        Some(7),
        top_host_api::RunControl {
            video: false,
            ..CONTROL
        },
        SETTINGS,
    );
    assert!(output.packet.is_none());
    assert_eq!(output.evidence, previous.map(|p| p.0));
    output.invalidate();
    output.finish(&field(), Some(tracks()), Some(7), CONTROL, SETTINGS);
    assert!(!output.accept(stale.project(&mut decoder)));
    let packet = output.packet.take().unwrap();
    let pass = packet.pass();
    assert!(output.accept(packet.project(&mut Source(None))));
    assert_eq!(
        output.result.unwrap().err(),
        Some(Fault {
            pass,
            key: Some(KEY)
        })
    );
    assert_eq!(output.evidence, previous.map(|p| p.0));
}

#[test]
fn t2b_field_markers_ignore_vdp_parity_and_h40_starts_fifteen_samples_late() {
    let mut decoder = source();
    let pass = Pass {
        generation: 1,
        cut: 10260,
        id: 1,
    };
    for parity in [Parity::Even, Parity::Odd] {
        let mut f = field();
        f.info.parity = parity;
        for (second, marker) in [(false, 0x00a5_80ca), (true, 0x005a_80ca)] {
            let runs = [LdRun {
                start: 0,
                len: 10260,
                mix: LdMix {
                    second,
                    graphics: 0,
                    ..MIX
                },
            }];
            let t = LdVideo {
                runs: &runs,
                ..tracks()
            };
            let image = Request::seal(
                pass,
                &f,
                t,
                Settings {
                    active: false,
                    ..SETTINGS
                },
            )
            .project(&mut decoder)
            .result
            .unwrap();
            assert_eq!(pixel(&image, 12, 30), marker);
            assert_eq!(pixel(&image, 1494, 30), 0);
        }
    }
    let mut f = field();
    f.spans = &[SourceSpan {
        first: 0,
        start: 1206,
        period: 24,
        count: 2,
    }];
    let image = Request::seal(
        pass,
        &f,
        tracks(),
        Settings {
            h40: true,
            ..SETTINGS
        },
    )
    .project(&mut decoder)
    .result
    .unwrap();
    assert_eq!(pixel(&image, 14, 0), 0);
    assert_eq!(pixel(&image, 15, 0), 0x00ff_ffff);
}

#[test]
fn t2b_blank_preserves_faders_and_dac_changes_only_resolved_evidence() {
    let mut output = Output::default();
    let mut prior = None;
    let runs = [LdRun {
        mix: LdMix { blank: true, ..MIX },
        ..tracks().runs[0]
    }];
    let blank = LdVideo {
        runs: &runs,
        ..tracks()
    };
    for dac in [crate::MEASURED, crate::PLACEHOLDER] {
        output.begin(false);
        output.finish(
            &field(),
            Some(blank),
            Some(12),
            CONTROL,
            Settings { dac, ..SETTINGS },
        );
        let packet = output.packet.take().unwrap();
        assert_eq!(packet.keys().next(), None);
        assert!(output.accept(packet.project(&mut Source(None))));
        let image = output.result.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(pixel(image, 5, 0), 0);
        if let Some((evidence, rgb)) = prior {
            assert_eq!(pixel(image, 0, 0), 0);
            assert_eq!(output.evidence, Some(evidence));
            assert_ne!(image.digest(), rgb);
        } else {
            assert_eq!(pixel(image, 0, 0), 0x00ff_ffff);
            prior = Some((output.evidence.unwrap(), image.digest()));
        }
    }
}

#[test]
fn aud1_survives_an_unresolved_video_track() {
    let mut output = Output::default();
    output.finish(&field(), None, Some(99), CONTROL, SETTINGS);
    assert_eq!(
        output.evidence,
        Some(Evidence {
            mld1: None,
            aud1: Some(99)
        })
    );
    assert!(output.packet.is_none());
}

#[test]
fn equally_numbered_passes_from_different_sessions_do_not_match() {
    let mut a = Output::default();
    let mut b = Output::default();
    for output in [&mut a, &mut b] {
        output.finish(&field(), Some(tracks()), Some(1), CONTROL, SETTINGS);
    }
    let req = a.packet.take().unwrap();
    assert_eq!(req.pass(), b.packet.as_ref().unwrap().pass());
    assert!(!b.accept(req.failed()));
}

#[test]
fn mld1_rejects_wide_video_evidence() {
    let narrow = field();
    let spans = [SourceSpan {
        start: 1 << 32,
        ..narrow.spans[0]
    }];
    let wide = Field {
        spans: &spans,
        ..narrow
    };
    assert!(wide.digest().is_some());
    assert_eq!(digest(&wide, tracks()), None);
}
