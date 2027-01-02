// SPDX-License-Identifier: MPL-2.0
//! Native 32X benchmark. stdout is exclusively the md-profile READY/DONE protocol.
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::{collections::BTreeMap, env, fs, hint::black_box, io, num::NonZeroU64, time::Instant};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, RunControl,
    RunOutcome, VideoOut,
};
use top_session::{MdSettings, NativeSession, S32xFirmware};

#[path = "../../../testroms/x32/bench.rs"]
mod fixture;

mod shared;

const PEER: bool = cfg!(feature = "x32-peer");
type Session = NativeSession<top_core::S32xProfile<false, true, PEER>>;
const CONTROL: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}
fn verified(path: &std::path::Path, hash: &str) -> Vec<u8> {
    let bytes = fs::read(path).expect("private corpus file unavailable");
    assert_eq!(sha(&bytes), hash, "wrong decoded corpus identity");
    bytes
}
/// Edges of a recorded pad movie: one `FIELD MASK` pair per line.
fn movie() -> Option<BTreeMap<u32, u16>> {
    let text = fs::read_to_string(env::var_os("TOP_X32_MOVIE")?).expect("movie unavailable");
    Some(
        text.lines()
            .map(|line| {
                let (field, mask) = line.split_once(' ').expect("FIELD MASK");
                (field.parse().unwrap(), mask.trim().parse().unwrap())
            })
            .collect(),
    )
}

// Each loop fits in one fetch line. The ALU control and the exit loop differ
// only at the two MOVs. The latter leave the run for a store and a load in
// the delay slot, both to cache-through SDRAM.
fn quiet_loop(row: &str) -> Option<[u16; 8]> {
    match row {
        "quiet-mul" => Some([
            0x234f, // MULS.W R4,R3
            0x051a, // STS MACL,R5
            0x7301, // ADD #1,R3
            0x345c, // ADD R5,R4
            0x234f, // MULS.W R4,R3
            0x7401, // ADD #1,R4
            0xaff8, // BRA loop
            0x051a, // STS MACL,R5 (slot)
        ]),
        "quiet-alu" | "quiet-exit" => {
            let exit = row == "quiet-exit";
            Some([
                0x7301,                             // ADD #1,R3
                0x343c,                             // ADD R3,R4
                0x7501,                             // ADD #1,R5
                if exit { 0x2242 } else { 0x6643 }, // MOV.L R4,@R2 or MOV R4,R6
                0x245a,                             // XOR R5,R4
                0x7301,                             // ADD #1,R3
                0xaff8,                             // BRA loop
                if exit { 0x6622 } else { 0x6643 }, // MOV.L @R2,R6 or MOV R4,R6 (slot)
            ])
        }
        _ => None,
    }
}

