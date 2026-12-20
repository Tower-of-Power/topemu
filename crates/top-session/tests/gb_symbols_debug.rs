// SPDX-License-Identifier: MPL-2.0
//! Game Boy debugger projections for hand-authored symbol and C source fixtures.

use core::num::NonZeroU64;

use top_core::gb::GbConfig;
use top_host_api::{DebugError, Probe, SourceView, StepUnit, StopDetail, Time};
use top_session::{GbSession, gb::GB_SM83};

const SOURCE: &str = "\
void draw(void) {
    tick();
    finish();
}
";

fn session() -> GbSession {
    // All-zero synthetic cartridge. The handover starts on a sequence of NOPs.
    let mut image = vec![0_u8; 0x8000];
    image[0x014d] = image[0x0134..0x014d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    let mut session = GbSession::boot(
        GbConfig::dmg_handover(),
        image.into_boxed_slice(),
        NonZeroU64::MIN,
    )
    .unwrap();
    session.attach_debugger().unwrap();
    session
}

#[test]
fn labels_use_the_active_bank_and_name_breakpoints_keep_their_bank() {
    let mut session = session();
    session
        .add_symbol_sidecar(
            "demo.sym",
            "\
00:0100 Draw
00:0101 Next
01:4000 Tile
02:4000 Tile
",
        )
        .unwrap();
    assert_eq!(
        Probe::location(&session, GB_SM83).unwrap().label,
        Some(("00:Draw".into(), 0))
    );
    assert_eq!(
        session.listing(GB_SM83, 0x4001, 1).unwrap()[0].label,
        Some(("01:Tile".into(), 1))
    );
    assert_eq!(
        session.symbol_at(GB_SM83, 0x4000, Some(2)),
        Some(("02:Tile".into(), 0))
    );
    assert_eq!(
        session.break_at_label("Tile"),
        Err(DebugError::InvalidTarget)
    );
    let id = session.break_at_label("00:Next").unwrap();
    let stop = session.debug_run_until(Time::gb(256)).unwrap().unwrap();
    assert_eq!(stop.stops[0].rule_id, id);
    assert_eq!(
        stop.stops[0].location.as_ref().unwrap().label,
        Some(("00:Next".into(), 0))
    );
}

#[test]
fn source_step_runs_through_the_same_line_and_an_unmapped_gap() {
    let mut session = session();
    session
        .add_symbol_sidecar(
            "demo.cdb",
            "M:demo\nL:C$demo.c$2$1$0:0100\nL:C$demo.c$3$1$0:0128",
        )
        .unwrap();
    assert!(
        session
            .load_symbol_sources(&mut |path: &str| {
                (path == "demo.c").then(|| SOURCE.to_owned())
            })
            .is_empty()
    );
    let Some(SourceView::Excerpt {
        current_line,
        lines,
        diagnostic,
        ..
    }) = session.source_view(GB_SM83, None, true)
    else {
        panic!("missing C source excerpt");
    };
    assert_eq!(current_line, 2);
    assert_eq!(lines[1].text, "    tick();");
    assert_eq!(lines[1].listing[0].pc, 0x0100);
    assert!(lines[1].listing_truncated);
    assert_eq!(diagnostic, None);

    let unit = StepUnit::Source { master: GB_SM83 };
    let id = session.step(unit).unwrap();
    let stop = session.debug_run_until(Time::gb(4096)).unwrap().unwrap();
    assert!(!stop.step_pending);
    assert_eq!(stop.stops[0].rule_id, id);
    assert_eq!(stop.stops[0].detail, StopDetail::Step(unit));
    assert_eq!(stop.stops[0].location.as_ref().unwrap().pc, 0x0128);
}

#[test]
fn source_step_without_mapping_advances_one_instruction() {
    let mut session = session();
    let unit = StepUnit::Source { master: GB_SM83 };
    session.step(unit).unwrap();
    let stop = session.debug_run_until(Time::gb(256)).unwrap().unwrap();
    assert_eq!(stop.stops[0].detail, StopDetail::Step(unit));
    assert_eq!(stop.stops[0].location.as_ref().unwrap().pc, 0x0101);
}
