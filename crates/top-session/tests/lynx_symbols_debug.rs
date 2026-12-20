// SPDX-License-Identifier: MPL-2.0
//! End-to-end Atari Lynx symbol import, listing annotation, expression symbol
//! resolution, source views, and `StepUnit::Source` stepping regression tests (`#434`).
//!
//! Uses an embedded synthetic `mailbox.s` BLL payload (`$0400`, writing
//! `54 4F 50 01 42` to `$0080..=$0084`) with matching `ld65 --dbgfile` v2
//! fixtures for both assembly line-by-line and multi-instruction C source stepping.

use core::num::NonZeroU64;

use top_core::{
    cartridge::lynx::{ResolveOptions, resolve},
    lynx::LynxConfig,
};
use top_host_api::{
    CoreSession, DebugError, ExecutionPhase, FrameOutputs, PcmBatch, Probe, Rule, RuleSelector,
    RunControl, RunOutcome, SourceView, StepUnit, StopDetail, VideoOut, lynx as api,
};
use top_session::{IntegrityClaim, LynxCpuRule, LynxInitialSaves, LynxSession, SymbolCpu};

/// Exact assembled `PAYLOAD` bytes of `testroms/lynx/mailbox.s` at `$0400..$041D` (29 bytes).
const MAILBOX_PAYLOAD: [u8; 29] = [
    0x78, // $0400 (L40): sei
    0xd8, // $0401 (L41): cld
    0x64, 0x80, // $0402 (L42): stz mailbox
    0xa9, 0x4f, // $0404 (L43): lda #'O'
    0x85, 0x81, // $0406 (L44): sta mailbox+1
    0xa9, 0x50, // $0408 (L45): lda #'P'
    0x85, 0x82, // $040A (L46): sta mailbox+2
    0xa9, 0x01, // $040C (L47): lda #1
    0x85, 0x83, // $040E (L48): sta mailbox+3
    0x18, // $0410 (L49): clc
    0xa9, 0x17, // $0411 (L50): lda #$17
    0x69, 0x2b, // $0413 (L51): adc #$2B
    0x85, 0x84, // $0415 (L52): sta mailbox+4
    0xa9, 0x54, // $0417 (L53): lda #'T'
    0x85, 0x80, // $0419 (L54): sta mailbox
    0x80, 0xfe, // $041B (L55): @park: bra @park
];

const MAILBOX_ASM_DBG: &str = "\
version\tmajor=2,minor=0
file\tid=0,name=\"mailbox.s\",size=1609,mtime=0x66000000,mod=0
mod\tid=0,name=\"bll.obj\",file=0
seg\tid=0,name=\"BLLHDR\",start=0x000000,size=0x000A,addrsize=absolute,type=ro,oname=\"mailbox.o\",ooffs=0
seg\tid=1,name=\"PAYLOAD\",start=0x000400,size=0x001D,addrsize=absolute,type=ro,oname=\"mailbox.o\",ooffs=10
span\tid=0,seg=0,start=0,size=10
span\tid=1,seg=1,start=0,size=1
span\tid=2,seg=1,start=1,size=1
span\tid=3,seg=1,start=2,size=2
span\tid=4,seg=1,start=4,size=2
span\tid=5,seg=1,start=6,size=2
span\tid=6,seg=1,start=8,size=2
span\tid=7,seg=1,start=10,size=2
span\tid=8,seg=1,start=12,size=2
span\tid=9,seg=1,start=14,size=2
span\tid=10,seg=1,start=16,size=1
span\tid=11,seg=1,start=17,size=2
span\tid=12,seg=1,start=19,size=2
span\tid=13,seg=1,start=21,size=2
span\tid=14,seg=1,start=23,size=2
span\tid=15,seg=1,start=25,size=2
span\tid=16,seg=1,start=27,size=2
scope\tid=0,name=\"\",mod=0,size=29,span=1
line\tid=0,file=0,line=29,span=0
line\tid=1,file=0,line=40,span=1
line\tid=2,file=0,line=41,span=2
line\tid=3,file=0,line=42,span=3
line\tid=4,file=0,line=43,span=4
line\tid=5,file=0,line=44,span=5
line\tid=6,file=0,line=45,span=6
line\tid=7,file=0,line=46,span=7
line\tid=8,file=0,line=47,span=8
line\tid=9,file=0,line=48,span=9
line\tid=10,file=0,line=49,span=10
line\tid=11,file=0,line=50,span=11
line\tid=12,file=0,line=51,span=12
line\tid=13,file=0,line=52,span=13
line\tid=14,file=0,line=53,span=14
line\tid=15,file=0,line=54,span=15
line\tid=16,file=0,line=55,span=16
sym\tid=0,name=\"entry\",addrsize=absolute,scope=0,def=1,val=0x400,seg=1,type=lab
sym\tid=1,name=\"@park\",addrsize=absolute,scope=0,parent=0,def=16,val=0x41B,seg=1,type=lab
sym\tid=2,name=\"mailbox\",addrsize=zeropage,scope=0,def=1,val=0x80,type=equ
";

