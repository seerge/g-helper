//! 改动记录和撤销。

use super::Change;
use crate::control::{Action, Undo};

/// 不是任何模式的编号。
const REMOVED: i32 = -1;

struct Entry {
    change: Change,
    /// 撤销动作，以及改动时的模式。
    undo: Option<(Action, i32)>,
}

impl Entry {
    /// 现在能不能撤销：模式自己的设置要先回到改动时的模式。
    fn undo(&self, mode: i32) -> Option<Action> {
        let (action, changed_in) = self.undo?;
        (!action.of_mode() || changed_in == mode).then_some(action)
    }
}

/// 旧的在前。
#[derive(Default)]
pub(super) struct Changes(Vec<Entry>);

impl Changes {
    /// 记下在 `mode` 里做的一次改动。同一项设置只有最近一次改变可以撤销；每个模式各算各的。
    /// `mode` 为 None：写的时候那个模式删掉了，它自己的设置也就没有了，与别的模式无关。
    pub fn push(&mut self, change: Change, undo: Undo, mode: Option<i32>) {
        let mode = mode.unwrap_or(REMOVED);
        let undo = match undo {
            Undo::To(action) => Some((action, mode)),
            Undo::Never => None,
            Undo::AsBefore => return self.0.push(Entry { change, undo: None }),
        };
        for entry in &mut self.0 {
            if entry.change.what == change.what && entry.undo(mode).is_some() {
                entry.undo = None;
            }
        }
        self.0.push(Entry { change, undo });
    }

    pub fn undone(&mut self, index: usize) {
        if let Some(entry) = self.0.get_mut(index) {
            entry.change.state = 2;
            entry.undo = None;
        }
    }

    /// 这个模式删掉了。编号会被下一个新模式用上，指向它的撤销不再有效。
    pub fn forget_mode(&mut self, mode: i32) {
        for entry in &mut self.0 {
            if entry.undo.is_some_and(|(action, changed_in)| {
                action == Action::PerformanceMode(mode) || action.of_mode() && changed_in == mode
            }) {
                entry.undo = None;
            }
        }
    }

    /// 界面上的一行，新的在前。
    pub fn undo(&self, row: usize, mode: i32) -> Option<(usize, Action)> {
        let index = self.0.len().checked_sub(row + 1)?;
        Some((index, self.0[index].undo(mode)?))
    }

    pub fn rows(&self, mode: i32) -> Vec<Change> {
        let row = |entry: &Entry| Change {
            undoable: entry.undo(mode).is_some(),
            ..entry.change.clone()
        };
        self.0.iter().rev().map(row).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SILENT: i32 = 2;
    const TURBO: i32 = 1;
    const CUSTOM: i32 = 3;

    fn limit(watts: i32) -> Action {
        Action::PowerLimits((watts, watts), Some(watts))
    }

    fn done(changes: &mut Changes, what: &str, undo: Action, mode: impl Into<Option<i32>>) {
        let change = Change {
            what: what.into(),
            ..Change::default()
        };
        changes.push(change, Undo::To(undo), mode.into());
    }

    fn undoable(changes: &Changes, mode: i32) -> Vec<bool> {
        let rows = changes.rows(mode).into_iter();
        rows.map(|row| row.undoable).collect()
    }

    #[test]
    fn only_the_latest_change_of_a_setting_can_be_undone() {
        let mut changes = Changes::default();
        done(&mut changes, "limit", limit(40), SILENT);
        done(&mut changes, "charge", Action::ChargeLimit(80), SILENT);
        done(&mut changes, "limit", limit(90), SILENT);
        assert_eq!(undoable(&changes, SILENT), [true, true, false]);
        assert_eq!(changes.undo(0, SILENT), Some((2, limit(90))));
        assert_eq!(changes.undo(2, SILENT), None);
        assert_eq!(changes.undo(3, SILENT), None);

        // 撤销过的一行不能再撤销，哪怕后来又有别的改动。
        changes.undone(2);
        done(&mut changes, "charge", Action::ChargeLimit(60), SILENT);
        assert_eq!(undoable(&changes, SILENT), [true, false, false, false]);
        assert_eq!(changes.rows(SILENT)[1].state, 2);

        // 没有写成的，或者把同样的值再写一次，都列出来，但不影响前一次。
        for state in [1, 0] {
            let same = Change {
                what: "charge".into(),
                state,
                ..Change::default()
            };
            changes.push(same, Undo::AsBefore, Some(SILENT));
        }
        assert_eq!(
            undoable(&changes, SILENT),
            [false, false, true, false, false, false]
        );
        // 不能撤销的改变，让更早的也不能撤销。
        let changed = Change {
            what: "charge".into(),
            ..Change::default()
        };
        changes.push(changed, Undo::Never, Some(SILENT));
        assert_eq!(undoable(&changes, SILENT), [false; 7]);
    }

    #[test]
    fn only_the_latest_change_of_the_mode_can_be_undone() {
        let mut changes = Changes::default();
        done(&mut changes, "mode", Action::PerformanceMode(TURBO), SILENT);
        done(&mut changes, "mode", Action::PerformanceMode(SILENT), TURBO);
        assert_eq!(undoable(&changes, TURBO), [true, false]);
        assert_eq!(undoable(&changes, SILENT), [true, false]);
    }

    #[test]
    fn undo_waits_for_the_mode_that_was_changed() {
        let mut changes = Changes::default();
        done(&mut changes, "limit", limit(40), SILENT);
        done(&mut changes, "charge", Action::ChargeLimit(80), SILENT);
        assert_eq!(undoable(&changes, TURBO), [true, false]);
        assert_eq!(changes.undo(1, TURBO), None);

        // 另一个模式的同一项设置不影响它。
        done(&mut changes, "limit", limit(120), TURBO);
        assert_eq!(undoable(&changes, TURBO), [true, true, false]);
        assert_eq!(undoable(&changes, SILENT), [false, true, true]);
        assert_eq!(changes.undo(2, SILENT), Some((0, limit(40))));
    }

    #[test]
    fn a_change_of_a_mode_removed_meanwhile_cannot_be_undone() {
        let mut changes = Changes::default();
        done(&mut changes, "limit", limit(40), SILENT);
        done(&mut changes, "limit", limit(90), None::<i32>);
        done(&mut changes, "charge", Action::ChargeLimit(80), None::<i32>);
        // 别的模式同一项设置的撤销还在。
        assert_eq!(undoable(&changes, SILENT), [true, false, true]);
        assert_eq!(undoable(&changes, CUSTOM), [true, false, false]);
    }

    #[test]
    fn a_removed_mode_takes_its_undos_along() {
        let mut changes = Changes::default();
        done(
            &mut changes,
            "mode",
            Action::PerformanceMode(SILENT),
            CUSTOM,
        );
        done(&mut changes, "limit", limit(40), CUSTOM);
        done(&mut changes, "charge", Action::ChargeLimit(80), CUSTOM);
        done(
            &mut changes,
            "back",
            Action::PerformanceMode(CUSTOM),
            SILENT,
        );
        changes.forget_mode(CUSTOM);
        // 下一个新模式用同一个编号。
        assert_eq!(undoable(&changes, CUSTOM), [false, true, false, true]);
    }
}
