//! An in-memory car for testing the preset menu.

use crate::car::Car;
use std::collections::HashMap;
use vise::{Error, Result};

/// A car whose presets replace part `0x10` (its "paint") and add fixed parts.
#[derive(Debug)]
pub struct FakeCar {
    pub parts: Vec<u32>,
    pub presets: HashMap<u32, Vec<u32>>,
    pub log: Vec<String>,
    pub fail_on_apply: bool,
    pub list_broken: bool,
}

impl FakeCar {
    pub fn new(parts: &[u32]) -> Self {
        Self {
            parts: parts.to_vec(),
            presets: HashMap::new(),
            log: Vec::new(),
            fail_on_apply: false,
            list_broken: false,
        }
    }
}

impl Car for FakeCar {
    fn exists(&mut self) -> Result<bool> {
        Ok(true)
    }

    fn installed(&mut self) -> Result<Vec<u32>> {
        if self.list_broken {
            return Err(Error::Unavailable);
        }
        Ok(self.parts.clone())
    }

    fn apply_preset(&mut self, preset: u32) -> Result<()> {
        if self.fail_on_apply {
            return Err(Error::Unavailable);
        }
        self.log.push(format!("apply {preset:#x}"));
        self.parts.retain(|&p| p != 0x10);
        for &p in &self.presets[&preset] {
            if !self.parts.contains(&p) {
                self.parts.push(p);
            }
        }
        Ok(())
    }

    fn add(&mut self, item: u32) -> Result<()> {
        self.log.push(format!("add {item:#x}"));
        self.parts.push(item);
        Ok(())
    }

    fn remove(&mut self, item: u32) -> Result<()> {
        self.log.push(format!("remove {item:#x}"));
        self.parts.retain(|&p| p != item);
        Ok(())
    }
}
