// SPDX-License-Identifier: MPL-2.0
//! Port-owned regions. A region id is scoped to the open process.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::{NativeBridge, header_only, invalid, number, text};
use crate::{
    Result, ToolError,
    args::{self, Address, Args},
};

pub(crate) struct Region {
    pub id: u64,
    pub name: String,
    size: u64,
    writable: bool,
}

impl Region {
    pub fn describe(&self, prefix: &str) -> Value {
        json!({"handle": format!("{prefix}{}",self.id), "id":self.id, "name":self.name,
            "size":self.size, "writable":self.writable, "bus_address":null, "cpu":null})
    }
}

impl NativeBridge {
    pub fn regions(&mut self) -> Result<Vec<Region>> {
        self.require("memory")?;
        self.rpc
            .call(&json!({"cmd":"list_regions"}), vec![], |reply| {
                let header = header_only(reply)?;
                let list = header["regions"]
                    .as_array()
                    .ok_or_else(|| invalid("regions"))?;
                let mut ids = BTreeSet::new();
                let mut names = BTreeSet::new();
                list.iter()
                    .map(|region| {
                        let id = number(region, "id")?;
                        let name = text(region, "name")?;
                        let key = name.to_ascii_lowercase();
                        if key.starts_with("mem-session-") || !ids.insert(id) || !names.insert(key)
                        {
                            return Err(invalid("duplicate or reserved region"));
                        }
                        Ok(Region {
                            id,
                            name: name.to_owned(),
                            size: number(region, "size")?,
                            writable: region["writable"]
                                .as_bool()
                                .ok_or_else(|| invalid("writable"))?,
                        })
                    })
                    .collect()
            })
    }

    pub fn range(
        &mut self,
        args: &Args,
        prefix: &str,
        address: &Address,
        len: u64,
        write: bool,
    ) -> Result<(Region, u64)> {
        self.require("memory")?;
        if args.has("cpu") {
            return Err(ToolError::new("Native memory has no CPU address space."));
        }
        let offset = match address {
            Address::Number(n) => *n,
            Address::Text(s) => {
                let s = s.trim();
                args::parse_number(s)
                    .filter(|_| s.starts_with("0x") || s.starts_with("0X") || s.starts_with('$'))
                    .ok_or_else(|| ToolError::new("Give a numeric or hexadecimal native offset."))?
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
            .ok_or_else(|| {
                ToolError::new("Choose a native region id, name or handle from mem.spaces.")
            })?;
        if write && !region.writable {
            return Err(ToolError(format!("{} is read-only.", region.name)));
        }
        if offset.checked_add(len).is_none_or(|end| end > region.size) {
            return Err(ToolError(format!("The range exceeds {}.", region.name)));
        }
        Ok((region, offset))
    }

    pub fn read(&mut self, id: u64, offset: u64, len: u64) -> Result<Vec<u8>> {
        self.rpc.call(
            &json!({"cmd":"read_mem","region":id,"offset":offset,"len":len}),
            vec![],
            |reply| {
                if reply.binary.len() as u64 != len {
                    return Err(invalid("read_mem length"));
                }
                Ok(reply.binary)
            },
        )
    }

    pub fn write(&mut self, id: u64, offset: u64, bytes: Vec<u8>) -> Result<()> {
        self.rpc.call(
            &json!({"cmd":"write_mem","region":id,"offset":offset}),
            bytes,
            header_only,
        )?;
        Ok(())
    }
}
