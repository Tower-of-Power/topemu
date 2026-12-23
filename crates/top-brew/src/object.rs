// SPDX-License-Identifier: MPL-2.0
//! The BREW object model and the interface tables whose method order is sourced.
//!
//! An interface pointer points to an object in guest memory. The object's first 32-bit word
//! points to a table of 32-bit function pointers, one per method, in a fixed order. Every
//! method takes the interface pointer as its first argument. The first two slots of every
//! table are add-reference and release (public BREW documentation: `IBase`; recalled).
//!
//! In this design (plan D6) each slot holds a gate address inside [`GateRange`]: a branch to
//! it leaves the interpreter, the host runs the method with the arguments of the ARM
//! procedure call standard (first four in `r0`..`r3`, the rest on the stack), puts the
//! result in `r0` and resumes at the link register.
//!
//! Method order beyond the three base tables is U-5420: it is transcribed from the public
//! API reference one interface per ticket (R-03..R-08), and [`Interface::methods`] stays
//! `None` until then.

/// Bytes of one table slot.
pub const SLOT_BYTES: u32 = 4;

/// The reserved guest address range that holds gate addresses. Where it sits is decided
/// with the address-space layout (ticket L-05, U-5400); this crate fixes only its shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GateRange {
    /// First gate address; a multiple of [`GATE_STRIDE`].
    pub base: u32,
    /// Number of gates.
    pub gates: u32,
}

/// Distance between two gate addresses, a power of two. Four bytes, so a gate address is a valid ARM-state
/// branch target and never has bit 0 set (which would select Thumb state on interworking).
pub const GATE_STRIDE: u32 = 4;

impl GateRange {
    /// The gate index of `address`, if it is a gate of this range.
    #[must_use]
    pub const fn index_of(self, address: u32) -> Option<u32> {
        if address < self.base {
            return None;
        }
        let offset = address - self.base;
        if offset & (GATE_STRIDE - 1) != 0 || offset / GATE_STRIDE >= self.gates {
            return None;
        }
        Some(offset / GATE_STRIDE)
    }

    /// The address of gate `index`, if the range has it.
    #[must_use]
    pub const fn address_of(self, index: u32) -> Option<u32> {
        if index >= self.gates {
            return None;
        }
        Some(self.base + index * GATE_STRIDE)
    }
}

/// One interface as data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Interface {
    /// Name as the API reference writes it.
    pub name: &'static str,
    /// Methods in table order, or `None` while the order is not sourced (U-5420).
    pub methods: Option<&'static [&'static str]>,
    /// The interface whose table this one extends (its slots come first).
    pub extends: Option<&'static str>,
}

/// `IBase`: the root of every interface.
pub const IBASE: Interface = Interface {
    name: "IBase",
    methods: Some(&["AddRef", "Release"]),
    extends: None,
};

/// `IQueryInterface` (listed as `IQI` in the console's supported list).
pub const IQUERYINTERFACE: Interface = Interface {
    name: "IQueryInterface",
    methods: Some(&["AddRef", "Release", "QueryInterface"]),
    extends: Some("IBase"),
};

/// `IModule`: what the module's load function returns. The shell calls `CreateInstance` with
/// a class identifier from the module information file to obtain the applet.
pub const IMODULE: Interface = Interface {
    name: "IModule",
    methods: Some(&["AddRef", "Release", "CreateInstance", "FreeResources"]),
    extends: Some("IBase"),
};

/// `IApplet`: the application object. Every event reaches the game through `HandleEvent`
/// (event code, a 16-bit parameter, a 32-bit parameter; it answers handled or not).
pub const IAPPLET: Interface = Interface {
    name: "IApplet",
    methods: Some(&["AddRef", "Release", "HandleEvent"]),
    extends: Some("IBase"),
};

/// The tables with a sourced method order.
pub const SOURCED: &[Interface] = &[IBASE, IQUERYINTERFACE, IMODULE, IAPPLET];

/// Why a call through an interface could not be dispatched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DispatchError {
    /// The address is not a gate.
    NotAGate,
    /// The gate belongs to an interface whose method order is not transcribed (U-5420).
    OrderNotSourced,
    /// The gate's method has no implementation yet.
    NotImplemented,
}

/// The slot index of `method` in `interface`, when its order is sourced.
#[must_use]
pub fn slot_of(interface: &Interface, method: &str) -> Option<usize> {
    interface.methods?.iter().position(|m| *m == method)
}
