// SPDX-License-Identifier: MPL-2.0
//! The priority logic of note 9 in the crate docs.

/// `PRIOR` bit 5: players 0/1 and 2/3 mix their colours where they overlap.
const MULTICOLOUR: u8 = 0x20;

/// The nine colour registers, bit 0 clear.
#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub players: [u8; 4],
    pub playfields: [u8; 4],
    pub background: u8,
}

/// Resolves one colour clock. `players` and `playfields` are masks of the
/// priority inputs `P0..P3` and `PF0..PF3`.
#[allow(
    clippy::similar_names,
    clippy::nonminimal_bool,
    reason = "the terms keep the names and form of the equations in note 9"
)]
pub(crate) fn mix(players: u8, playfields: u8, prior: u8, palette: Palette) -> u8 {
    let [p0, p1, p2, p3] = [0, 1, 2, 3].map(|n| players & (1 << n) != 0);
    let [pf0, pf1, pf2, pf3] = [0, 1, 2, 3].map(|n| playfields & (1 << n) != 0);
    let [pri0, pri1, pri2, pri3] = [0, 1, 2, 3].map(|n| prior & (1 << n) != 0);
    let multi = prior & MULTICOLOUR != 0;

    let p01 = p0 || p1;
    let p23 = p2 || p3;
    let pf01 = pf0 || pf1;
    let pf23 = pf2 || pf3;
    let pri01 = pri0 || pri1;
    let pri12 = pri1 || pri2;
    let pri23 = pri2 || pri3;
    let pri03 = pri0 || pri3;

    let front = !(pf01 && pri23) && !(pri2 && pf23);
    let sp0 = p0 && front;
    let sp1 = p1 && front && (!p0 || multi);
    let back = !p01 && !(pf23 && pri12) && !(pf01 && !pri0);
    let sp2 = p2 && back;
    let sp3 = p3 && back && (!p2 || multi);
    let sf3 = pf3 && !(p23 && pri03) && !(p01 && !pri2);
    let sf0 = pf0 && !(p23 && pri0) && !(p01 && pri01) && !sf3;
    let sf1 = pf1 && !(p23 && pri0) && !(p01 && pri01) && !sf3;
    let sf2 = pf2 && !(p23 && pri03) && !(p01 && !pri2) && !sf3;
    let sb = !p01 && !p23 && !pf01 && !pf23;

    let [pm0, pm1, pm2, pm3] = palette.players;
    let [col0, col1, col2, col3] = palette.playfields;
    [
        (sp0, pm0),
        (sp1, pm1),
        (sp2, pm2),
        (sp3, pm3),
        (sf0, col0),
        (sf1, col1),
        (sf2, col2),
        (sf3, col3),
        (sb, palette.background),
    ]
    .into_iter()
    .fold(
        0,
        |colour, (on, register)| {
            if on { colour | register } else { colour }
        },
    )
}
