// SPDX-License-Identifier: MPL-2.0
//! Shared-runtime anchors using authored input only.
use super::{CONTROL, Sink, handshake};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{env, fs, num::NonZeroU64, time::Instant};
use top_core::{Board, Composition, Md, MdCd, MdOptions, System, cartridge::Format};
use top_host_api::{CoreSession, FrameOutputs, RunOutcome, VideoOut};
use top_session::{MdSettings, NativeSession, SessionSystem};

fn cartridge() -> Vec<u8> {
    let mut rom = vec![0; 0x200];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x1f0] = b'U';
    for op in [0x33fc_u16, 0x8144, 0xc0, 4, 0x5279, 0xff, 0, 0x60f8] {
        rom.extend(op.to_be_bytes());
    }
    rom
}
fn pin(row: &str, bytes: &[u8]) {
    assert!(
        include_str!("../../../testroms/shared-bench.sha1")
            .lines()
            .any(|line| line == format!("{}  {row}", super::sha(bytes))),
        "shared fixture pin mismatch"
    );
}
fn md() -> NativeSession<Md> {
    pin("md", &cartridge());
    NativeSession::new(
        System::load_image(
            Board::EARLY_NTSC,
            &cartridge(),
            Format::Raw,
            Box::new([]),
            &[],
            MdOptions::default(),
            NonZeroU64::MIN,
        )
        .unwrap(),
    )
}
fn pbc() -> NativeSession<Md> {
    // Mode-4 display plus a live RAM/PSG loop. The Z80 remains the useful master.
    let mut rom = vec![0; 0x8000];
    let code = [
        0xf3, 0x3e, 0x40, 0xd3, 0xbf, 0x3e, 0x81, 0xd3, 0xbf, 0x21, 0, 0xc0, 0x34, 0x7e, 0xd3,
        0x7f, 0x18, 0xfa,
    ];
    rom[..code.len()].copy_from_slice(&code);
    pin("pbc", &rom);
    MdSettings::for_pbc(top_core::PbcHost::Md1, false)
        .load_pbc(
            top_core::PbcHost::Md1,
            false,
            top_core::PbcMedia::cartridge(
                rom.into_boxed_slice(),
                top_core::cartridge::sms::Board::sega(
                    top_core::cartridge::sms::SegaWiring::Pages3,
                    None,
                ),
            ),
            NonZeroU64::MIN,
        )
        .unwrap()
}
fn mode1_cart(row: &str) -> &'static str {
    if row == "mode1-active" {
        "active-main.bin"
    } else {
        "main.bin"
    }
}

