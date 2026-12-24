// SPDX-License-Identifier: MPL-2.0
//! Two-level page tables \[1, sections 5.2 and 6.4]. Pure address and
//! permission rules; the walk itself, with its bus cycles and the translation
//! cache, belongs to the execution tickets.

/// Entry bit: present.
pub const PRESENT: u32 = 1 << 0;
/// Entry bit: writes allowed for level 3.
pub const WRITABLE: u32 = 1 << 1;
/// Entry bit: accessible to level 3.
pub const USER: u32 = 1 << 2;
/// Entry bit: set by the processor when the entry is used.
pub const ACCESSED: u32 = 1 << 5;
/// Page table entry bit: set by the processor on a write to the page.
pub const DIRTY: u32 = 1 << 6;
/// Physical address part of an entry and of `CR3`.
pub const FRAME: u32 = 0xffff_f000;

/// Page fault error code bit: protection violation (clear: page not present).
pub const FAULT_PROTECTION: u16 = 1 << 0;
/// Page fault error code bit: the access was a write.
pub const FAULT_WRITE: u16 = 1 << 1;
/// Page fault error code bit: the access had the rights of level 3.
pub const FAULT_USER: u16 = 1 << 2;

/// A memory access as the page rules see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    /// Write or read-modify-write.
    pub write: bool,
    /// Made with the rights of level 3. This is not always the current level:
    /// references to descriptor tables and task state segments, and to the
    /// inner stack while a call or interrupt changes level, count as level 0
    /// \[1, section 6.4.3].
    pub user: bool,
}

impl Access {
    const fn code(self) -> u16 {
        (if self.write { FAULT_WRITE } else { 0 }) | (if self.user { FAULT_USER } else { 0 })
    }
}

/// Physical address of the directory entry for a linear address.
#[must_use]
pub const fn directory_entry(cr3: u32, linear: u32) -> u32 {
    (cr3 & FRAME) | ((linear >> 22) << 2)
}

/// Physical address of the table entry for a linear address.
#[must_use]
pub const fn table_entry(directory: u32, linear: u32) -> u32 {
    (directory & FRAME) | (((linear >> 12) & 0x3ff) << 2)
}

/// Physical address of a linear address inside its page.
#[must_use]
pub const fn physical(table: u32, linear: u32) -> u32 {
    (table & FRAME) | (linear & !FRAME)
}

/// Check that an entry is present, before its other bits are used.
///
/// # Errors
///
/// The page fault error code.
pub const fn present(entry: u32, access: Access) -> Result<(), u16> {
    if entry & PRESENT != 0 {
        Ok(())
    } else {
        Err(access.code())
    }
}

/// Check the permissions of two present entries. The stricter level wins.
/// Levels 0-2 may read and write every page: the 80386 has no write
/// protection for them.
///
/// # Errors
///
/// The page fault error code.
pub const fn permission(directory: u32, table: u32, access: Access) -> Result<(), u16> {
    let both = directory & table;
    let allowed = !access.user || (both & USER != 0 && (!access.write || both & WRITABLE != 0));
    if allowed {
        Ok(())
    } else {
        Err(access.code() | FAULT_PROTECTION)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ: Access = Access {
        write: false,
        user: true,
    };
    const WRITE: Access = Access {
        write: true,
        user: true,
    };

    #[test]
    fn address_split() {
        let linear = 0x1234_5678;
        assert_eq!(directory_entry(0x0010_0fff, linear), 0x0010_0120);
        assert_eq!(table_entry(0x0020_0067, linear), 0x0020_0d14);
        assert_eq!(physical(0x00c0_0067, linear), 0x00c0_0678);
    }

    #[test]
    fn stricter_level_wins() {
        let all = PRESENT | WRITABLE | USER;
        assert_eq!(permission(all, all, WRITE), Ok(()));
        assert_eq!(permission(all, all & !WRITABLE, READ), Ok(()));
        assert_eq!(permission(all, all & !WRITABLE, WRITE), Err(7));
        assert_eq!(permission(all & !USER, all, READ), Err(5));
    }

    #[test]
    fn supervisor_ignores_the_bits() {
        let access = Access {
            write: true,
            user: false,
        };
        assert_eq!(permission(PRESENT, PRESENT, access), Ok(()));
        assert_eq!(present(0, access), Err(FAULT_WRITE));
    }
}
