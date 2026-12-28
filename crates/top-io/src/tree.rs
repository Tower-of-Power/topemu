// SPDX-License-Identifier: MPL-2.0
//! Controller ports and the sockets exposed by their occupants (ADR-0092).
//!
//! A family declares the possible connections once. Only occupied paths take
//! space in a live tree. Protocol state, save images and the event clock stay
//! with their owners. No allocation, scheduler or per-cycle dispatch here.

use top_bus::DevicePath;
use top_state::{Get, Put};
use top_time::Time;

/// Occupied paths, including hubs. A second plug takes no extra entry.
pub const MAX_PARTS: usize = 32;
const LEVELS: usize = 1 + DevicePath::CONSOLE.sockets.len();
const VERSION: u8 = 1;

/// A root port or a socket on one particular device. Zero means the empty
/// selection in the host API and is implicit in every list of choices.
pub struct Connector {
    /// Root port number, or a socket number in 1..=255.
    pub number: u32,
    pub choices: &'static [Device],
}

/// One possible occupant. IDs are local to the connector.
pub struct Device {
    pub id: u32,
    pub sockets: &'static [Connector],
    /// For a two-plug unit, the other root port it also needs.
    pub also_claims: Option<u32>,
    /// A unit with its own image requires a validated insertion (ADR-0070).
    pub needs_image: bool,
}

/// A live part. Children always use the primary path, even on a two-plug unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Part {
    pub path: DevicePath,
    pub device: u32,
    pub also_claims: Option<u32>,
}