const MAILBOX_C_DBG: &str = "\
version\tmajor=2,minor=0
file\tid=0,name=\"mailbox.s\",size=1609,mtime=0x66000000,mod=0
file\tid=1,name=\"mailbox.c\",size=240,mtime=0x66000000,mod=0
mod\tid=0,name=\"mailbox.obj\",file=0
seg\tid=0,name=\"PAYLOAD\",start=0x000400,size=0x001D,addrsize=absolute,type=ro,oname=\"mailbox.o\",ooffs=10
span\tid=0,seg=0,start=0,size=4
span\tid=1,seg=0,start=4,size=8
span\tid=2,seg=0,start=12,size=11
span\tid=3,seg=0,start=23,size=4
span\tid=4,seg=0,start=27,size=2
line\tid=0,file=0,line=40,span=0
line\tid=1,file=0,line=43,span=1
line\tid=2,file=1,line=10,type=1,span=0
line\tid=3,file=1,line=11,type=1,span=1
line\tid=4,file=1,line=12,type=1,span=2
line\tid=5,file=1,line=13,type=1,span=3
line\tid=6,file=1,line=14,type=1,span=4
scope\tid=0,name=\"\",mod=0
sym\tid=0,name=\"_main\",addrsize=absolute,scope=0,def=0,val=0x400,seg=0,type=lab
sym\tid=1,name=\"mailbox\",addrsize=zeropage,scope=0,def=0,val=0x80,type=equ
csym\tid=0,name=\"main\",scope=0,sc=ext,sym=0
";

const MAILBOX_C_SOURCE: &str = "\
// 1
// 2
// 3
// 4
// 5
// 6
// 7
// 8
// 9
void main(void) {
    write_tag();
    write_sum();
    publish_marker();
    for (;;) {}
}
";

#[derive(Default)]
struct AudioCapture {
    first: Option<u64>,
    next: u64,
    count: u64,
}

impl top_host_api::AudioSink for AudioCapture {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if self.first.is_none() {
            self.first = Some(batch.first);
            self.next = batch.first;
        }
        assert_eq!(batch.first, self.next);
        let len = batch.frames.len() as u64;
        self.next += len;
        self.count += len;
    }
}

struct NoEffects;

impl top_host_api::EffectSink for NoEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

const CONTROL: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

