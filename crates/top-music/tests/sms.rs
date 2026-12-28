// SPDX-License-Identifier: MPL-2.0
use std::fmt::Write as _;

use sha2::{Digest, Sha256};
use top_music::{
    Instrument, RenderProfile, System, Ym2413Instrument, compiler, format,
    render::{Channel, Options, OutputSource, Renderer, SmsChannel},
    vgm::{self, Format},
};

fn fixture(target: &str, profile: &str, fm: usize, rhythm: usize) -> top_music::Song {
    let extra = fm + rhythm;
    let mut source = format!(
        "version = 2\nengine = 1\ntarget = \"{target}\"\nrender_profile = \"{profile}\"\n\
         [instruments.00]\nkind = \"psg\"\nvolume = 12\n"
    );
    if fm != 0 {
        source.push_str("[instruments.01]\nkind = \"ym2413\"\npreset = 1\nvolume = 15\n");
    }
    if rhythm != 0 {
        source.push_str("[instruments.02]\nkind = \"rhythm\"\nvolume = 14\n");
    }
    source.push_str("[[subsongs]]\nspeed = 16\norders = [[");
    source.push_str(&vec!["\"00\""; 4 + extra].join(", "));
    source.push_str("]]\npatterns = [\n");
    let pan = if target == "gg" { "2102" } else { "..." };
    writeln!(source, "{{00 = [\"A-4 00 0E {pan}\", \"OFF .. .. ...\"]}},").unwrap();
    source.push_str("{00 = [\"... .. .. ...\"]},\n{00 = [\"... .. .. ...\"]},\n");
    source.push_str("{00 = [\"C-4 00 08 2011\", \"OFF .. .. ...\"]},\n");
    for channel in 0..fm {
        let row = if channel == 0 {
            "C-4 01 0F ..."
        } else {
            "... .. .. ..."
        };
        writeln!(source, "{{00 = [\"{row}\", \"OFF .. .. ...\"]}},").unwrap();
    }
    for _ in 0..rhythm {
        source.push_str("{00 = [\"C-4 02 0E ...\", \"OFF .. .. ...\"]},\n");
    }
    source.push_str("]\n");
    format::read_song(&source).unwrap()
}

type Fixture = (
    &'static str,
    &'static str,
    usize,
    usize,
    u32,
    u8,
    &'static str,
);
const GOLDENS: [Fixture; 6] = [
    (
        "sms",
        "sms-ntsc-v1",
        0,
        0,
        3_579_545,
        6,
        "7ef67732468c741a0d7c3c6b88b1f1747f1097daabd3c58b5be3de313130a16d",
    ),
    (
        "sms",
        "sms-pal-v1",
        0,
        0,
        3_546_895,
        6,
        "734efd1ab485a6ad51910e52aed41de030e44113bcdeecbe0d9f98b47548e8d3",
    ),
    (
        "gg",
        "gg-ntsc-v1",
        0,
        0,
        3_579_545,
        2,
        "c4015bf42ce8955de4f2b52f4e5a4661994fbf4e3d8ccc8f0da146defa09c465",
    ),
    (
        "sg1000",
        "sg1000-ntsc-v1",
        0,
        0,
        3_579_545,
        5,
        "c6f448a76d8fdce9e089038ef53d344f0a80eb592cd4c0743886f27e19d329b4",
    ),
    (
        "sms-fm",
        "sms-fm-ntsc-v1",
        9,
        0,
        3_579_545,
        6,
        "289514f868f4a85d2aa6b341085d2ea020c50a1840bd80762add459f68a1a630",
    ),
    (
        "sms-fm-rhythm",
        "sms-fm-ntsc-v1",
        6,
        5,
        3_579_545,
        6,
        "b5eb2c267cf31da67714312ac9caca489110c07b601c6baecc1d636b1f1cd160",
    ),
];

