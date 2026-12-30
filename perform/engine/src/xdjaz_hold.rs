//! Release ledger for momentary physical controls on the AlphaTheta XDJ-AZ.
//!
//! Keyed by [`PhysSlot`] so a held control always emits its matching release command even if
//! SHIFT, pad mode, or deck layer (`1<->3`, `2<->4`) changed while it was held.

use std::collections::BTreeMap;

use crate::command::Command;
use crate::xdjaz_spec::PhysSlot;

/// Deterministic ordering wrapper around [`PhysSlot`] for stable release emission order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct SlotKey(u8, u8, u8);

impl SlotKey {
    fn from_slot(slot: PhysSlot) -> Self {
        match slot {
            PhysSlot::JogTouch(d) => Self(0, d, 0),
            PhysSlot::ShiftJogTouch(d) => Self(1, d, 0),
            PhysSlot::Cue(d) => Self(2, d, 0),
            PhysSlot::Shift(d) => Self(3, d, 0),
            PhysSlot::Hotcue { deck, index } => Self(4, deck, index),
            PhysSlot::FxPad { deck, slot } => Self(5, deck, slot),
            PhysSlot::BuildHold(d) => Self(6, d, 0),
            PhysSlot::SamplerPad { deck, slot } => Self(7, deck, slot),
        }
    }
}

#[derive(Default)]
pub struct HoldLedger {
    active: BTreeMap<SlotKey, (PhysSlot, Command)>,
}

impl HoldLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a new hold in `slot`. If that slot already had an unreleased hold, returns its
    /// release command so callers never leak a stuck gate/touch/effect.
    pub fn press(&mut self, slot: PhysSlot, release: Command) -> Option<Command> {
        let key = SlotKey::from_slot(slot);
        self.active.insert(key, (slot, release)).map(|(_, prev)| prev)
    }

    /// Release the hold currently stored in `slot`, if any.
    pub fn release(&mut self, slot: PhysSlot) -> Option<Command> {
        let key = SlotKey::from_slot(slot);
        self.active.remove(&key).map(|(_, cmd)| cmd)
    }

    /// Check whether `slot` currently holds an unreleased command.
    pub fn is_held(&self, slot: PhysSlot) -> bool {
        let key = SlotKey::from_slot(slot);
        self.active.contains_key(&key)
    }

    /// Remove and return release commands for every held slot matching `pred`.
    pub fn release_matching(&mut self, mut pred: impl FnMut(&PhysSlot) -> bool) -> Vec<Command> {
        let keys: Vec<SlotKey> = self
            .active
            .iter()
            .filter_map(|(&k, (slot, _))| pred(slot).then_some(k))
            .collect();
        keys.into_iter()
            .filter_map(|k| self.active.remove(&k).map(|(_, cmd)| cmd))
            .collect()
    }

    /// Drain every active hold and return all pending release commands.
    pub fn release_all(&mut self) -> Vec<Command> {
        let drained = std::mem::take(&mut self.active);
        drained.into_values().map(|(_, cmd)| cmd).collect()
    }

    /// Clear without emitting commands (used only on full connection reset after `let_go`).
    pub fn clear(&mut self) {
        self.active.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::HotcueAction;

    #[test]
    fn separates_jog_touch_from_shift_jog_touch() {
        let mut ledger = HoldLedger::new();
        let rel = Command::JogTouch { deck: 0, down: false };
        assert_eq!(ledger.press(PhysSlot::JogTouch(0), rel), None);
        assert!(ledger.is_held(PhysSlot::JogTouch(0)));
        assert!(!ledger.is_held(PhysSlot::ShiftJogTouch(0)));
        assert_eq!(ledger.release(PhysSlot::ShiftJogTouch(0)), None);
        assert_eq!(ledger.release(PhysSlot::JogTouch(0)), Some(rel));
    }

    #[test]
    fn releases_matching_hotcue_holds_on_mode_or_layer_switch() {
        let mut ledger = HoldLedger::new();
        let hc0 = Command::Hotcue { deck: 0, index: 0, action: HotcueAction::Release, seconds: None };
        let hc2 = Command::Hotcue { deck: 2, index: 1, action: HotcueAction::Release, seconds: None };
        let fx1 = Command::FxPad { unit: 2, deck: 1, kind: crate::fx::FxKind::Echo, beats: 0.5, part: 0, down: false };
        assert_eq!(ledger.press(PhysSlot::Hotcue { deck: 0, index: 0 }, hc0), None);
        assert_eq!(ledger.press(PhysSlot::Hotcue { deck: 2, index: 1 }, hc2), None);
        assert_eq!(ledger.press(PhysSlot::FxPad { deck: 1, slot: 0 }, fx1), None);

        let released = ledger.release_matching(|s| matches!(s, PhysSlot::Hotcue { deck: 0, .. }));
        assert_eq!(released, vec![hc0]);
        assert!(ledger.is_held(PhysSlot::Hotcue { deck: 2, index: 1 }));
        assert!(ledger.is_held(PhysSlot::FxPad { deck: 1, slot: 0 }));

        let rest = ledger.release_all();
        assert_eq!(rest, vec![hc2, fx1]);
    }
}
