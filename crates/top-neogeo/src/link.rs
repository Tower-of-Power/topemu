// SPDX-License-Identifier: MPL-2.0
//! The 68000 to Z80 link: command latch, reply latch and the NMI level (S-NG-SYS quirk 10).
//!
//! The 68000 writes the command at `$320000`. The Z80 reads it at port 00,
//! which acknowledges it. The command raises the Z80 NMI only while the Z80 has
//! enabled NMIs (port 08 write enables, port 18 write disables). Adopted
//! contract (MAME, U-2405): the NMI is a *level* equal to "command pending and
//! NMI enabled". It stays asserted until the Z80 reads or writes port 00, and
//! enabling NMIs while a command is pending raises it at once. The Z80 receives
//! each rising edge of that level once. A rise and fall inside one tick is never
//! seen by the Z80. The reply latch returns the byte as written.

use top_state::pod_struct;

/// The command and reply latches and the NMI level.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Link {
    command: u8,
    reply: u8,
    pending: bool,
    enabled: bool,
    level: bool,
    edges: u64,
    edge_at: u64,
}

pod_struct!(Link {
    1 => command: u8, 2 => reply: u8, 3 => pending: bool, 4 => enabled: bool,
    5 => level: bool, 6 => edges: u64, 7 => edge_at: u64,
});

/// What a Z80 sample of its NMI input sees at a tick: only edges before it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NmiSample {
    pub level: bool,
    pub edge_id: u64,
}

impl Default for Link {
    fn default() -> Self {
        Self::RESET
    }
}

impl Link {
    /// Power-on and reset values (quirk 10).
    const RESET: Self = Self {
        // Both latches read zero and no command is pending.
        command: 0,
        reply: 0,
        pending: false,
        // The Z80 has not enabled NMIs, so the level is low.
        enabled: false,
        level: false,
        // A restarted Z80 has seen no edge.
        edges: 0,
        edge_at: 0,
    };

    /// Reset: the NMI enable is cleared, a pending command is acknowledged and
    /// both latches read zero.
    ///
    /// The Z80 restarts with it, so the edge count restarts too: a restarted
    /// Z80 has seen no edge and must not see a stale one.
    pub fn reset(&mut self) {
        *self = Self::RESET;
    }

    fn refresh(&mut self, at: u64) {
        let level = self.pending && self.enabled;
        if level && !self.level {
            self.edges += 1;
            self.edge_at = at;
        } else if !level && self.level && self.edge_at == at {
            // Asserted and dropped within one tick: never sampled.
            self.edges -= 1;
        }
        self.level = level;
    }

    /// The 68000's byte write to `$320000`.
    pub fn post(&mut self, data: u8, at: u64) {
        self.command = data;
        self.pending = true;
        self.refresh(at);
    }

    /// The Z80's read of port 00: the command, and the acknowledge.
    pub fn take(&mut self, at: u64) -> u8 {
        self.pending = false;
        self.refresh(at);
        self.command
    }

    /// The Z80's write to port 00 clears the pending flag.
    pub fn clear(&mut self, at: u64) {
        self.pending = false;
        self.refresh(at);
    }

    /// Port 08 write.
    pub fn enable_nmi(&mut self, at: u64) {
        self.enabled = true;
        self.refresh(at);
    }

    /// Port 18 write.
    pub fn disable_nmi(&mut self, at: u64) {
        self.enabled = false;
        self.refresh(at);
    }

    /// The Z80's write to port 0C.
    pub fn reply(&mut self, data: u8) {
        self.reply = data;
    }

    /// The 68000's read of `$320000`.
    #[must_use]
    pub const fn reply_byte(self) -> u8 {
        self.reply
    }

    /// The command byte, for a side-effect-free peek.
    #[must_use]
    pub const fn command_byte(self) -> u8 {
        self.command
    }

    #[must_use]
    pub const fn pending(self) -> bool {
        self.pending
    }

    #[must_use]
    pub const fn nmi_enabled(self) -> bool {
        self.enabled
    }