#[test]
fn profile_pcm_goldens_and_vgm_headers() {
    for (target, profile, fm, rhythm, clock, flags, golden) in GOLDENS {
        let song = fixture(target, profile, fm, rhythm);
        let renderer = Renderer::new(&song, 0, Options::default()).unwrap();
        let mix = renderer.render(None).unwrap();
        let tone = renderer
            .render_source(Some(Channel::Sms(SmsChannel::Psg(0))))
            .unwrap();
        assert_ne!(mix, tone);
        assert!(tone.iter().any(|frame| frame[0] != 0));
        if target == "gg" {
            assert!(tone.iter().all(|frame| frame[1] == 0));
        }
        let mut hash = Sha256::new();
        for frame in mix {
            for sample in frame {
                hash.update(sample.to_le_bytes());
            }
        }
        let digest = format!("{:x}", hash.finalize());
        assert_eq!(digest, golden, "{profile}/{target}");
        if fm > 0 {
            let stem = renderer
                .render_source(Some(Channel::Sms(SmsChannel::Fm(OutputSource::Melody(0)))))
                .unwrap();
            assert!(stem.iter().any(|frame| frame[0] != 0));
        }
        if rhythm > 0 {
            for drum in 0..5 {
                let stem = renderer
                    .render_source(Some(Channel::Sms(SmsChannel::Fm(OutputSource::Rhythm(
                        drum,
                    )))))
                    .unwrap();
                assert!(stem.iter().any(|frame| frame[0] != 0), "drum {drum}");
            }
        }

        let compiled = compiler::sms::compile(&song, 0, compiler::Options::default()).unwrap();
        let projection = vgm::project_sms(
            &compiled.events,
            compiled.profile,
            compiled.end_time(),
            compiled.loop_time(),
        )
        .unwrap();
        let vgm = vgm::export(&song, 0, Format::Vgm).unwrap();
        assert_eq!(&vgm[0x0c..0x10], &u32::to_le_bytes(clock));
        assert_eq!(
            &vgm[0x10..0x14],
            &u32::to_le_bytes(if fm > 0 { clock } else { 0 })
        );
        assert_eq!(vgm[0x2b], flags);
        assert_eq!(
            &vgm[0x28..0x2b],
            if target == "sg1000" {
                &[3, 0, 15]
            } else {
                &[9, 0, 16]
            }
        );
        assert!(
            projection
                .operations
                .iter()
                .any(|op| matches!(op.operation, vgm::Operation::Psg(_)))
        );
        if target == "gg" {
            assert_eq!(
                projection.operations.first(),
                Some(&vgm::TimedOperation {
                    sample: 0,
                    operation: vgm::Operation::GgStereo(0xff),
                })
            );
            assert_eq!(vgm[0x40..0x42], [0x4f, 0xff]);
            assert!(
                projection
                    .operations
                    .iter()
                    .any(|op| op.operation == vgm::Operation::GgStereo(0xfe))
            );
        }
        if fm > 0 {
            assert!(
                projection
                    .operations
                    .iter()
                    .any(|op| matches!(op.operation, vgm::Operation::Ym2413 { reg: 0x20, .. }))
            );
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.topsong");
        format::save_song(&path, &song).unwrap();
        assert_eq!(format::load_song(&path).unwrap(), song);
    }
}

#[test]
fn custom_patch_can_be_shared_but_not_conflict() {
    let mut song = fixture("sms-fm", "sms-fm-ntsc-v1", 9, 0);
    assert_eq!(song.target, System::SmsFm);
    assert_eq!(song.render_profile, RenderProfile::SmsFmNtsc);
    let note = song.subsongs[0].patterns[4][&top_music::Id(0)][0].clone();
    song.subsongs[0].patterns[5]
        .get_mut(&top_music::Id(0))
        .unwrap()[0] = note;
    let patch = Ym2413Instrument {
        preset: 0,
        volume: 15,
        custom: Some([1, 1, 15, 0, 0xf4, 0xf4, 0x24, 0x24]),
    };
    song.instruments
        .insert(top_music::Id(1), Instrument::Ym2413(patch.clone()));
    assert!(compiler::sms::compile(&song, 0, compiler::Options::default()).is_ok());
    song.instruments.insert(
        top_music::Id(2),
        Instrument::Ym2413(Ym2413Instrument {
            custom: Some([0; 8]),
            ..patch
        }),
    );
    song.subsongs[0].patterns[5]
        .get_mut(&top_music::Id(0))
        .unwrap()[0]
        .instrument = Some(top_music::Id(2));
    assert!(matches!(
        compiler::sms::compile(&song, 0, compiler::Options::default()),
        Err(compiler::Error::Voice {
            channel: 5,
            reason: "YM2413 voices require different shared custom patches",
            ..
        })
    ));
}
