//! Finds the car's bus and its supported standard PIDs (SAE J1979, service 01).
use super::{Address, AnswerKind, Bus, Engine, Outcome, ReadRequest, TransportError};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardPids {
    pub bus: Bus,
    pub bitrate: Option<u32>,
    /// Supported PIDs for every module that answered, by its reply ID.
    pub modules: BTreeMap<u32, BTreeSet<u8>>,
}

impl StandardPids {
    pub fn supports(&self, pid: u8) -> bool {
        self.modules.values().any(|m| m.contains(&pid))
    }
}

/// Tries 11-bit and 29-bit CAN at every bitrate the adapter has. `None`: no module answered.
pub fn discover(engine: &mut Engine) -> Result<Option<StandardPids>, TransportError> {
    let caps = engine.transport().capabilities().clone();
    let bitrates: Vec<Option<u32>> =
        if caps.bitrates.is_empty() { vec![None] } else { caps.bitrates.iter().copied().map(Some).collect() };
    let first = bitrates.first().copied();
    for bitrate in bitrates {
        if let Some(b) = bitrate {
            engine.transport().set_bitrate(b)?;
        }
        for bus in [Bus::Can11, Bus::Can29] {
            if bus == Bus::Can29 && !caps.can29 {
                continue;
            }
            let modules = support_masks(engine, bus)?;
            if !modules.is_empty() {
                return Ok(Some(StandardPids { bus, bitrate, modules }));
            }
        }
    }
    // Nothing answered. Go on at the usual speed, not at the last one tried.
    if let Some(Some(b)) = first {
        engine.transport().set_bitrate(b)?;
    }
    Ok(None)
}

fn support_masks(engine: &mut Engine, bus: Bus) -> Result<BTreeMap<u32, BTreeSet<u8>>, TransportError> {
    let mut modules: BTreeMap<u32, BTreeSet<u8>> = BTreeMap::new();
    for base in (0x00..=0xE0u8).step_by(0x20) {
        // Each mask says in its last bit whether the next mask exists.
        if base > 0 && !modules.values().any(|m| m.contains(&base)) {
            break;
        }
        let ask = ReadRequest::read(0x01, &[base]).expect("service 01 is a read");
        let Outcome::Answered(answers) = engine.exchange(Address::functional(bus), ask, None)? else { continue };
        for a in answers {
            if let AnswerKind::Data(d) = a.kind
                && d.len() >= 4
            {
                let pids = (0..32u8).filter(|i| d[usize::from(i / 8)] >> (7 - i % 8) & 1 == 1);
                modules.entry(a.from).or_default().extend(pids.filter_map(|i| base.checked_add(i + 1)));
            }
        }
    }
    Ok(modules)
}
