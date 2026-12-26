// SPDX-License-Identifier: MPL-2.0
//! Memory exposed as named regions by machines without a CPU debugger.

use serde_json::{Value, json};

use crate::{
    Result, ToolError,
    args::{self, Address, Args},
};

/// One named byte slice, addressed from offset zero within a session.
pub struct Region {
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub writable: bool,
}

impl Region {
    pub(crate) fn describe(&self, prefix: &str) -> Value {
        json!({"handle": format!("{prefix}{}",self.id), "id":self.id, "name":self.name,
            "size":self.size, "writable":self.writable, "bus_address":null, "cpu":null})
    }
}

/// Raw regions available at the current frame boundary.
pub trait RegionMemory {
    /// # Errors
    /// The machine could not describe its regions.
    fn regions(&mut self) -> Result<Vec<Region>>;

    /// # Errors
    /// The region or requested byte range is unavailable.
    fn read(&mut self, id: u64, offset: u64, len: u64) -> Result<Vec<u8>>;

    /// # Errors
    /// The machine refused the write. Regions are read-only by default.
    fn write(&mut self, _id: u64, _offset: u64, _bytes: Vec<u8>) -> Result<()> {
        Err(ToolError::new("This memory is read-only."))
    }
}

impl dyn RegionMemory + '_ {
    pub(crate) fn range(
        &mut self,
        args: &Args,
        prefix: &str,
        address: &Address,
        len: u64,
        write: bool,
    ) -> Result<(Region, u64)> {
        if args.has("cpu") {
            return Err(ToolError::new("A memory region has no CPU address space."));
        }
        let offset = match address {
            Address::Number(n) => *n,
            Address::Text(s) => {
                let s = s.trim();
                args::parse_number(s)
                    .filter(|_| s.starts_with("0x") || s.starts_with("0X") || s.starts_with('$'))
                    .ok_or_else(|| ToolError::new("Give a numeric or hexadecimal region offset."))?
            }
        };
        let selector = args.any("region").or_else(|| args.any("memory"));
        let regions = self.regions()?;
        let single = regions.len() == 1;
        let region = regions
            .into_iter()
            .find(|r| match selector {
                None => single,
                Some(Value::String(s)) => {
                    r.name.eq_ignore_ascii_case(s) || s == &format!("{prefix}{}", r.id)
                }
                Some(value) => value.as_u64() == Some(r.id),
            })
            .ok_or_else(|| ToolError::new("Choose a region id, name or handle from mem.spaces."))?;
        if write && !region.writable {
            return Err(ToolError(format!("{} is read-only.", region.name)));
        }
        if offset.checked_add(len).is_none_or(|end| end > region.size) {
            return Err(ToolError(format!("The range exceeds {}.", region.name)));
        }
        Ok((region, offset))
    }
}