fn load(row: &str) -> (Session, Value) {
    let corpus_hash = env::var("TOP_X32_CART").unwrap_or_default();
    let (cart, firmware) = if row == "synthetic" {
        (fixture::cartridge(), fixture::firmware())
    } else if let Some(body) = quiet_loop(row) {
        (fixture::cartridge(), fixture::quiet_firmware(body))
    } else {
        let hash = match row {
            "after-burner" => "9cf575feb036e2f26e78350154d5eb2fd3825325",
            "virtua-racing" => "18dfdeb50780c2623e60a6587d7ed701a1cf81f1",
            "doom" => "b68e9c7af81853b8f05b8696033dfe4c80327e38",
            "star-wars" => "f4ffaaf1d8330ea971643021be3f3203e1ea065d",
            "chaotix" => "0c2fff7bc79ed26507c08ac47464c3af19f7ced7",
            "brutal" => "40aa2c787f37772cdbd7280b8be06b15421fabae",
            "corpus" => corpus_hash.as_str(),
            _ => panic!("unknown 32X row"),
        };
        let root = std::path::PathBuf::from(
            env::var_os("TOP_X32_CORPUS").expect("corpus row unavailable: TOP_X32_CORPUS"),
        );
        let firmware = S32xFirmware {
            overlay: verified(
                &root.join("dbebd76a448447cb6e524ac3cb0fd19fc065d944"),
                "dbebd76a448447cb6e524ac3cb0fd19fc065d944",
            )
            .into_boxed_slice()
            .try_into()
            .unwrap(),
            master: verified(
                &root.join("1e5b0b2441a4979b6966d942b20cc76c413b8c5e"),
                "1e5b0b2441a4979b6966d942b20cc76c413b8c5e",
            )
            .into_boxed_slice()
            .try_into()
            .unwrap(),
            slave: verified(
                &root.join("4103668c1bbd66c5e24558e73d4f3f92061a109a"),
                "4103668c1bbd66c5e24558e73d4f3f92061a109a",
            )
            .into_boxed_slice()
            .try_into()
            .unwrap(),
        };
        (verified(&root.join(hash), hash), firmware)
    };
    let identities = json!({"cart":sha(&cart),"overlay":sha(&firmware.overlay[..]),
        "master":sha(&firmware.master[..]),"slave":sha(&firmware.slave[..])});
    if row == "synthetic" {
        let manifest = include_str!("../../../testroms/x32/bench.sha1");
        for (name, hash) in identities.as_object().unwrap() {
            assert!(
                manifest
                    .lines()
                    .any(|line| line == format!("{}  {name}", hash.as_str().unwrap())),
                "synthetic payload pin mismatch: {name}"
            );
        }
    }
    let mut settings = MdSettings::default();
    if env::var_os("TOP_X32_FAST_ROM").is_some() {
        settings.add_s32x_hacks();
        settings
            .select(top_host_api::X32_FAST_CARTRIDGE_ROM_KEY, "on")
            .unwrap();
    }
    if env::var_os("TOP_X32_PAD6").is_some() {
        settings.select("md_pad_1", "6").unwrap();
    }
    let mut session = settings
        .load_s32x_profile::<PEER>(
            &cart,
            top_core::cartridge::Format::Raw,
            Box::new([]),
            firmware,
            NonZeroU64::MIN,
            None,
        )
        .expect("native S32x load");
    if !PEER && env::var_os("TOP_X32_INTERPRET").is_none() {
        session.set_sh2_engines(top_runtime::launch::sh2::engines());
    }
    (session, identities)
}

#[derive(Default)]
struct Sink {
    frames: u64,
    hash: Option<Sha1>,
}
impl AudioSink for Sink {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.frames += batch.frames.len() as u64;
        black_box(batch.frames);
        if let Some(hash) = &mut self.hash {
            for frame in batch.frames {
                for channel in frame {
                    hash.update(channel.to_le_bytes());
                }
            }
        }
    }
}
impl EffectSink for Sink {
    fn stage(&mut self, _: Effect) {}
}
fn field(s: &mut Session, audio: &mut Sink) -> u64 {
    field_control(s, audio, CONTROL, true)
}
fn field_control(
    s: &mut Session,
    audio: &mut Sink,
    control: RunControl,
    require_complete: bool,
) -> u64 {
    let mut effects = Sink::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio,
        effects: &mut effects,
    };
    assert_eq!(
        s.run_frame(control, &mut out),
        RunOutcome::FrameDone,
        "stopped or partial native field"
    );
    let VideoOut::Software(frame) = out.video else {
        panic!("missing native picture")
    };
    black_box(frame.pixels);
    assert!(
        !require_complete || frame.field.is_some_and(|info| info.complete),
        "partial native field metadata"
    );
    u64::from(frame.width) * u64::from(frame.height)
}
fn native_media(s: &mut Session) -> String {
    let mut raw = Sha1::new();
    let field = s
        .layers()
        .expect("dual native tap")
        .field()
        .expect("complete dual native field");
    assert!(field.lines.iter().any(
        |line| line.source == top_host_api::SourceId(top_core::av::SourceId::MegaDrive as u32)
    ));
    assert!(field.lines.iter().any(
        |line| line.source != top_host_api::SourceId(top_core::av::SourceId::MegaDrive as u32)
    ));
    raw.update(format!(
        "{:?}/{:?}/{:?}/{:?}",
        field.info, field.lines, field.spans, field.select
    ));
    for code in field.codes {
        raw.update(code.0.to_le_bytes());
    }
    format!(
        "{:x}/{:?}/{:?}",
        raw.finalize(),
        s.digests(),
        s.surface_digest()
    )
}

