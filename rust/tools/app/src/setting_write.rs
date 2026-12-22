//! 能真正读回的 Windows 设置的写入事务：读原值、写入、读回，不符就写回原值。
#![cfg_attr(not(windows), allow(dead_code))]

/// 写入后最多读回的次数。
pub const READBACK_POLLS: u32 = 10;

#[derive(Debug, PartialEq)]
pub enum SettingError {
    /// 没有写入，或写入后已确认恢复原值。
    Failed(String),
    /// 原值没有恢复，当前值未知。
    RollbackFailed(String),
}

/// 成功时返回原值。
pub fn apply<T: PartialEq + Clone + std::fmt::Debug>(
    requested: &T,
    read: &mut dyn FnMut() -> Result<T, String>,
    write: &mut dyn FnMut(&T) -> Result<(), String>,
    sleep: &mut dyn FnMut(),
) -> Result<T, SettingError> {
    let previous = read().map_err(SettingError::Failed)?;
    if previous == *requested {
        return Err(SettingError::Failed(format!("already {requested:?}")));
    }
    let mut confirmed = |target: &T| {
        write(target)?;
        let mut last = Err(String::from("no readback"));
        for _ in 0..READBACK_POLLS {
            last = read();
            if last.as_ref() == Ok(target) {
                return Ok(());
            }
            sleep();
        }
        Err(format!("read back {last:?} instead of {target:?}"))
    };
    let Err(error) = confirmed(requested) else {
        return Ok(previous);
    };
    match confirmed(&previous) {
        Ok(()) => Err(SettingError::Failed(format!(
            "{error}; {previous:?} was restored"
        ))),
        Err(rollback) => Err(SettingError::RollbackFailed(format!(
            "{error}; rollback failed: {rollback}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// `accept(目标)` 决定写入是否生效；`status` 决定写入是否报错。
    fn run(
        requested: i32,
        accept: fn(i32) -> bool,
        status: fn(i32) -> Result<(), String>,
    ) -> (Result<i32, SettingError>, i32, Vec<i32>) {
        let value = RefCell::new(120);
        let writes = RefCell::new(vec![]);
        let result = apply(
            &requested,
            &mut || Ok(*value.borrow()),
            &mut |target| {
                writes.borrow_mut().push(*target);
                if accept(*target) {
                    *value.borrow_mut() = *target;
                }
                status(*target)
            },
            &mut || {},
        );
        (result, value.into_inner(), writes.into_inner())
    }

    #[test]
    fn confirmed_write_returns_the_previous_value() {
        assert_eq!(run(60, |_| true, |_| Ok(())), (Ok(120), 60, vec![60]));
    }

    #[test]
    fn same_value_writes_nothing() {
        let (result, _, writes) = run(120, |_| true, |_| Ok(()));
        assert!(matches!(result, Err(SettingError::Failed(_))));
        assert!(writes.is_empty());
    }

    #[test]
    fn mismatch_or_error_restores_the_previous_value() {
        let (result, value, writes) = run(60, |v| v == 120, |_| Ok(()));
        assert!(matches!(result, Err(SettingError::Failed(_))));
        assert_eq!((value, writes), (120, vec![60, 120]));
        let refuse = |v| if v == 60 { Err("no".into()) } else { Ok(()) };
        let (result, value, writes) = run(60, |_| true, refuse);
        assert!(matches!(result, Err(SettingError::Failed(_))));
        assert_eq!((value, writes), (120, vec![60, 120]));
    }

    #[test]
    fn failed_rollback_is_reported() {
        let refuse = |v| {
            if v == 120 {
                Err("no".into())
            } else {
                Err("x".into())
            }
        };
        let (result, ..) = run(60, |v| v == 60, refuse);
        assert!(matches!(result, Err(SettingError::RollbackFailed(_))));
    }
}