const EMPTY: Part = Part {
    path: DevicePath::CONSOLE,
    device: 0,
    also_claims: None,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Change {
    Plug(u32),
    /// The caller has already checked the medium, image and lock.
    Insert(u32),
    Unplug,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidDeclaration,
    Cycle,
    TooDeep,
    WrongCut,
    NoConnector,
    Incompatible,
    Occupied,
    Empty,
    Full,
    InvalidEncoding,
}

/// Check each branch separately. Sibling sockets may reuse a whole declaration.
/// Reference equality detects a back edge only during declaration validation.
/// No address enters a live part or its encoding.
fn validate(
    ports: &[Connector],
    connectors: &[Connector],
    ancestors: &mut [Option<&'static Device>; LEVELS],
    depth: usize,
) -> Result<(), Error> {
    for (i, connector) in connectors.iter().enumerate() {
        let number = connector.number;
        if number == DevicePath::CONSOLE.port
            || (depth != 0 && !(1..=255).contains(&number))
            || connectors[..i].iter().any(|other| other.number == number)
        {
            return Err(Error::InvalidDeclaration);
        }
        for (j, device) in connector.choices.iter().enumerate() {
            if ancestors[..depth]
                .iter()
                .flatten()
                .any(|&parent| core::ptr::eq(parent, device))
            {
                return Err(Error::Cycle);
            }
            if device.id == 0
                || connector.choices[..j]
                    .iter()
                    .any(|other| other.id == device.id)
                || device.also_claims.is_some_and(|other| {
                    depth != 0 || other == number || !ports.iter().any(|port| port.number == other)
                })
            {
                return Err(Error::InvalidDeclaration);
            }
            if !device.sockets.is_empty() {
                if depth + 1 == LEVELS {
                    return Err(Error::TooDeep);
                }
                ancestors[depth] = Some(device);
                validate(ports, device.sockets, ancestors, depth + 1)?;
            }
        }
    }
    Ok(())
}

#[derive(Clone)]
pub struct Tree {
    ports: &'static [Connector],
    parts: [Part; MAX_PARTS],
    len: u8,
}

impl Tree {
    /// Start with all ports empty.
    ///
    /// # Errors
    /// Refuses ambiguous numbers, invalid spans, cycles and unreachable depth.
    pub fn new(ports: &'static [Connector]) -> Result<Self, Error> {
        validate(ports, ports, &mut [None; LEVELS], 0)?;
        Ok(Self {
            ports,
            parts: [EMPTY; MAX_PARTS],
            len: 0,
        })
    }

    /// The root declarations, including empty and claimed ports.
    #[must_use]
    pub fn ports(&self) -> &'static [Connector] {
        self.ports
    }

    /// In path order, with every parent immediately before its subtree.
    #[must_use]
    pub fn parts(&self) -> &[Part] {
        &self.parts[..usize::from(self.len)]
    }

    /// The unit using a second plug here, if any. This port has no child paths.
    #[must_use]
    pub fn claimed_by(&self, port: u32) -> Option<DevicePath> {
        self.parts()
            .iter()
            .find(|p| p.also_claims == Some(port))
            .map(|p| p.path)
    }

    /// The occupant at its primary path.
    #[must_use]
    pub fn at(&self, path: DevicePath) -> Option<Part> {
        self.parts().iter().find(|p| p.path == path).copied()
    }

    /// The choices at a reachable path. An empty socket exists, but none
    /// of its children's sockets do. A claimed root is reserved, not editable.
    #[must_use]
    pub fn connector(&self, path: DevicePath) -> Option<&'static Connector> {
        if !path.is_valid() || self.claimed_by(path.port).is_some() {
            return None;
        }
        let mut connector = self.ports.iter().find(|c| c.number == path.port)?;
        let mut parent = DevicePath::port(path.port);
        for (level, socket) in path.sockets.into_iter().enumerate() {
            if socket == 0 {
                break;
            }
            let part = self.at(parent)?;
            let device = connector.choices.iter().find(|d| d.id == part.device)?;
            connector = device
                .sockets
                .iter()
                .find(|c| c.number == u32::from(socket))?;
            parent.sockets[level] = socket;
        }
        Some(connector)
    }

    /// All parts that would leave, children before parents, in reverse path
    /// order. Preflight their save confirmations before committing an unplug.
    pub fn removals(&self, path: DevicePath) -> impl Iterator<Item = Part> + '_ {
        let depth = path.sockets.iter().take_while(|&&n| n != 0).count();
        self.parts().iter().rev().copied().filter(move |p| {
            path.is_valid()
                && p.path.port == path.port
                && p.path.sockets[..depth] == path.sockets[..depth]
        })
    }

    /// Apply one event in admission order. The caller supplies the current
    /// machine cut and the stamped event time. No event queue lives here.
    ///
    /// # Errors
    /// A different time, missing connector, incompatible change, conflicting
    /// plug or full tree leaves the entire tree unchanged.
    pub fn apply(
        &mut self,
        cut: Time,
        at: Time,
        path: DevicePath,
        change: Change,
    ) -> Result<(), Error> {
        if cut != at {
            return Err(Error::WrongCut);
        }
        match change {
            Change::Unplug => self.unplug(path),
            Change::Plug(id) | Change::Insert(id) => {
                let device = self.choice(path, id)?;
                if device.needs_image != matches!(change, Change::Insert(_)) {
                    return Err(Error::Incompatible);
                }
                self.plug(path, device)
            }
        }
    }

    fn unplug(&mut self, path: DevicePath) -> Result<(), Error> {
        self.connector(path).ok_or(Error::NoConnector)?;
        let index = self
            .parts()
            .iter()
            .position(|p| p.path == path)
            .ok_or(Error::Empty)?;
        let count = self.removals(path).count();
        let len = usize::from(self.len);
        let remaining = u8::try_from(len - count).map_err(|_| Error::Full)?;
        self.parts.copy_within(index + count..len, index);
        self.parts[len - count..len].fill(EMPTY);
        self.len = remaining;
        Ok(())
    }

    fn choice(&self, path: DevicePath, id: u32) -> Result<&'static Device, Error> {
        self.connector(path)
            .ok_or(Error::NoConnector)?
            .choices
            .iter()
            .find(|d| d.id == id)
            .ok_or(Error::Incompatible)
    }

    fn plug(&mut self, path: DevicePath, device: &Device) -> Result<(), Error> {
        if self.at(path).is_some()
            || device.also_claims.is_some_and(|port| {
                self.at(DevicePath::port(port)).is_some() || self.claimed_by(port).is_some()
            })
        {
            return Err(Error::Occupied);
        }
        let index = self.parts().partition_point(|p| p.path < path);
        let len = usize::from(self.len);
        if len == MAX_PARTS {
            return Err(Error::Full);
        }
        self.parts.copy_within(index..len, index + 1);
        self.parts[index] = Part {
            path,
            device: device.id,
            also_claims: device.also_claims,
        };
        self.len += 1;
        Ok(())
    }

    /// Canonical topology identity within one machine declaration. See
    /// ADR-0092 §4. No padding, empty slots, event times or image contents.
    pub fn write(&self, out: &mut impl Put) {
        out.put(&[VERSION, self.len]);
        for part in self.parts() {
            out.put(&part.path.port.to_be_bytes());
            out.put(&part.path.sockets);
            out.put(&part.device.to_be_bytes());
        }
    }

    /// Reconstruct the topology only. The caller validates per-unit state and
    /// medium tags separately before replacing any live machine state.
    ///
    /// # Errors
    /// Refuses invalid declarations, noncanonical rows and illegal trees.
    pub fn read(ports: &'static [Connector], mut bytes: &[u8]) -> Result<Self, Error> {
        let mut tree = Self::new(ports)?;
        let [version, len] = Get::get(&mut bytes).map_err(|_| Error::InvalidEncoding)?;
        if version != VERSION
            || usize::from(len) > MAX_PARTS
            || bytes.len() != usize::from(len) * 11
        {
            return Err(Error::InvalidEncoding);
        }
        for _ in 0..len {
            let path = DevicePath {
                port: u32::from_be_bytes(Get::get(&mut bytes).map_err(|_| Error::InvalidEncoding)?),
                sockets: Get::get(&mut bytes).map_err(|_| Error::InvalidEncoding)?,
            };
            let id = u32::from_be_bytes(Get::get(&mut bytes).map_err(|_| Error::InvalidEncoding)?);
            if tree.parts().last().is_some_and(|last| last.path >= path) {
                return Err(Error::InvalidEncoding);
            }
            let device = tree.choice(path, id)?;
            tree.plug(path, device)?;
        }
        Ok(tree)
    }
}

#[cfg(test)]
mod tests;
