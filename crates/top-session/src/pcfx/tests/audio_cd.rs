// SPDX-License-Identifier: MPL-2.0
use super::*;

#[test]
fn soundbox_and_king_views_preserve_guest_state() {
    use top_host_api::{PceCdPhase, PcfxAudioCdCounters, Probe, WorkspaceCommand};

    let mut session = boot_discs();
    let before = session.save_bytes(StateContext::File).unwrap();
    let audio = session.pcfx_audio_view().unwrap();
    assert_eq!(audio.psg.muted, [false; 6]);
    assert_eq!(audio.counters, None);
    let cd = session.pcfx_cd_view().unwrap();
    assert_eq!(cd.phase, PceCdPhase::BusFree);
    assert_eq!(cd.disc, Some(0));
    assert_eq!(cd.lead_out, Some(152));
    assert_eq!(cd.tracks[0].index_one, 150);

    session.set_pcfx_audio_cd_tracking(true).unwrap();
    assert_eq!(
        session.pcfx_audio_view().unwrap().counters,
        Some(PcfxAudioCdCounters::default())
    );
    let muted = [true, false, false, false, false, true];
    WorkspaceCommand::PcfxPsgMute(muted)
        .apply(&mut session)
        .unwrap();
    assert_eq!(session.pcfx_audio_view().unwrap().psg.muted, muted);
    assert_eq!(session.save_bytes(StateContext::File).unwrap(), before);

    session.set_pcfx_audio_cd_tracking(false).unwrap();
    assert_eq!(session.pcfx_cd_view().unwrap().counters, None);
    assert_eq!(session.pcfx_audio_view().unwrap().psg.muted, [false; 6]);
    session.set_ejected(true).unwrap();
    field(&mut session);
    let cd = session.pcfx_cd_view().unwrap();
    assert!(cd.tray_open);
    assert!(cd.disc.is_none());
    assert!(cd.tracks.is_empty());
}