fn mailbox_bll_session() -> LynxSession {
    let total_len = u16::try_from(10 + MAILBOX_PAYLOAD.len())
        .unwrap()
        .to_be_bytes();
    let mut bll = vec![
        0x80,
        0x08,
        0x04,
        0x00,
        total_len[0],
        total_len[1],
        b'B',
        b'S',
        b'9',
        b'3',
    ];
    bll.extend_from_slice(&MAILBOX_PAYLOAD);
    let cart = resolve(&bll, ResolveOptions::default()).unwrap();
    LynxSession::boot(
        &cart,
        LynxConfig::default(),
        None,
        LynxInitialSaves::default(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn run_once(session: &mut LynxSession, audio: &mut AudioCapture) -> RunOutcome {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio,
        effects: &mut NoEffects,
    };
    session.run_frame(CONTROL, &mut out)
}

fn run_until_stop(session: &mut LynxSession, audio: &mut AudioCapture) -> top_host_api::StopReason {
    for _ in 0..64 {
        if let RunOutcome::Stopped(stop) = run_once(session, audio) {
            return stop;
        }
    }
    panic!("expected debugger stop within 64 frames");
}

#[test]
fn mailbox_cc65_dbg_steps_by_assembly_source_line_and_matches_play_digests() {
    let mut session = mailbox_bll_session();
    let mut pcm_debug = AudioCapture::default();

    let warnings = session
        .add_cc65_dbg("mailbox.o.dbg", MAILBOX_ASM_DBG)
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    // Loading symbols alone must keep Play zero-cost without attaching the debugger.
    assert!(!session.debugger_attached());
    assert!(!session.debugger_armed());

    // Check location, listing annotation, symbol_at, space_symbol, and expressions.
    {
        let probe = session.probe().unwrap();
        assert_eq!(
            probe.location(api::CPU).unwrap().label,
            Some(("entry".into(), 0))
        );
        let rows = probe.listing(api::CPU, 0x0400, 16).unwrap();
        assert_eq!(rows[0].label, Some(("entry".into(), 0)));
        assert_eq!(rows[15].pc, 0x041b);
        assert_eq!(rows[15].label, Some(("entry:@park".into(), 0)));
        assert_eq!(rows[15].target, Some(("entry:@park".into(), 0)));
        assert_eq!(
            probe.symbol_at(api::CPU, 0x0404, None),
            Some(("entry".into(), 4))
        );
        assert_eq!(
            probe.space_symbol(api::DRAM, 0x0080),
            Some(("mailbox".into(), 0))
        );
        assert_eq!(
            probe.evaluate_expression(api::CPU, "entry").unwrap(),
            0x0400
        );
        assert_eq!(
            probe.evaluate_address(api::BUS, "entry:@park").unwrap(),
            0x041b
        );
    }

    // Step through every assembly source line from line 40 ($0400) to line 55 ($041B).
    let expected_pcs: &[u16] = &[
        0x0401, 0x0402, 0x0404, 0x0406, 0x0408, 0x040a, 0x040c, 0x040e, 0x0410, 0x0411, 0x0413,
        0x0415, 0x0417, 0x0419, 0x041b,
    ];
    let unit = StepUnit::Source { master: api::CPU };
    for &expected_pc in expected_pcs {
        let id = session.probe().unwrap().step(unit).unwrap();
        let stop = run_until_stop(&mut session, &mut pcm_debug);
        assert_eq!(stop.stops[0].rule_id, id);
        assert_eq!(stop.stops[0].detail, StopDetail::Step(unit));
        assert_eq!(
            stop.stops[0].location.as_ref().unwrap().pc,
            u32::from(expected_pc)
        );
    }

    // Mailbox RAM holds `TOP\x01\x42` once parked at `@park`.
    let mut ram = [0u8; 5];
    session
        .probe()
        .unwrap()
        .peek(api::DRAM, 0x0080, &mut ram)
        .unwrap();
    assert_eq!(ram, [b'T', b'O', b'P', 0x01, 0x42]);
    assert_eq!(
        session
            .evaluate_lynx_expression("peek8(mailbox) == $54 && peek8(mailbox + 4) == $42")
            .unwrap(),
        1
    );

    // Stepping on the single-line `@park: bra @park` loop terminates via StepLimit.
    let loop_step = session.probe().unwrap().step(unit).unwrap();
    let limit_stop = run_until_stop(&mut session, &mut pcm_debug);
    assert_eq!(limit_stop.stops[0].rule_id, loop_step);
    assert!(matches!(
        limit_stop.stops[0].detail,
        StopDetail::StepLimit {
            unit: StepUnit::Source { master },
            ..
        } if master == api::CPU
    ));

    // Stepping and detaching preserves canonical VID2/AUD1/state digests against Play.
    let mut straight = mailbox_bll_session();
    let mut debug = mailbox_bll_session();
    let (mut p_str, mut p_dbg) = (AudioCapture::default(), AudioCapture::default());
    debug
        .add_cc65_dbg("mailbox.o.dbg", MAILBOX_ASM_DBG)
        .unwrap();
    let _ = debug.probe().unwrap().step(unit).unwrap();
    let _ = run_until_stop(&mut debug, &mut p_dbg);
    debug.detach_debugger();
    assert_eq!(run_once(&mut debug, &mut p_dbg), RunOutcome::FrameDone);
    assert_eq!(run_once(&mut straight, &mut p_str), RunOutcome::FrameDone);
    assert_eq!(debug.cut(), straight.cut());
    assert_eq!(debug.digests(), straight.digests());
    assert_eq!(debug.state_hash().unwrap(), straight.state_hash().unwrap());
    assert_eq!(p_dbg.count, p_str.count);
}

#[test]
fn multi_instruction_c_source_lines_step_cleanly_and_support_source_view_and_breakpoints() {
    let mut session = mailbox_bll_session();
    let mut audio = AudioCapture::default();
    session
        .add_cc65_dbg("mailbox_c.dbg", MAILBOX_C_DBG)
        .unwrap();
    session.load_symbol_sources(|path, _, _| {
        if path == "mailbox.c" {
            Ok(MAILBOX_C_SOURCE.to_owned())
        } else {
            Err("not found".into())
        }
    });

    // Source view shows C source excerpt with interleaved 65SC02 disassembly.
    let Some(SourceView::Excerpt {
        file,
        current_line,
        lines,
        diagnostic,
    }) = session.probe().unwrap().source_view(api::CPU, None, true)
    else {
        panic!("expected C source excerpt");
    };
    assert_eq!(file, "mailbox.c");
    assert_eq!(current_line, 10);
    assert_eq!(diagnostic, None);
    let line10 = lines.iter().find(|row| row.line == 10).unwrap();
    assert!(line10.can_break);
    assert_eq!(line10.listing[0].pc, 0x0400);
    assert_eq!(line10.listing[0].label, Some(("_main".into(), 0)));

    // Step across multi-instruction C statements: L10 ($0400) -> L11 ($0404) -> L12 ($040C) -> L13 ($0417) -> L14 ($041B).
    let unit = StepUnit::Source { master: api::CPU };
    for (expected_pc, expected_line) in
        [(0x0404u32, 11u32), (0x040c, 12), (0x0417, 13), (0x041b, 14)]
    {
        let id = session.probe().unwrap().step(unit).unwrap();
        let stop = run_until_stop(&mut session, &mut audio);
        assert_eq!(stop.stops[0].rule_id, id);
        assert_eq!(stop.stops[0].detail, StopDetail::Step(unit));
        assert_eq!(stop.stops[0].location.as_ref().unwrap().pc, expected_pc);
        assert_eq!(
            session
                .symbols()
                .source_lines_for(SymbolCpu::M65sc02)
                .line_for(expected_pc),
            Some(("mailbox.c", expected_line))
        );
    }

    // SourceLine breakpoint binds to the recorded file and fires at the line's PC.
    let mut bp_session = mailbox_bll_session();
    let mut bp_audio = AudioCapture::default();
    bp_session
        .add_cc65_dbg("mailbox_c.dbg", MAILBOX_C_DBG)
        .unwrap();
    let rule_id = bp_session
        .probe()
        .unwrap()
        .set_rule(Rule {
            source: api::CPU,
            selector: RuleSelector::SourceLine {
                file: "mailbox.c".into(),
                line: 13,
                bound_line: None,
            },
        })
        .unwrap();
    let stop = run_until_stop(&mut bp_session, &mut bp_audio);
    assert_eq!(stop.stops[0].rule_id, rule_id);
    assert_eq!(stop.stops[0].location.as_ref().unwrap().pc, 0x0417);
}

#[test]
fn lyxass_and_newcc65_symbols_support_label_breakpoints_conditions_and_claim_gating() {
    let mut session = mailbox_bll_session();
    let mut audio = AudioCapture::default();
    session
        .add_lyxass_symbols("mailbox.equ", "mailbox equ $80\n$0400 entry\n")
        .unwrap();
    session
        .add_newcc65_map(
            "mailbox.map",
            "Segment list:\nPAYLOAD 000400 00041C 00001D 00001\nExports list by name:\npark 00041B RLA\n",
        )
        .unwrap();

    // Break at label imported from newcc65 map.
    let bp = session.probe().unwrap().break_at_label("park").unwrap();
    let stop = run_until_stop(&mut session, &mut audio);
    assert_eq!(stop.stops[0].rule_id, bp);
    assert_eq!(
        stop.stops[0].location.as_ref().unwrap().label,
        Some(("park".into(), 0))
    );
    session.probe().unwrap().clear_rule(bp).unwrap();

    // Conditional rule referencing lyxass equate symbol `mailbox`.
    let cond = session
        .set_lynx_cpu_rule(
            LynxCpuRule::exec(0x041b)
                .with_condition("peek8(mailbox + 4) == $42")
                .with_once(true),
        )
        .unwrap();
    let stop2 = run_until_stop(&mut session, &mut audio);
    assert_eq!(stop2.stops[0].rule_id, cond);

    // Opening debugger leaves active integrity claim cleanly before symbol stepping.
    let mut claimed = mailbox_bll_session();
    claimed
        .add_cc65_dbg("mailbox.o.dbg", MAILBOX_ASM_DBG)
        .unwrap();
    // Simulate a claim-protected session via open_debugger_leaving_claim flow.
    assert_eq!(
        claimed.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::Refused)
    );
    claimed.open_debugger_leaving_claim().unwrap();
    assert_eq!(claimed.active_integrity_claim(), None);
    assert!(
        claimed
            .probe()
            .unwrap()
            .step(StepUnit::Source { master: api::CPU })
            .is_ok()
    );
}
