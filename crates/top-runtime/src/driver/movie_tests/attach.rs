// SPDX-License-Identifier: MPL-2.0
//! A unit that goes out and in while the machine runs is input like any other:
//! a movie holds it (ADR-0065 §7).
use super::{
    light::{Lamp, PACK, UNIT},
    *,
};

impl Rig<'_> {
    fn attach(&mut self, device: u32) -> Result<Reply, CommandError> {
        let kind = HostEventKind::Attach { path: UNIT, device };
        self.driver
            .command(Command::Input(HostEvent { at: None, kind }))
    }

    fn unit(&mut self) -> Option<u32> {
        crate::PortStatus::read(self.driver.session.core().ports()).device(UNIT)
    }
}

#[test]
fn a_unit_goes_out_and_in_during_a_movie() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, Lamp::new(), None);
    rig.record();
    rig.run(3);
    assert_eq!(rig.unit(), Some(PACK));
    rig.attach(0).unwrap();
    assert_eq!(rig.unit(), Some(0));
    rig.run(2);
    rig.attach(PACK).unwrap();
    rig.run(3);
    let end = rig.driver.session.state_hash().unwrap();
    let movie = rig.stop();
    let changes: Vec<_> = movie
        .log
        .records()
        .iter()
        .filter_map(|record| match record {
            Record::Input {
                event:
                    HostEvent {
                        kind: HostEventKind::Attach { path, device },
                        ..
                    },
                ..
            } => Some((*path, *device)),
            _ => None,
        })
        .collect();
    assert_eq!(changes, [(UNIT, 0), (UNIT, PACK)]);

    let decoded = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let mut player = super::rig(&clock, Lamp::new(), None);
    player.play(&decoded).unwrap();
    // The movie has the hands on the machine, not the player.
    assert!(player.attach(0).is_err());
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(player.driver.session.state_hash().unwrap(), end);
}
