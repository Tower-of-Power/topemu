// SPDX-License-Identifier: MPL-2.0
//! A device that is plugged in at one cut gives the same machine again: from a
//! File of the cut before it, by its option or by its device number, and in
//! both executions.
use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;

use top_core::{Inspect, Md, Play, RunOutcome, Silent, TableKind};
use top_host_api::{
    CoreSession, EventError, HostEvent, HostEventKind, PortSet, StateContext, StateSource, Time,
};

use crate::{Format, MdSettings, NativeSession, SmsBoard, SmsSettings, state::Buffer};

fn md() -> NativeSession<Md> {
    MdSettings::default()
        .load(&[0; 512], Format::Raw, Box::default(), &[], NonZeroU64::MIN)
        .unwrap()
}

fn select(session: &mut impl CoreSession, key: &str, value: &str) -> Result<(), EventError> {
    session.push_event(HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: key.into(),
            value: value.into(),
        },
    })
}

fn file(session: &mut impl CoreSession) -> Vec<u8> {
    let mut bytes = Buffer(Vec::new());
    session.save_state(StateContext::File, &mut bytes).unwrap();
    bytes.0
}

fn restore(session: &mut impl CoreSession, bytes: &[u8]) {
    session
        .load_state(StateContext::File, StateSource::Bytes(bytes))
        .unwrap();
}

#[test]
fn port_changes_at_one_cut_repeat_in_play_and_exact() {
    let mut play = md();
    let mut exact = md();
    let start = file(&mut play);
    let swap = Time::md(101);
    assert_eq!(
        play.system
            .run_until(&mut Play, swap, &mut play.system.slot()),
        RunOutcome::Reached(swap)
    );
    let mut changes = Vec::new();
    for (port, key, value) in [
        (0, "md_pad_1", "6"),
        (0, "md_pad_1", "team-player"),
        (0, "md_pad_1", "ps2-low"),
        (0, "md_pad_1", "none"),
        (0, "md_pad_1", "sega-mouse"),
        (1, "md_pad_2", "ea-tap"),
        (1, "md_pad_2", "ten-key"),
    ] {
        select(&mut play, key, value).unwrap();
        changes.push((port, play.device(port).unwrap()));
    }
    assert_eq!(
        select(&mut play, "md_pad_1", "menacer"),
        Err(EventError::Unsupported)
    );

    restore(&mut exact, &start);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    assert_eq!(
        exact
            .system
            .run_until(&mut inspect, swap, &mut exact.system.slot()),
        RunOutcome::Reached(swap)
    );
    for (port, device) in changes {
        exact.set_device(port, device).unwrap();
    }
    assert_eq!(play.device(0), Some(crate::MD_SEGA_MOUSE));
    for target in [102, 3001].map(Time::md) {
        assert_eq!(
            play.system
                .run_until(&mut Play, target, &mut play.system.slot()),
            RunOutcome::Reached(target)
        );
        assert_eq!(
            exact
                .system
                .run_until(&mut inspect, target, &mut exact.system.slot()),
            RunOutcome::Reached(target)
        );
        assert_eq!(play.state_hash().unwrap(), exact.state_hash().unwrap());
    }
}

#[test]
fn a_device_can_be_selected_again_after_a_restore() {
    let mut session = md();
    let start = file(&mut session);
    select(&mut session, "md_pad_1", "sega-mouse").unwrap();
    let plugged = session.state_hash().unwrap();
    restore(&mut session, &start);
    assert_ne!(session.device(0), Some(crate::MD_SEGA_MOUSE));

    select(&mut session, "md_pad_1", "sega-mouse").unwrap();
    assert_eq!(session.device(0), Some(crate::MD_SEGA_MOUSE));
    assert_eq!(session.state_hash().unwrap(), plugged);
}

#[test]
fn an_sms_file_holds_the_pending_attachment() {
    let mut sms = SmsSettings::new(SmsBoard::Sms2ExportNtsc)
        .with_device(1, "paddle")
        .load([0x76].into(), None, None, NonZeroU64::MIN)
        .unwrap();
    let start = file(&mut sms);
    select(&mut sms, "sms_port_2", "sports-pad").unwrap();
    let expected = sms.state_hash().unwrap();
    restore(&mut sms, &start);
    assert_eq!(sms.device(1), Some(crate::SMS_PADDLE));
    assert_eq!(sms.options().value("sms_port_2"), Some("paddle"));
    sms.set_device(1, crate::SMS_SPORTS_PAD).unwrap();
    assert_eq!(sms.device(1), Some(crate::SMS_SPORTS_PAD));
    assert_eq!(sms.state_hash().unwrap(), expected);
}