fn mode1(row: &str) -> NativeSession<MdCd> {
    // The existing authored fixture uploads and executes the Sub program.
    let root = std::path::PathBuf::from(
        env::var_os("TOP_MCD_FIXTURE_DIR").expect("build testroms/mcd and set TOP_MCD_FIXTURE_DIR"),
    );
    let cart = fs::read(root.join(mode1_cart(row))).unwrap();
    let expected = include_str!("../../../testroms/mcd/SHA256SUMS");
    assert!(
        expected
            .lines()
            .any(|line| line == format!("{:x}  {}", Sha256::digest(&cart), mode1_cart(row))),
        "wrong authored MCD fixture"
    );
    let mut bios = vec![0; top_core::CD_BIOS_LEN];
    bios[0x100..0x104].copy_from_slice(b"SEGA");
    let disc = top_content::import_cue(
        &root.join("disc/bench.cue"),
        &top_content::ImportOptions::new(),
    )
    .expect("authored disc import");
    MdSettings::default()
        .load_mode1(top_session::Mode1Content {
            bytes: &cart,
            format: Format::Raw,
            tmss: Box::new([]),
            irom: &[],
            bios: top_core::CdBios::new(
                bios.into_boxed_slice(),
                top_core::CdRegion::Usa,
                top_core::CdModel::Model1,
                top_core::CdBiosStatus::Candidate,
            )
            .unwrap(),
            toc: disc.toc().clone(),
            instance: NonZeroU64::MIN,
            save: None,
        })
        .unwrap()
}
fn field<C: Composition>(session: &mut NativeSession<C>, audio: &mut Sink) -> u64
where
    System<C>: SessionSystem,
    NativeSession<C>: CoreSession,
{
    let mut effects = Sink::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio,
        effects: &mut effects,
    };
    assert_eq!(session.run_frame(CONTROL, &mut out), RunOutcome::FrameDone);
    let VideoOut::Software(frame) = out.video else {
        panic!("missing shared native output")
    };
    assert!(
        frame.field.is_some_and(|info| info.complete),
        "partial native field metadata"
    );
    u64::from(frame.width) * u64::from(frame.height)
}
fn hold<C: Composition>(
    mut session: NativeSession<C>,
    row: &str,
    fields: u32,
    media: &serde_json::Value,
) where
    System<C>: SessionSystem,
    NativeSession<C>: CoreSession,
{
    for _ in 0..60 {
        field(&mut session, &mut Sink::default());
    }
    let start = session.cut();
    let mut audio = Sink::default();
    let mut pixels = 0;
    println!("READY {}", std::process::id());
    handshake();
    let timer = Instant::now();
    for _ in 0..fields {
        pixels += field(&mut session, &mut audio);
    }
    let wall = timer.elapsed().as_secs_f64();
    println!("DONE");
    handshake();
    assert!(pixels > 0 && audio.frames > 0);
    let payload_identity = if matches!(row, "mode1" | "mode1-active") {
        let root = std::path::PathBuf::from(env::var_os("TOP_MCD_FIXTURE_DIR").unwrap());
        super::sha(&fs::read(root.join(mode1_cart(row))).unwrap())
    } else {
        include_str!("../../../testroms/shared-bench.sha1")
            .lines()
            .find(|line| line.ends_with(row))
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .to_string()
    };
    let report = json!({"row":row,"payload_sha1":payload_identity,"mounted_media":media,
        "profile":if matches!(row, "mode1" | "mode1-active") {top_core::MSU_MD_NONSTRICT_PROFILE} else {"native/default"},"fields":fields,"warmup_fields":60,"start":start.edge,"end":session.cut().edge,
        "ticks":session.cut().edge-start.edge,"pcm_frames":audio.frames,"pixels":pixels,"wall":wall,
        "final_hash":format!("{:016x}",session.state_hash().unwrap()),"native_digests":format!("{:?}",session.digests())});
    fs::write(
        env::var_os("TOP_X32_REPORT").unwrap(),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
}
/// Retail data stays outside the tree, addressed only by decoded identity.
fn sonic2(fields: u32) {
    const SHA1: &str = "14dd06fc3aa19a59a818ea1f6de150c9061b14d4";
    let root = std::path::PathBuf::from(env::var_os("TOP_X32_CORPUS").expect("TOP_X32_CORPUS"));
    let rom = fs::read(root.join(SHA1)).unwrap();
    assert_eq!(super::sha(&rom), SHA1, "wrong decoded Sonic 2 identity");
    let mut session = NativeSession::new(
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            Format::Raw,
            Box::new([]),
            &[],
            MdOptions::default(),
            NonZeroU64::MIN,
        )
        .unwrap(),
    );
    let exact = env::var_os("TOP_X32_EXACT").is_some();
    let seed = env::var("TOP_MD_SEEDED")
        .ok()
        .map(|s| s.parse::<u64>().expect("numeric seed"));
    session.benchmark_execution(exact, seed);
    for _ in 0..720 {
        field(&mut session, &mut Sink::default());
    }
    let counted = env::var_os("TOP_X32_COUNTERS").is_some();
    #[cfg(feature = "x32-counted")]
    if counted {
        session.benchmark_census();
    }
    #[cfg(not(feature = "x32-counted"))]
    assert!(!counted, "build x32-counted for the census");
    let validate = env::var_os("TOP_X32_VALIDATE").is_some();
    session.benchmark_execution(exact, seed);
    let start = session.cut();
    let mut audio = Sink {
        hash: validate.then(sha1::Sha1::new),
        ..Sink::default()
    };
    let mut hashes = Vec::new();
    let mut pixels = 0;
    println!("READY {}", std::process::id());
    handshake();
    let timer = Instant::now();
    for _ in 0..fields {
        pixels += field(&mut session, &mut audio);
        if validate {
            hashes.push(format!(
                "{:016x}/{:?}",
                session.state_hash().unwrap(),
                session.digests()
            ));
        }
    }
    let wall = timer.elapsed().as_secs_f64();
    println!("DONE");
    handshake();
    #[cfg(feature = "x32-counted")]
    let counts = session.benchmark_counters().map(|c| json!(c.counts));
    #[cfg(feature = "x32-counted")]
    let records = session.benchmark_counters().map(|c| {
        c.md_census.iter().map(|(&(kind, slot, owner, class, phase), &count)|
        json!({"kind":kind,"slot":slot,"owner":owner,"class":class,"phase":phase,"count":count})
    ).collect::<Vec<_>>()
    });
    #[cfg(not(feature = "x32-counted"))]
    let records: Option<serde_json::Value> = None;
    #[cfg(not(feature = "x32-counted"))]
    let counts: Option<serde_json::Value> = None;
    let report = json!({"row":"sonic2","payload_sha1":SHA1,"exact":exact,"seed":seed,"seeded_cuts":session.benchmark_cuts(),"fields":fields,"warmup_fields":720,
        "start":start.edge,"end":session.cut().edge,"ticks":session.cut().edge-start.edge,
        "pcm_frames":audio.frames,"pixels":pixels,"wall":wall,"counted":counted,
        "final_hash":format!("{:016x}",session.state_hash().unwrap()),
        "native_digests":format!("{:?}",session.digests()),"field_hashes":hashes,
        "pcm_sha1":audio.hash.map(|h|format!("{:x}",h.finalize())),"counts":counts,"record_census":records});
    fs::write(
        env::var_os("TOP_X32_REPORT").unwrap(),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
}

pub fn run(row: &str, fields: u32) {
    match row {
        "sonic2" => sonic2(fields),
        "md" => hold(md(), row, fields, &json!(null)),
        "pbc" => hold(pbc(), row, fields, &json!(null)),
        "mode1" | "mode1-active" => {
            let session = mode1(row);
            let mounted = session.mounted_media();
            let media = json!({"disc_canon_v1":mounted.fingerprint,"sector_digest":mounted.media_digest,
                "bios_sha256":mounted.bios.sha256,"bios_provenance":"authored candidate stand-in","profile":mounted.profile});
            hold(session, row, fields, &media);
        }
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md_global_exact_and_seeded_native_parts_match() {
        let (mut plain, mut partitioned, mut exact) = (md(), md(), md());
        partitioned.benchmark_execution(false, Some(1967));
        exact.benchmark_execution(true, Some(1967));
        let (mut a, mut b, mut c) = (Sink::default(), Sink::default(), Sink::default());
        for _ in 0..2 {
            assert_eq!(field(&mut plain, &mut a), field(&mut partitioned, &mut b));
            field(&mut exact, &mut c);
            assert_eq!(plain.state_hash().unwrap(), exact.state_hash().unwrap());
            assert_eq!(
                partitioned.state_hash().unwrap(),
                exact.state_hash().unwrap()
            );
            assert_eq!(plain.digests(), exact.digests());
            assert_eq!(partitioned.digests(), exact.digests());
            assert_eq!(plain.surface_digest(), exact.surface_digest());
            assert_eq!((a.frames, b.frames), (c.frames, c.frames));
        }
        assert_eq!(partitioned.benchmark_cuts(), exact.benchmark_cuts());
        assert_eq!(exact.benchmark_cuts().len(), 6);
    }

    #[test]
    #[cfg(feature = "x32-counted")]
    fn md_census_preserves_retained_fields_and_partitions_requests() {
        let (mut plain, mut counted) = (md(), md());
        counted.benchmark_census();
        let (mut a, mut b) = (Sink::default(), Sink::default());
        for _ in 0..4 {
            assert_eq!(field(&mut plain, &mut a), field(&mut counted, &mut b));
            assert_eq!(plain.cut(), counted.cut());
            assert_eq!(plain.state_hash().unwrap(), counted.state_hash().unwrap());
            assert_eq!(plain.digests(), counted.digests());
            assert_eq!(plain.surface_digest(), counted.surface_digest());
            assert_eq!(a.frames, b.frames);
        }
        let totals = counted.benchmark_counters().unwrap();
        let count = |key| totals.counts.get(key).copied().unwrap_or(0);
        let requests: u64 = totals
            .counts
            .iter()
            .filter(|(k, _)| k.starts_with("md.p1.request."))
            .map(|(_, v)| v)
            .sum();
        assert!(requests > 0);
        assert_eq!(
            requests,
            count("md.p1.cpu_requests") + count("md.p1.device_requests")
        );
        assert!(count("md.p1.local_requests") <= count("md.p1.cpu_requests"));
        assert!(count("md.p1.cpu_entries") > 0);
        assert!(count("md.p1.change_passes") > 0);
        // This fixture leaves the Z80 in reset and must never admit a slice.
        assert_eq!(count("md.p1.closed_entries"), 0);
        assert!(count("md.p1.excluded.mode") > 0);
    }

    #[test]
    #[ignore = "requires testroms/mcd/build.sh in TOP_MCD_FIXTURE_DIR"]
    fn mode1_imported_disc_delivers_a_native_field() {
        let mut session = mode1("mode1");
        let mut audio = Sink::default();
        assert_eq!(
            session.mounted_media().profile,
            Some(top_core::MSU_MD_NONSTRICT_PROFILE)
        );
        assert!(field(&mut session, &mut audio) > 0);
        assert!(audio.frames > 0);
    }
}
