// What a profiled module counted: the statements it has run, and for each
// function the calls and its own statements, in a table the host gives it.

use super::{RunError, Runtime};
use crate::{Meta, words};
use std::sync::Arc;

/// Bytes a function's row takes: its calls, then its own statements.
const ROW: usize = 16;

impl Runtime {
    /// Give a profiled module its table, every row at nothing. A module
    /// built without counters has none to give, and a unit's is in its data.
    pub(super) fn arm_profile(&mut self) -> Result<(), RunError> {
        if !self.meta.profiled || self.meta.unit.is_some() {
            return Ok(());
        }
        let bytes = self.meta.func_names.len() * ROW;
        let at = self.alloc(u32::try_from(bytes.max(ROW)).unwrap_or(u32::MAX))?;
        self.wasm.set_global(words::PROF, at as i32);
        Ok(())
    }

    /// The statements the instance has run, wrapping: the difference across
    /// a call is what the call cost, in whichever units it ran. Nil for one
    /// built without counters.
    pub fn steps(&mut self) -> Option<i32> {
        if !self.host.borrow().counted {
            return None;
        }
        self.wasm.global(words::STEPS)
    }

    /// Each function that ran, in each unit made, as `(name, calls, own
    /// statements)`, then each engine function called, with no statements.
    pub fn function_costs(&mut self) -> Vec<(String, u64, u64)> {
        let mut costs = vec![];
        for (unit, meta) in self.profiled_units() {
            let Some(at) = self.table(unit) else {
                continue;
            };
            let bytes = self.wasm.read(at, meta.func_names.len() * ROW);
            let (rows, _) = bytes.as_chunks::<ROW>();
            costs.extend(meta.func_names.iter().zip(rows).filter_map(|(name, row)| {
                let calls = u64::from_le_bytes(row[..8].try_into().ok()?);
                let own = i64::from_le_bytes(row[8..].try_into().ok()?);
                // copy: the costs outlive the unit's metadata.
                (calls > 0).then(|| (name.clone(), calls, own.max(0).cast_unsigned()))
            }));
        }
        let host = self.host.borrow();
        costs.extend(
            // order: the profiler sums the rows by name and sorts them.
            host.engine_calls
                .iter()
                // copy: the rows outlive the tally, which goes on counting.
                .map(|(key, calls)| (key.clone(), *calls, 0)),
        );
        costs
    }

    /// Every row back to nothing.
    pub fn clear_profile(&mut self) {
        self.host.borrow_mut().engine_calls.clear();
        for (unit, meta) in self.profiled_units() {
            if let Some(at) = self.table(unit) {
                self.wasm.write(at, &vec![0; meta.func_names.len() * ROW]);
            }
        }
    }

    fn profiled_units(&self) -> Vec<(usize, Arc<Meta>)> {
        self.units
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, meta)| meta.profiled)
            .map(|(unit, meta)| (unit, Arc::clone(meta)))
            .collect()
    }

    fn table(&mut self, unit: usize) -> Option<usize> {
        let at = self.wasm.global_in(unit, words::PROF)?;
        (at != 0).then_some(at as u32 as usize)
    }
}
