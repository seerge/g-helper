//! 改动排队写入的次序。这里只决定下一个写谁，不碰界面和硬件，所以能单独测试。
//! 一次只写一项；同一项设置最多排一个，后来的取代先来的。

use super::{Auto, Busy, Question, View};
use crate::control::Action;

/// 一次改动请求。
#[derive(Clone, Copy)]
pub(super) struct Request {
    /// 从哪个窗口点的；None 为快捷键或自动套用，失败只记日志。
    pub view: Option<View>,
    pub action: Action,
    /// 提出时的模式，由 `Queue::place` 填上。开始写以后才删掉那个模式时变回 None。
    pub mode: Option<i32>,
    /// 用户手动选择了固定值，同时关闭对应的自动切换。
    pub ends_auto: Option<Auto>,
    /// 成功后标记为已撤销的记录。
    pub undoes: Option<usize>,
    /// 写入之前要先问的问题。
    pub asks: Option<Question>,
}

impl Request {
    pub fn new(view: Option<View>, action: Action) -> Self {
        Self {
            view,
            action,
            mode: None,
            ends_auto: None,
            undoes: None,
            asks: Question::before(action),
        }
    }

    /// 改的是同一项设置：后来的取代还在排队的。
    fn replaces(&self, other: &Self) -> bool {
        use std::mem::discriminant;
        match (self.action, other.action) {
            (Action::Plan(one, _), Action::Plan(two, _)) => one == two,
            (Action::Extra(one, _), Action::Extra(two, _)) => one == two,
            (Action::Keyboard(one), Action::Keyboard(two)) => {
                discriminant(&one) == discriminant(&two)
            }
            (Action::Option(one), Action::Option(two)) => discriminant(&one) == discriminant(&two),
            (one, two) => discriminant(&one) == discriminant(&two),
        }
    }

    /// 要等几秒以上的写入在哪一处显示进度；那里的按钮这时停用。
    fn busy(&self) -> Busy {
        match self.action {
            Action::GpuEco(_) | Action::GpuMux(_) | Action::XgMobile(_) => Busy::Gpu,
            Action::CalibrateFans => Busy::Fans,
            Action::AsusServices(_) => Busy::Services,
            _ => Busy::None,
        }
    }
}

/// 提出一个请求以后该做什么。
pub(super) enum Turn {
    /// 没有别的在写：现在就写，用 `Queue::start` 记下。
    Now(Request),
    /// 排在后面。
    Later,
    /// 排队时换了模式：这是给原来那个模式的，不能写进现在的。
    Stale,
}

#[derive(Default)]
pub(super) struct Queue {
    writing: Option<Request>,
    /// 旧的在前。
    waiting: Vec<Request>,
}

impl Queue {
    pub fn place(&mut self, mut request: Request, mode: i32) -> Turn {
        if *request.mode.get_or_insert(mode) != mode && request.action.of_mode() {
            return Turn::Stale;
        }
        self.waiting.retain(|waiting| !request.replaces(waiting));
        if self.writing.is_none() {
            return Turn::Now(request);
        }
        self.waiting.push(request);
        Turn::Later
    }

    /// 问题已经回答“是”，但正在写别的：排进去，不再问。
    pub fn answered(&mut self, request: Request) {
        self.waiting.retain(|waiting| !request.replaces(waiting));
        self.waiting.push(Request {
            asks: None,
            ..request
        });
    }

    pub fn start(&mut self, request: Request) {
        debug_assert!(self.writing.is_none(), "一次只写一项");
        self.writing = Some(request);
    }

    /// 写完了，返回写的那一项。
    pub fn finish(&mut self) -> Option<Request> {
        self.writing.take()
    }

    /// 取出下一个要提出的。`asking`：有问题还没回答，这时跳过也要问的，不挡住别的。
    pub fn next(&mut self, asking: bool) -> Option<Request> {
        if self.writing.is_some() {
            return None;
        }
        let mut waiting = self.waiting.iter();
        let index = waiting.position(|request| !asking || request.asks.is_none())?;
        Some(self.waiting.remove(index))
    }

    pub fn writing(&self) -> Option<Action> {
        self.writing.map(|request| request.action)
    }

    pub fn busy(&self) -> Busy {
        self.writing.as_ref().map_or(Busy::None, Request::busy)
    }

    /// 同类改动里最新的、还没写完的值；给 `mode` 以外的模式的不算。
    pub fn newest<T>(&self, mode: i32, pick: impl Fn(Action) -> Option<T>) -> Option<T> {
        let asked = self.waiting.iter().rev().chain(&self.writing);
        asked
            .filter(|request| request.mode == Some(mode) || !request.action.of_mode())
            .find_map(|request| pick(request.action))
    }

    /// 删掉了一个模式：给它的不再写。编号会给下一个新模式用，正在写的这一项不能再撤销。
    pub fn forget_mode(&mut self, mode: i32) {
        self.waiting
            .retain(|waiting| waiting.mode != Some(mode) || !waiting.action.of_mode());
        if let Some(writing) = &mut self.writing {
            writing.mode = writing.mode.filter(|asked| *asked != mode);
        }
    }

