// SPDX-License-Identifier: MPL-2.0
//! Where a controller sits (ADR-0065 §1).

/// A device: a port of the machine, then the sockets of the units between.
///
/// The family numbers its sockets as the hardware prints them. A pack in the
/// first socket of the controller in port 0 is `port: 0, sockets: [1, 0, 0]`.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DevicePath {
    pub port: u32,
    /// Socket numbers from 1; 0 ends the path.
    pub sockets: [u8; 3],
}

impl DevicePath {
    /// The controls on the machine's own case.
    pub const CONSOLE: Self = Self::port(u32::MAX);

    /// The device plugged straight into a port.
    #[must_use]
    pub const fn port(port: u32) -> Self {
        Self {
            port,
            sockets: [0; 3],
        }
    }

    /// Whether no socket follows the end of the path. An event with another
    /// path is refused.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        let [first, second, third] = self.sockets;
        (first != 0 || second == 0) && (second != 0 || third == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_has_no_gap() {
        for (sockets, valid) in [
            ([0, 0, 0], true),
            ([1, 0, 0], true),
            ([1, 2, 0], true),
            ([1, 2, 3], true),
            ([0, 1, 0], false),
            ([0, 0, 1], false),
            ([1, 0, 1], false),
            ([0, 1, 1], false),
        ] {
            let path = DevicePath { port: 0, sockets };
            assert_eq!(path.is_valid(), valid, "{sockets:?}");
        }
        assert!(DevicePath::CONSOLE.is_valid());
    }
}
