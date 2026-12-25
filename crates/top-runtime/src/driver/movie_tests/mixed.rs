// SPDX-License-Identifier: MPL-2.0
//! A machine with a declared device in one port and an older one in the other
//! records both in one field, and a movie does not know which latch made an
//! event (ADR-0065 §5).
use top_gfx::{LIGHT_SURFACE, Rect, gun_aim};

use super::{
    light::{Lamp, PAD_ID, PROBE_ID},
    *,
};
use crate::input::{ControlChange, Declares, GunInput, InputProvider, Layout};

/// A pointer that rests on the lamp, and a second player whose stick moves in
/// every field.
struct Players;

impl InputProvider for Players {
    fn poll(&mut self, field: u64, change: &mut dyn FnMut(ControlChange)) {
        change(ControlChange {
            control: Control::Gamepad(1, Button::Up),
            pressed: field.is_multiple_of(2),
        });
    }
    fn gun(&mut self) -> Option<GunInput> {
        let window = Rect {
            x: 0,
            y: 0,
            width: 80,
            height: 80,
        };
        Some(gun_aim([40.5, 40.5], window, LIGHT_SURFACE))
    }
}

#[test]
fn a_movie_with_a_declared_port_and_an_older_port_replays() {
    let clock = VirtualClock::default();
    let layout = Layout::default();
    let input = Input::for_layout(Players, layout.defaults(), layout).declares(Declares::Mixed);
    let mut rig = rig(&clock, Lamp::with_pads(), Some(input));
    rig.record();
    rig.run(4);
    let swap = |rig: &mut Rig<'_>, device| {
        let port = 0;
        rig.driver
            .command(Command::SetPortDevice { port, device })
            .unwrap();
    };
    swap(&mut rig, PAD_ID);
    rig.run(3);
    swap(&mut rig, PROBE_ID);
    rig.run(3);
    let end = rig.driver.session.state_hash().unwrap();
    let movie = rig.stop();

    // By field, the port of each sample and whether it is a declared one.
    let mut fields: Vec<(u64, Vec<(u32, bool)>)> = Vec::new();
    for record in movie.log.records() {
        let Record::Input { event, .. } = record else {
            continue;
        };
        let sample = match event.kind {
            HostEventKind::Device { path, .. } => (path.port, true),
            HostEventKind::Pad { port, .. } => (port, false),
            _ => continue,
        };
        let at = event.at.expect("a latched event has its cut").edge;
        match fields.last_mut() {
            Some((last, samples)) if *last == at => samples.push(sample),
            _ => fields.push((at, vec![sample])),
        }
    }
    let seen: Vec<_> = fields.into_iter().map(|(_, samples)| samples).collect();
    let (probe, beside) = (vec![(0, true), (1, false)], vec![(1, false)]);
    let pads = vec![(0, false), (1, false)];
    // The light is steady, so the probe is sent once after each plug.
    let expected: Vec<_> = [&probe, &beside, &beside, &beside]
        .into_iter()
        .chain([&pads; 3])
        .chain([&probe, &beside, &beside])
        .cloned()
        .collect();
    assert_eq!(seen, expected);

    let decoded = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let mut player = super::rig(&clock, Lamp::with_pads(), None);
    player.play(&decoded).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(player.driver.session.state_hash().unwrap(), end);
}