    /// 要退出了：排着队的都不写。
    pub fn clear(&mut self) {
        self.waiting.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SILENT: i32 = 2;
    const CUSTOM: i32 = 3;

    fn charge(limit: i32) -> Request {
        Request::new(None, Action::ChargeLimit(limit))
    }

    fn power(watts: i32) -> Request {
        Request::new(None, Action::PowerLimits((watts, watts), None))
    }

    /// 独显直连：写之前要问。
    fn mux() -> Request {
        Request::new(None, Action::GpuMux(2))
    }

    /// 与 `Core::propose` 和 `Core::start` 相同：轮到了就开始写。
    fn propose(queue: &mut Queue, request: Request, mode: i32) -> &'static str {
        match queue.place(request, mode) {
            Turn::Now(request) => {
                queue.start(request);
                "now"
            }
            Turn::Later => "later",
            Turn::Stale => "stale",
        }
    }

    /// 写完手上的，再依次写排着的，直到没有。
    fn drain(queue: &mut Queue, mode: i32) -> Vec<Action> {
        let mut written = Vec::new();
        loop {
            written.extend(queue.finish().map(|request| request.action));
            let Some(request) = queue.next(false) else {
                return written;
            };
            propose(queue, request, mode);
        }
    }

    #[test]
    fn the_latest_value_of_each_setting_is_written_last() {
        let mut queue = Queue::default();
        assert_eq!(propose(&mut queue, charge(60), 0), "now");
        for request in [charge(70), power(40), charge(80), power(50)] {
            assert_eq!(propose(&mut queue, request, 0), "later");
        }
        assert_eq!(
            drain(&mut queue, 0),
            [60, 80]
                .map(Action::ChargeLimit)
                .into_iter()
                .chain([power(50).action])
                .collect::<Vec<_>>()
        );
        assert!(queue.writing().is_none());
    }

    /// 没有别的在写而还有排着的：同一项的新值先写了，旧值就不能再写。
    #[test]
    fn an_older_value_is_never_written_after_a_newer_one() {
        let mut queue = Queue::default();
        propose(&mut queue, power(40), 0);
        propose(&mut queue, charge(60), 0);
        queue.finish();
        assert_eq!(propose(&mut queue, charge(80), 0), "now");
        assert_eq!(drain(&mut queue, 0), [Action::ChargeLimit(80)]);
    }

    #[test]
    fn a_question_does_not_hold_up_the_others() {
        let mut queue = Queue::default();
        propose(&mut queue, power(40), 0);
        propose(&mut queue, mux(), 0);
        propose(&mut queue, charge(60), 0);
        queue.finish();
        // 问题还没回答。
        let next = queue.next(true).unwrap();
        assert_eq!(next.action, Action::ChargeLimit(60));
        propose(&mut queue, next, 0);
        // 这时回答“是”：排着，不再问。
        queue.answered(mux());
        queue.finish();
        assert!(queue.next(true).is_some_and(|next| next.asks.is_none()));
        assert!(queue.next(false).is_none());
    }

    #[test]
    fn a_change_never_reaches_another_mode() {
        let mut queue = Queue::default();
        propose(&mut queue, charge(60), 0);
        propose(&mut queue, power(40), 0);
        propose(&mut queue, charge(80), 0);
        queue.finish();
        // 排队时换到了安静模式。
        let next = queue.next(false).unwrap();
        assert_eq!(propose(&mut queue, next, SILENT), "stale");
        assert_eq!(drain(&mut queue, SILENT), [Action::ChargeLimit(80)]);
    }

    #[test]
    fn the_newest_value_is_the_one_shown() {
        let mut queue = Queue::default();
        let limit = |action| match action {
            Action::PowerLimits((total, _), _) => Some(total),
            _ => None,
        };
        propose(&mut queue, power(40), 0);
        assert_eq!(queue.newest(0, limit), Some(40));
        propose(&mut queue, power(50), 0);
        propose(&mut queue, charge(60), 0);
        assert_eq!(queue.newest(0, limit), Some(50));
        assert_eq!(queue.newest(SILENT, limit), None);
        let charge = |action| matches!(action, Action::ChargeLimit(_)).then_some(());
        assert!(queue.newest(SILENT, charge).is_some());
        // 退出：手上的写完，排着的不写。
        queue.clear();
        assert_eq!(drain(&mut queue, 0), [power(40).action]);
    }

    #[test]
    fn a_removed_mode_takes_its_changes_along() {
        let mut queue = Queue::default();
        propose(&mut queue, power(40), CUSTOM);
        propose(&mut queue, power(50), CUSTOM);
        propose(&mut queue, charge(60), CUSTOM);
        queue.forget_mode(CUSTOM);
        // 下一个新模式用同一个编号。
        assert!(queue.finish().is_some_and(|written| written.mode.is_none()));
        assert_eq!(drain(&mut queue, CUSTOM), [Action::ChargeLimit(60)]);
    }

    #[test]
    fn different_settings_do_not_replace_each_other() {
        use crate::keyboard_light::KeyboardLight;
        let mut queue = Queue::default();
        propose(&mut queue, charge(60), 0);
        let light = |light| Request::new(None, Action::Keyboard(light));
        for request in [
            light(KeyboardLight::Level(1)),
            light(KeyboardLight::Speed(1)),
            light(KeyboardLight::Level(3)),
        ] {
            propose(&mut queue, request, 0);
        }
        queue.finish();
        assert_eq!(
            drain(&mut queue, 0),
            [KeyboardLight::Speed(1), KeyboardLight::Level(3)].map(Action::Keyboard)
        );
    }
}