    /// Rising edges of the command NMI level since the last reset.
    #[must_use]
    pub const fn nmi_id(self) -> u64 {
        self.edges
    }

    /// The NMI input as a Z80 sampling at `at` sees it: the history strictly
    /// before the tick.
    #[must_use]
    pub const fn nmi(self, at: u64) -> NmiSample {
        let fresh = self.edges != 0 && self.edge_at == at && self.level;
        NmiSample {
            level: self.level && !fresh,
            edge_id: self.edges - fresh as u64,
        }
    }

    /// Whether the continuation is consistent with a cut.
    #[must_use]
    pub const fn valid_at(self, cut: u64) -> bool {
        self.edges == 0 || self.edge_at < cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_raises_the_nmi_only_while_enabled() {
        let mut link = Link::default();
        link.post(0x12, 10);
        assert_eq!(link.nmi(11), NmiSample::default());
        link.enable_nmi(20);
        // Enabling with a command pending raises the level at once.
        assert_eq!(link.nmi(20), NmiSample::default());
        assert_eq!(
            link.nmi(21),
            NmiSample {
                level: true,
                edge_id: 1
            }
        );
    }

    #[test]
    fn reading_port_zero_acknowledges_and_drops_the_level() {
        let mut link = Link::default();
        link.enable_nmi(0);
        link.post(0x34, 100);
        assert_eq!(link.nmi(101).edge_id, 1);
        assert_eq!(link.take(150), 0x34);
        assert!(!link.pending());
        assert!(!link.nmi(151).level);
        // The edge count stays: the Z80 already saw it.
        assert_eq!(link.nmi(151).edge_id, 1);
        // A second command is a new edge.
        link.post(0x35, 200);
        assert_eq!(link.nmi(201).edge_id, 2);
    }

    #[test]
    fn a_write_to_port_zero_also_clears_the_pending_flag() {
        let mut link = Link::default();
        link.enable_nmi(0);
        link.post(1, 10);
        link.clear(20);
        assert!(!link.nmi(21).level);
    }

    #[test]
    fn a_command_at_the_sample_tick_is_not_seen_yet() {
        let mut link = Link::default();
        link.enable_nmi(0);
        link.post(7, 500);
        assert_eq!(link.nmi(500), NmiSample::default());
        assert!(link.nmi(501).level);
    }

    #[test]
    fn an_assert_and_drop_inside_one_tick_is_never_sampled() {
        let mut link = Link::default();
        link.enable_nmi(0);
        link.post(7, 500);
        link.disable_nmi(500);
        assert_eq!(link.nmi(500), NmiSample::default());
        assert_eq!(link.nmi(501), NmiSample::default());
        assert!(link.pending());
        // Enabling later asserts the still pending command.
        link.enable_nmi(600);
        assert!(link.nmi(601).level);
        assert_eq!(link.nmi(601).edge_id, 1);
    }

    #[test]
    fn repeated_commands_to_a_z80_that_never_reads_make_one_edge() {
        let mut link = Link::default();
        link.enable_nmi(0);
        for at in [10, 20, 30] {
            link.post(u8::try_from(at).unwrap(), at);
        }
        assert_eq!(link.nmi(40).edge_id, 1);
        assert_eq!(link.command_byte(), 30);
    }

    #[test]
    fn the_reply_returns_as_written_and_reset_clears_everything() {
        let mut link = Link::default();
        link.reply(0x9c);
        assert_eq!(link.reply_byte(), 0x9c);
        link.enable_nmi(0);
        link.post(5, 10);
        link.reset();
        assert_eq!(link.reply_byte(), 0);
        assert_eq!(link.command_byte(), 0);
        assert!(!link.pending() && !link.nmi_enabled());
        assert!(!link.nmi(100).level);
    }

    #[test]
    fn validity_requires_the_last_edge_before_the_cut() {
        let mut link = Link::default();
        link.enable_nmi(0);
        link.post(1, 10);
        assert!(link.valid_at(11));
        assert!(!link.valid_at(10));
    }
}
