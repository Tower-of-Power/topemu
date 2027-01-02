// SPDX-License-Identifier: MPL-2.0
//! The MD is suspended at the enclosing wait. Each SH runs to its own
//! charge endpoint and offers service only to a lagging peer. Master wins ties.
//! The board can end a turn earlier, at the next event of its devices.
use top_sh7604::PlayState;
use top_state::pod_struct;

#[derive(Clone, Copy)]
pub(crate) struct Turns {
    now: u64,
    pub cpu: [PlayState; 2],
}
pod_struct!(Turns {1=>now:u64,2=>cpu:[PlayState;2]});

impl Default for Turns {
    fn default() -> Self {
        Self::power_on()
    }
}

impl Turns {
    fn power_on() -> Self {
        // At tick zero both SHs still have to fetch their reset vectors.
        Self {
            now: 0,
            cpu: [PlayState::default(); 2],
        }
    }

    pub fn valid(&self, cut: u64) -> bool {
        self.now == cut && self.cpu.iter().all(PlayState::valid)
    }
    pub fn catch_up(
        &mut self,
        md: u64,
        mut run: impl FnMut(usize, &mut PlayState, u64, u64) -> u64,
    ) {
        // An MD tail may already have covered a subsequently presented wait.
        // Neither CPU has work at a target at or behind its current cursor.
        if md <= self.now {
            return;
        }
        let mut local = [self.now; 2];
        while local != [md; 2] {
            // An exclusive cut, or a device event, may have stopped the
            // leading CPU exactly on its offer, while the other was partway
            // through its turn. Resume the laggard before the leader samples
            // its paid read.
            let chip = usize::from(
                local[1] < local[0]
                    || local[0] == local[1]
                        && self.cpu[0].offer_at_cut()
                        && !self.cpu[1].offer_at_cut(),
            );
            let start = local[chip];
            let end = run(chip, &mut self.cpu[chip], start, md);
            debug_assert!(start < end && end <= md);
            local[chip] = end;
        }
        self.now = md;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lagging_peer_runs_to_its_own_endpoint() {
        let mut turns = Turns::default();
        let mut spans = alloc::vec::Vec::new();
        turns.catch_up(130, |chip, _, start, end| {
            spans.push((chip, start, end));
            if start == 0 {
                84 + 14 * chip as u64
            } else {
                end
            }
        });
        assert_eq!(
            spans,
            [(0, 0, 130), (1, 0, 130), (0, 84, 130), (1, 98, 130)]
        );
        turns.catch_up(130, |_, _, _, _| panic!("equal time"));
        turns.catch_up(129, |_, _, _, _| panic!("already covered"));
        assert!(turns.valid(130));
    }
}
