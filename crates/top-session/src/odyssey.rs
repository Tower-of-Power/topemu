// SPDX-License-Identifier: MPL-2.0
//! What the debugger shows of a Magnavox Odyssey (1972).

use top_core::odyssey::{Beam, Level, Machine, SpotId, coincidence};
use top_host_api::{OdysseyLatches, OdysseyLevel, OdysseySignalView, OdysseySpot, OdysseySpotView};

/// The signals of the last line `machine` produced. Before the first line it
/// shows line zero without a picture.
#[must_use]
pub fn signal_view(machine: &Machine) -> OdysseySignalView {
    let board = machine.board();
    let timing = &board.timing;
    let shown = Beam::at(
        board.beam.line_start.saturating_sub(timing.line_ticks),
        timing,
    );
    let wiring = board.wiring();
    let pairs = [
        (coincidence::BALL_PLAYER1, SpotId::Ball, SpotId::Player1),
        (coincidence::BALL_PLAYER2, SpotId::Ball, SpotId::Player2),
        (coincidence::BALL_WALL, SpotId::Ball, SpotId::Wall),
        (coincidence::PLAYERS, SpotId::Player1, SpotId::Player2),
    ];
    let dark = if board.crowbar.latched || board.players.iter().any(|unit| unit.reset) {
        wiring.crowbar_victims
    } else {
        0
    };
    // The latch moves after its line is drawn, so the contact that fires the
    // crowbar is still between lit shapes.
    let lit = pairs
        .iter()
        .filter(|(mask, ..)| machine.touching() & mask != 0)
        .fold(0, |lit, (_, first, second)| {
            lit | first.mask() | second.mask()
        });
    let params = board.run.params();
    let spots = SpotId::ALL.map(|id| {
        let spot = &board.spots[id.index()];
        let powered = wiring.powered && wiring.spots_powered & id.mask() != 0;
        let [across, down] = params.map_or([[0; 2]; 2], |params| {
            let line = spot.h_window(shown.line_start, timing, &params.curves);
            let field = spot.v_window(shown.field_start, timing, &params.curves);
            [
                [line.start, line.end].map(|at| at.saturating_sub(shown.line_start)),
                [field.start, field.end].map(|at| at.saturating_sub(shown.field_start)),
            ]
        });
        OdysseySpotView {
            powered,
            dark: dark & !lit & id.mask() != 0,
            horizontal_mv: spot.h_control_mv,
            vertical_mv: spot.v_control_mv,
            across,
            down,
            size: [spot.width_ticks, spot.height_ticks],
        }
    });
    OdysseySignalView {
        powered: wiring.powered,
        line: shown.line_in_field,
        line_ticks: timing.line_ticks,
        ticks_per_second: top_core::odyssey::TICKS_PER_SECOND,
        spots,
        levels: machine
            .line()
            .edges()
            .iter()
            .map(|edge| {
                let level = match edge.level {
                    Level::Sync => OdysseyLevel::Sync,
                    Level::Background => OdysseyLevel::Background,
                    Level::Spot => OdysseyLevel::Spot,
                };
                (edge.offset, level)
            })
            .collect(),
        contacts: pairs
            .into_iter()
            .filter(|(mask, ..)| machine.touching() & mask != 0)
            .map(|(_, first, second)| [first, second].map(|id| OdysseySpot::ALL[id.index()]))
            .collect(),
        latches: OdysseyLatches {
            english_high: board.english.high,
            ball_high: board.ball_flip_flop.high,
            crowbar: board.crowbar.latched,
        },
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;

    use top_core::{
        Play, System,
        odyssey::{Card, Config, Odyssey, OdysseyExt, Player},
    };
    use top_time::Time;

    use super::*;

    fn at_line(card: Option<Card>, line: u64) -> System<Odyssey> {
        let config = Config {
            links: card.map_or_else(|| Config::default().links, Card::links),
            ..Config::default()
        };
        let mut system = Odyssey::power_on(config, NonZeroU64::MIN).unwrap();
        run_to_line(&mut system, line);
        system
    }

    /// Stop after `line` whole lines and the start of the next.
    fn run_to_line(system: &mut System<Odyssey>, line: u64) {
        let ticks = system.machine().board().timing.line_ticks;
        let mut recovery = system.slot();
        let _ = system.run_until(&mut Play, Time::md(line * ticks + 1), &mut recovery);
    }

    /// Lines until the position capacitors, empty at power on, have charged.
    const SETTLED: u64 = 120 * 262;

    #[test]
    fn the_view_is_the_line_that_ran() {
        let mut system = at_line(Some(Card::Card1), 30);
        let view = signal_view(system.machine());
        assert_eq!((view.line, view.powered), (30, true));
        assert_eq!(view.levels[0], (0, OdysseyLevel::Sync));
        assert!(view.spots.iter().all(|spot| spot.powered && !spot.dark));

        run_to_line(&mut system, SETTLED);
        let view = signal_view(system.machine());
        let spots = &system.machine().board().spots;
        for (spot, state) in view.spots.iter().zip(spots) {
            assert_eq!(spot.horizontal_mv, state.h_control_mv);
            assert_eq!(spot.size, [state.width_ticks, state.height_ticks]);
        }
        // The players stand whole in the middle of the picture.
        for spot in &view.spots[..2] {
            assert_eq!(spot.across[1] - spot.across[0], spot.size[0]);
            assert_eq!(spot.down[1] - spot.down[0], spot.size[1]);
        }
    }

    #[test]
    fn a_lit_spot_starts_where_the_view_puts_it() {
        let mut system = at_line(Some(Card::Card2), SETTLED);
        let lit = |system: &System<Odyssey>| {
            let levels = signal_view(system.machine()).levels;
            let spot = levels
                .iter()
                .find(|(_, level)| *level == OdysseyLevel::Spot);
            spot.map(|(offset, _)| *offset)
        };
        let first = (SETTLED + 1..SETTLED + 600)
            .find(|&line| {
                run_to_line(&mut system, line);
                lit(&system).is_some()
            })
            .expect("a shape is lit in every field");
        // A shape can open in the middle of its first line, not of its second.
        run_to_line(&mut system, first + 1);
        let view = signal_view(system.machine());
        let start = lit(&system).unwrap();
        assert!(
            view.spots.iter().any(|spot| spot.across[0] == start),
            "{view:?}"
        );
    }

    #[test]
    fn without_a_card_there_is_no_signal() {
        let view = signal_view(at_line(None, 5).machine());
        assert!(!view.powered && view.levels.is_empty());
        assert!(view.spots.iter().all(|spot| !spot.powered));
    }

    #[test]
    fn a_held_reset_darkens_the_shapes_the_crowbar_can_put_out() {
        let mut system = at_line(Some(Card::Card4), 5);
        assert!(!signal_view(system.machine()).spots[1].dark);
        system.odyssey_set_reset(Player::One, true).unwrap();
        run_to_line(&mut system, 6);
        let view = signal_view(system.machine());
        assert_eq!(
            view.spots.map(|spot| spot.dark),
            [false, true, false, false]
        );
        assert!(!view.latches.crowbar);
    }

    #[test]
    fn the_contact_that_fires_the_crowbar_is_between_lit_shapes() {
        let mut system = at_line(Some(Card::Card4), 1);
        // The players come in from one corner, so they meet early.
        let fired = (2..60 * 262)
            .find(|&line| {
                run_to_line(&mut system, line);
                system.machine().board().crowbar.latched
            })
            .expect("the players meet");
        let view = signal_view(system.machine());
        assert_eq!(
            view.contacts,
            [[OdysseySpot::Player1, OdysseySpot::Player2]]
        );
        assert!(view.latches.crowbar && !view.spots[1].dark);
        assert!(
            view.levels
                .iter()
                .any(|(_, level)| *level == OdysseyLevel::Spot)
        );

        run_to_line(&mut system, fired + 1);
        let view = signal_view(system.machine());
        assert!(view.contacts.is_empty() && view.spots[1].dark);
    }
}