fn input(s: &mut Session, row: &str, movie: Option<&BTreeMap<u32, u16>>, index: u32) {
    if let Some(movie) = movie {
        if let Some(&buttons) = movie.get(&index) {
            s.sample_pad(0, buttons).unwrap();
        }
        return;
    }
    if matches!(row, "brutal" | "virtua-racing" | "corpus") {
        return;
    }
    let buttons = match index {
        600 => Some(8),
        602 | 662 | 692 => Some(0),
        660 | 690 => Some(2),
        _ => None,
    };
    if let Some(buttons) = buttons {
        s.sample_pad(0, buttons).unwrap();
    }
}
fn handshake() {
    let mut line = String::new();
    assert_ne!(io::stdin().read_line(&mut line).unwrap(), 0, "protocol EOF");
}

fn checkpoint(s: &mut Session) {
    if let Some(capture) = s.capture_rewind().unwrap() {
        if let Some(result) = capture.compress() {
            assert!(s.accept_rewind(result));
        }
    }
}
fn restore(s: &mut Session, depth: u32) -> Value {
    assert!(s.configure_rewind(64 * 1024 * 1024, 16));
    checkpoint(s);
    let slot = s.save_slot("benchmark-private-anchor").unwrap();
    let anchor = s.state_hash().unwrap();
    for _ in 0..depth {
        field(s, &mut Sink::default());
        checkpoint(s);
    }
    let start = Instant::now();
    s.rewind(depth as usize).unwrap();
    let rewind_ns = start.elapsed().as_nanos();
    assert_eq!(s.state_hash().unwrap(), anchor);
    let start = Instant::now();
    field(s, &mut Sink::default());
    let rewind_first_ns = start.elapsed().as_nanos();
    let expected = s.state_hash().unwrap();
    // A private prediction/reload scenario: S32x has no shipping run-ahead.
    // Measure its prerequisite without claiming that product feature exists.
    let start = Instant::now();
    for _ in 0..depth {
        field_control(
            s,
            &mut Sink::default(),
            RunControl {
                phase: ExecutionPhase::Speculative,
                ..CONTROL
            },
            true,
        );
    }
    let speculative_ns = start.elapsed().as_nanos();
    let start = Instant::now();
    s.load_slot(&slot).unwrap();
    let load_ns = start.elapsed().as_nanos();
    assert_eq!(s.state_hash().unwrap(), anchor);
    let start = Instant::now();
    field(s, &mut Sink::default());
    let first_ns = start.elapsed().as_nanos();
    assert_eq!(s.state_hash().unwrap(), expected);
    json!({"depth":depth,"rewind_restore_ns":rewind_ns,"rewind_first_field_ns":rewind_first_ns,
        "speculative_reload_ns":load_ns,"speculative_first_field_ns":first_ns,"speculative_fields_ns":speculative_ns,
        "speculative_amortized_total_ns_per_field":speculative_ns+load_ns,
        "cold_descriptor_rebuild_ns":null,"descriptor_status":"no descriptors before PR 9; existing revalidation/rebuild included in restore",
        "shipping_run_ahead":"unavailable for S32x",
        "frequency_fields":1,"rewind_amortized_restore_ns_per_field":rewind_ns,
        "speculative_amortized_restore_ns_per_field":load_ns})
}

// The cooperative profile has no debugger. Report unavailable timings as
// null without hiding a failed attach on sessions that advertise a probe.
fn debugger_timings(session: &mut Session) -> (Option<u128>, Option<u128>) {
    if !session.caps().probe {
        return (None, None);
    }
    let timer = Instant::now();
    let rule = top_host_api::Probe::set_rule(
        session,
        top_host_api::Rule {
            source: top_session::SH_MASTER,
            selector: top_host_api::RuleSelector::Instruction { pc: 0xffff_fffe },
        },
    )
    .unwrap();
    let attach_ns = timer.elapsed().as_nanos();
    let timer = Instant::now();
    top_host_api::Probe::clear_rule(session, rule).unwrap();
    (Some(attach_ns), Some(timer.elapsed().as_nanos()))
}

#[allow(clippy::too_many_lines)] // Keep the READY/DONE boundary visible in one function.
fn run() {
    let args: Vec<_> = env::args().collect();
    assert!(
        args.len() == 4 && args[1] == "hold",
        "usage: x32-bench hold synthetic|quiet-mul|quiet-alu|quiet-exit|after-burner|virtua-racing|chaotix|brutal|mode1|mode1-active FIELDS"
    );
    let fields: u32 = args[3].parse().unwrap();
    assert!(fields > 0);
    let row = &args[2];
    if matches!(
        row.as_str(),
        "md" | "pbc" | "mode1" | "mode1-active" | "sonic2"
    ) {
        return shared::run(row, fields);
    }
    let validate = env::var_os("TOP_X32_VALIDATE").is_some();
    let counted = env::var_os("TOP_X32_COUNTERS").is_some();
    let digest = env::var_os("TOP_X32_NO_DIGEST").is_none();
    let exact = env::var_os("TOP_X32_EXACT").is_some();
    let movie = movie();
    let cold = Instant::now();
    let (mut session, identities) = load(row);
    let cold_ns = cold.elapsed().as_nanos();
    let warmup: u32 = env::var("TOP_X32_WARMUP")
        .map_or(if row == "synthetic" { 60 } else { 720 }, |v| {
            v.parse().unwrap()
        });
    session.benchmark_configure(false, true, exact);
    for i in 0..warmup {
        input(&mut session, row, movie.as_ref(), i);
        // VR switches display geometry during startup. The measured
        // window still requires complete native fields.
        field_control(
            &mut session,
            &mut Sink::default(),
            CONTROL,
            !matches!(row.as_str(), "virtua-racing" | "corpus"),
        );
    }
    session.benchmark_configure(counted, digest, exact);
    if validate {
        session.set_video_view(top_session::S32xView::SideBySideComposite);
    }
    let anchor = session.save_slot("benchmark-private-anchor").unwrap();
    let start = session.cut().edge;
    let retired = session.benchmark_retirements();
    let mut audio = Sink {
        hash: validate.then(Sha1::new),
        ..Sink::default()
    };
    let mut pixels = 0;
    let mut hashes = Vec::new();
    let mut media = Vec::new();
    let mut per_field = env::var_os("TOP_X32_PER_FIELD").map(|_| {
        let mut instructions = perf_event::Builder::new().observe_self().build().unwrap();
        instructions.enable().unwrap();
        (instructions, Vec::new())
    });
    {
        thread_local! {
            static COUNTER: std::cell::RefCell<perf_event::Counter> = {
                let mut counter = perf_event::Builder::new().observe_self().build().unwrap();
                counter.enable().unwrap();
                std::cell::RefCell::new(counter)
            };
        }
        let _ = top_core::sh2_counts::CLOCK
            .set(|| COUNTER.with(|counter| counter.borrow_mut().read().unwrap()));
    }
    println!("READY {}", std::process::id());
    handshake();
    let timer = Instant::now();
    for i in 0..fields {
        input(&mut session, row, movie.as_ref(), warmup + i);
        let before = per_field
            .as_mut()
            .map(|(counter, _)| (counter.read().unwrap(), session.benchmark_retirements()));
        let wall = Instant::now();
        pixels += field_control(&mut session, &mut audio, CONTROL, row != "corpus");
        let wall = u64::try_from(wall.elapsed().as_nanos()).unwrap();
        if let Some((counter, rows)) = &mut per_field {
            let (count, [master, slave]) = before.unwrap();
            let count = counter.read().unwrap() - count;
            let after = session.benchmark_retirements();
            rows.push([count, after[0] - master, after[1] - slave, wall]);
            top_core::sh2_counts::print(i.into());
        }
        if validate {
            hashes.push(format!("{:016x}", session.state_hash().unwrap()));
            media.push(native_media(&mut session));
        }
    }
    let wall = timer.elapsed().as_secs_f64();
    println!("DONE");
    handshake();
    let work = session.benchmark_retirements();
    let retirements = [work[0] - retired[0], work[1] - retired[1]];
    assert!(
        retirements.iter().all(|n| *n > 0),
        "boot failure: no work on one SH CPU: {retirements:?}, totals {work:?}"
    );
    assert!(pixels > 0 && audio.frames > 0, "missing native A/V");
    #[cfg(feature = "x32-counted")]
    let peer = session.benchmark_counters().map(|c| {
        let count = |key| c.counts.get(key).copied().unwrap_or(0);
        let (holds, ties) = c.cell.external_contention(start, session.cut().edge);
        json!({
            "checks": count("peer.checks"), "switches": count("peer.switches"),
            "sdram_direct": count("peer.sdram.direct"), "sdram_fills": count("peer.sdram.fills"),
            "sdram_abandoned": count("peer.sdram.abandoned"),
            "sdram_fill_beats": count("peer.sdram.fill_beats"), "forced_short": {
                "grid": count("peer.short.grid"), "milestone": count("peer.short.milestone"),
                "outward": count("peer.short.outward")},
            "ends": {"countdown": count("peer.end.countdown"), "catch_up": count("peer.end.catch_up"), "grid": count("peer.end.grid"),
                "milestone": count("peer.end.milestone"), "outward": count("peer.end.outward"),
                "blocked": count("peer.end.blocked"), "dormant": count("peer.end.dormant"),
                "other_bound": count("peer.end.other_bound")},
            "external_held_posts": holds, "external_tied_pairs": ties,
            "retired": [count("master.retired"), count("slave.retired")],
        })
    });
    #[cfg(feature = "x32-counted")]
    let counts=session.benchmark_counters().map(|c|json!({"peer":peer,"lead_census":{"rule":"B/3 prediction over serial B/3 timing","packed":c.lead.predictions().map(|p| json!({"slices":p.slices,"retired_low":p.retired_low,"retired_high":p.retired_high,"ticks":p.ticks,"receipt_turns":p.receipt_turns,"grant_receipts":p.grant_receipts,"direct_posts":p.direct_posts,"resumed_calls":p.resumed_calls,"straddles":p.straddles,"stops":p.stops})),"starts":c.lead.starts,"total_retired":c.lead.total_retired,"eligible_retired":c.lead.eligible_retired,"declines":c.lead.declines,"bounds":c.lead.bounds,"target_posts":c.lead.target_posts,"outward_posts":c.lead.outward_posts,"owned_video_posts":c.lead.owned_video_posts,"video_not_owner":c.lead.video_not_owner,"fm_writes_by_master":c.lead.fm_writes,"real_raster_rephases":c.lead.raster_rephases,"md_video_accesses":c.lead.md_video_accesses,"md_video_within_350_after_fm":c.lead.md_video_after_fm,"md_video_same_cell_after_fm":c.lead.md_video_same_cell_after_fm},"cell_census": c.cell.counts(start, session.cut().edge).iter().map(|((side,class),n)| json!({"side":side,"class":class,"posts":n.posts,"uncontended":n.uncontended,"tied":n.tied,"incomplete":n.incomplete})).collect::<Vec<_>>(),"counts":c.counts,"entry_pcs":c.entry_pcs,"silent_sequences":c.silent_sequences,"certificate_stop_causes": top_core::structural::CERTIFICATE_STOP_CAUSES,
        "boundary":c.boundary.iter().map(|((event,origin,target),units)| json!({"event":format!("{event:?}"),"origin":origin,"target":target,"units":units})).collect::<Vec<_>>(),
        "candidate_boundary_gaps":c.boundary_gaps,"grant_targets":c.grant_targets,
        "queries":c.queries.iter().map(|(k,q)|(if k.1==u8::MAX {k.0.to_string()} else {format!("{}.{}",k.0,k.1)},json!({"calls":q.calls,"changes":q.changes,"last":q.last_value()}))).collect::<serde_json::Map<_,_>>(),
        "windows":c.windows.iter().map(|(k,w)|(k.to_string(),json!({"calls":w.calls,"empty":w.empty,"offered":w.offered,"returned":w.returned}))).collect::<serde_json::Map<_,_>>()}));
    #[cfg(not(feature = "x32-counted"))]
    let counts: Option<Value> = None;
    #[cfg(feature = "x32-counted")]
    if PEER && let Some(c) = session.benchmark_counters() {
        assert_eq!(
            c.counts.get("master.retired").copied().unwrap_or(0),
            retirements[0]
        );
        assert_eq!(
            c.counts.get("slave.retired").copied().unwrap_or(0),
            retirements[1]
        );
    }
    let (attach_ns, detach_ns) = debugger_timings(&mut session);
    let mut report = json!({"row":row,"identities_sha1":identities,"profile":if PEER {"S32xPeer/unwired/default-board/default-hacks/empty-tmss/instance-1"} else {"S32x/unwired/default-board/default-hacks/empty-tmss/instance-1"},
        "input_movie": if matches!(row.as_str(), "brutal" | "virtua-racing") {"empty (attract)"} else {"Start 600/602; A 660/662,690/692"},
        "warmup_fields":warmup,"fields":fields,"start":start,"end":session.cut().edge,
        "ticks":session.cut().edge-start,"pcm_frames":audio.frames,"pixels":pixels,"retirements":retirements,
        "wall":wall,"fields_per_second":f64::from(fields)/wall,"cold_setup_ns":cold_ns,
        "debugger_attach_ns":attach_ns,"debugger_detach_ns":detach_ns,
        "digest":digest,"per_field":per_field.map(|(_, rows)| rows),"counted":counted,"exact":exact,"field_hashes":hashes,"native_media":media,
        "pcm_sha1":audio.hash.map(|h|format!("{:x}",h.finalize())),"final_hash":format!("{:016x}",session.state_hash().unwrap()),"structural":counts});
    if env::var_os("TOP_X32_PROFILE").is_some() {
        session.load_slot(&anchor).unwrap();
        let ((), measurement) = top_runtime::performance::measure(
            true,
            top_runtime::performance::Stage::Presentation,
            |hooks| {
                session.benchmark_profile(Some(hooks.with_inclusive_regions()));
                for i in 0..fields {
                    input(&mut session, row, movie.as_ref(), warmup + i);
                    field(&mut session, &mut Sink::default());
                }
                session.benchmark_profile(None);
            },
        );
        report["profile"] = json!({
            "buckets":top_runtime::performance::Stage::ALL.iter().enumerate().map(|(i,stage)|
                (stage.label().to_string(),json!({"instructions":measurement.instructions.map(|n|n[i]),"wall_ns":measurement.wall[i].as_nanos(),"work":measurement.work[i]}))).collect::<serde_json::Map<_,_>>(),
            "reconciliation":"disjoint measured buckets; MD window tail and materialization include their nested device work; Presentation includes X execution, outer scheduling and native output as unassigned; empty bracket overhead is retained",
            "hash":format!("{:016x}",session.state_hash().unwrap())});
        assert_eq!(report["profile"]["hash"], report["final_hash"]);
    }
    if env::var_os("TOP_X32_RESTORE").is_some() {
        let mut trials = Vec::new();
        for depth in [1, 2, 8] {
            for _ in 0..9 {
                session.load_slot(&anchor).unwrap();
                field(&mut session, &mut Sink::default());
                trials.push(restore(&mut session, depth));
            }
        }
        report["restore"] = json!(trials);
    }
    fs::write(
        env::var_os("TOP_X32_REPORT").expect("TOP_X32_REPORT output path"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
}
#[path = "x32/scene.rs"]
mod scene;
fn main() {
    if env::args().nth(1).is_some_and(|s| s == "scene") {
        scene::run();
        return;
    }
    run();
}

#[test]
fn debugger_timings_follow_the_session_capability() {
    let (mut session, _) = load("synthetic");
    let probe = session.caps().probe;
    let (attach, detach) = debugger_timings(&mut session);
    assert_eq!(attach.is_some(), probe);
    assert_eq!(detach.is_some(), probe);
}

#[cfg(all(test, feature = "x32-counted"))]
mod tests {
    use super::*;
    #[test]
    fn zero_work_windows_describe_the_current_return() {
        use top_core::structural::{Record, Totals};
        let mut totals = Totals::default();
        for retired in [0, 7] {
            totals.record(Record::CpuTurn {
                slot: 0,
                pc: 0,
                retired,
                eligible: true,
            });
            totals.record(Record::Window("master.turn", 1, 1));
            totals.record(Record::Count("master.retired", retired));
        }
        assert_eq!(totals.windows["master.turn"].empty, 1);
    }

    #[test]
    fn rewind_and_speculative_reload_restore_the_anchor() {
        let (mut session, _) = load("synthetic");
        field(&mut session, &mut Sink::default());
        let result = restore(&mut session, 1);
        assert_eq!(result["depth"], 1);
        assert_eq!(result["shipping_run_ahead"], "unavailable for S32x");
    }

    #[test]
    fn native_counter_and_exact_replays_match() {
        let (mut plain, _) = load("synthetic");
        let (mut counted, _) = load("synthetic");
        let (mut exact, _) = load("synthetic");
        exact.benchmark_configure(false, true, true);
        exact.set_video_view(top_session::S32xView::SideBySideComposite);
        counted.benchmark_configure(true, true, false);
        plain.set_video_view(top_session::S32xView::SideBySideComposite);
        counted.set_video_view(top_session::S32xView::SideBySideComposite);
        for _ in 0..2 {
            let mut a = Sink {
                hash: Some(Sha1::new()),
                ..Sink::default()
            };
            let mut b = Sink {
                hash: Some(Sha1::new()),
                ..Sink::default()
            };
            assert_eq!(field(&mut plain, &mut a), field(&mut counted, &mut b));
            let mut c = Sink {
                hash: Some(Sha1::new()),
                ..Sink::default()
            };
            field(&mut exact, &mut c);
            if PEER {
                assert_eq!(plain.state_hash().unwrap(), exact.state_hash().unwrap());
                assert_eq!(native_media(&mut plain), native_media(&mut exact));
                assert_eq!(
                    a.hash.as_ref().unwrap().clone().finalize(),
                    c.hash.unwrap().finalize()
                );
            } else {
                assert_eq!(plain.cut(), exact.cut());
                assert_eq!(a.frames, c.frames);
                assert!(exact.benchmark_retirements().iter().all(|n| *n > 0));
            }
            assert_eq!(plain.state_hash().unwrap(), counted.state_hash().unwrap());
            assert_eq!(plain.digests(), counted.digests());
            assert_eq!(plain.surface_digest(), counted.surface_digest());
            assert_eq!(native_media(&mut plain), native_media(&mut counted));
            assert_eq!(a.hash.unwrap().finalize(), b.hash.unwrap().finalize());
        }
        let before = counted.benchmark_retirements();
        for _ in 0..2 {
            field(&mut counted, &mut Sink::default());
        }
        let after = counted.benchmark_retirements();
        assert!(
            after.iter().zip(before).all(|(a, b)| *a > b),
            "warmed fixture stopped: {before:?} -> {after:?}"
        );
        assert!(counted.benchmark_retirements().iter().all(|n| *n > 0));
        let counters = counted.benchmark_counters().unwrap();
        assert!(!counters.queries.is_empty());
        if !PEER {
            // The serial resolver and its grant counters only exist on the peer profile.
            assert!(
                !counters
                    .boundary
                    .keys()
                    .any(|(e, _, _)| *e == top_core::structural::BoundaryEvent::Resolver)
            );
            return;
        }
        for key in [
            "peer.checks",
            "peer.switches",
            "peer.sdram.direct",
            "peer.sdram.fills",
            "peer.end.outward",
            "peer.short.outward",
        ] {
            assert!(counters.counts[key] > 0, "{key}");
        }
        use top_core::structural::BoundaryEvent as E;
        let sum = |event| {
            counters
                .boundary
                .iter()
                .filter(|((kind, _, _), _)| *kind == event)
                .map(|(_, n)| *n)
                .sum::<u64>()
        };
        for (origin, retired) in ["master", "slave"].into_iter().zip(after) {
            assert_eq!(counters.boundary[&(E::Retirement, origin, "cpu")], retired);
            assert!(counters.boundary[&(E::Entry, origin, "cpu")] > 0);
        }
        assert_eq!(sum(E::Switch), counters.counts["peer.switches"]);
        assert_eq!(sum(E::OrdinaryExit), counters.counts["peer.end.outward"]);
        let md_cart_opens: u64 = ["md", "z80", "vdp-dma"]
            .into_iter()
            .filter_map(|origin| counters.boundary.get(&(E::OpenWait, origin, "cart")))
            .sum();
        assert_eq!(
            md_cart_opens,
            counters.counts.get("md.cart_posts").copied().unwrap_or(0)
        );
        assert_eq!(sum(E::ForcedFlush), 0);
        assert!(sum(E::Resolver) > 0 && sum(E::PrivateWords) > 0 && sum(E::RequestSite) > 0);
        if PEER {
            assert_eq!(sum(E::PeriodicCheck), counters.counts["peer.checks"]);
        }
        let ends: u64 = counters
            .counts
            .iter()
            .filter(|(k, _)| k.starts_with("peer.end."))
            .map(|(_, v)| v)
            .sum();
        if PEER {
            assert_eq!(
                counters.counts["peer.end.countdown"],
                counters.counts["peer.checks"]
            );
            assert!(ends >= counters.counts["peer.switches"]);
        } else {
            assert_eq!(ends, counters.counts["sh.calls"]);
            assert_eq!(counters.counts.get("peer.end.countdown"), None);
        }
        assert!(
            counters.counts["peer.sdram.fill_beats"] >= 4 * counters.counts["peer.sdram.fills"]
        );
    }
}
