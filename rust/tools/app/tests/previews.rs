//! 用每一种语言把 `preview.slint` 的每个画面画一次。
//! 崩溃或 Slint 报错（例如读不懂的路径）就失败；画面只在内存里，不需要桌面。
//! 要看图时设 `PREVIEWS_TO=<文件夹>`，写成 PPM；`PREVIEWS_FROM=<文件夹>` 改用别的版本的 `ui` 和 `lang`。
#![cfg(not(windows))]

use i_slint_core::accessibility::AccessibleStringProperty;
use i_slint_core::item_tree::ItemRc;
use i_slint_core::items::AccessibleRole;
use i_slint_core::window::WindowInner;
use slint::platform::software_renderer::SoftwareRenderer;
use slint::platform::{
    Key, Platform, PointerEventButton, Renderer, WindowAdapter, WindowEvent, WindowProperties,
};
use slint::{
    LogicalPosition, Model, PhysicalSize, PlatformError, SharedString, VecModel, Window, WindowSize,
};
use slint_interpreter::{
    CompilationResult, Compiler, ComponentDefinition, ComponentHandle, ComponentInstance,
    DefaultTranslationContext, DiagnosticLevel, Struct, Value,
};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

thread_local! {
    static MESSAGES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// 开始以来的毫秒数，只由测试推进。
    static CLOCK: Cell<u64> = const { Cell::new(0) };
}

struct Memory;

impl Platform for Memory {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(Rc::new_cyclic(|this| Canvas {
            window: Window::new(this.clone() as _),
            size: Cell::default(),
            renderer: SoftwareRenderer::new(),
        }))
    }

    fn debug_log(&self, arguments: std::fmt::Arguments) {
        MESSAGES.with_borrow_mut(|messages| messages.push(arguments.to_string()));
    }

    fn duration_since_start(&self) -> Duration {
        Duration::from_millis(CLOCK.get())
    }
}

/// 尺寸取窗口想要的尺寸。
struct Canvas {
    window: Window,
    size: Cell<PhysicalSize>,
    renderer: SoftwareRenderer,
}

impl WindowAdapter for Canvas {
    fn window(&self) -> &Window {
        &self.window
    }

    fn renderer(&self) -> &dyn Renderer {
        &self.renderer
    }

    fn size(&self) -> PhysicalSize {
        self.size.get()
    }

    fn set_size(&self, size: WindowSize) {
        let scale = self.window.scale_factor();
        self.size.set(size.to_physical(scale));
        let size = size.to_logical(scale);
        self.window.dispatch_event(WindowEvent::Resized { size });
    }

    fn update_window_properties(&self, properties: WindowProperties<'_>) {
        if self.size.get().width == 0 {
            self.set_size(properties.layout_constraints().preferred.into());
        }
    }
}

fn ready<T>(future: impl Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("只读本地文件，不应该等待"),
    }
}

/// `lang` 里有译文的语言，加上英文。
fn languages(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap().map(Result::unwrap);
    let mut names: Vec<_> = entries
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().into_string().unwrap())
        .collect();
    names.push("en".into());
    names.sort();
    names
}

/// 有 `ui` 和 `lang` 的文件夹。
fn root() -> PathBuf {
    let other = std::env::var_os("PREVIEWS_FROM");
    other.map_or(env!("CARGO_MANIFEST_DIR").into(), PathBuf::from)
}

/// 只编译 `preview.slint` 里的这几个画面，全部一起要用 800 MB。设置与 `build.rs` 相同。
fn compile(root: &Path, pages: &[&str]) -> CompilationResult {
    let mut compiler = Compiler::default();
    compiler.set_edition((1, 19));
    compiler.set_style("fluent".into());
    compiler.set_default_translation_context(DefaultTranslationContext::None);
    compiler.set_translation_domain(env!("CARGO_PKG_NAME").into());
    compiler.set_bundled_translations_path(root.join("lang"));
    let names = pages.join(", ");
    let source = format!(
        r#"export {{ App, Gear }} from "state.slint"; export {{ {names} }} from "preview.slint";"#
    );
    let compiled = ready(compiler.build_from_source(source, root.join("ui/pages.slint")));
    let errors: Vec<_> = compiled
        .diagnostics()
        .filter(|item| item.level() == DiagnosticLevel::Error)
        .map(|item| item.to_string())
        .collect();
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    // 测试按英文名称找东西，不能用这台电脑的系统语言。建立过一个画面才有语言可选。
    drop(compiled.component(pages[0]).unwrap().create().unwrap());
    slint::select_bundled_translation("en").unwrap();
    compiled
}

/// 画一个画面，返回 Slint 的报错。和程序一样先选语言，再建立画面。
fn draw(page: &ComponentDefinition, language: &str, output: Option<&Path>) -> Vec<String> {
    let name = page.name();
    slint::select_bundled_translation(language).unwrap();
    let page = page.create().unwrap();
    page.show().unwrap();
    let picture = page.window().take_snapshot().unwrap();
    page.hide().unwrap();
    if let Some(folder) = output {
        let size = format!("P6 {} {} 255\n", picture.width(), picture.height());
        let pixels = picture
            .as_slice()
            .iter()
            .flat_map(|pixel| [pixel.r, pixel.g, pixel.b]);
        let bytes: Vec<u8> = size.into_bytes().into_iter().chain(pixels).collect();
        std::fs::write(folder.join(format!("{name}.{language}.ppm")), bytes).unwrap();
    }
    let messages = MESSAGES.take().into_iter();
    messages
        .map(|message| format!("{language} {name}: {message}"))
        .collect()
}

#[test]
fn every_page_can_be_drawn_in_every_language() {
    let root = root();
    let output = std::env::var_os("PREVIEWS_TO").map(PathBuf::from);
    let languages = languages(&root.join("lang"));
    assert!(languages.len() > 20, "{languages:?}");
    let text = std::fs::read_to_string(root.join("ui/preview.slint")).unwrap();
    let names = text.split("export component ").skip(1);
    let names: Vec<_> = names.filter_map(|rest| rest.split(' ').next()).collect();
    assert!(names.len() > 50, "{names:?}");
    // 界面对象不能跨线程，所以每个线程各编译几个画面来画。
    let next = AtomicUsize::new(0);
    let work = || {
        slint::platform::set_platform(Box::new(Memory)).unwrap();
        let mut failures = Vec::new();
        while let Some(names) = names.chunks(4).nth(next.fetch_add(1, Ordering::Relaxed)) {
            let compiled = compile(&root, names);
            for (name, language) in names
                .iter()
                .flat_map(|name| languages.iter().map(move |language| (name, language)))
            {
                let page = compiled.component(name).unwrap();
                failures.extend(draw(&page, language, output.as_deref()));
            }
        }
        failures
    };
    let failures: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8).map(|_| scope.spawn(work)).collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect()
    });
    let shown = &failures[..failures.len().min(20)];
    assert!(
        failures.is_empty(),
        "{} 处报错：\n{}",
        failures.len(),
        shown.join("\n")
    );
}

/// 问题出现时焦点在“是”上，Tab 之后是“否”，按住不放不算回答，与 Windows 的对话框相同。
#[test]
fn a_question_is_answered_by_a_new_key_press() {
    slint::platform::set_platform(Box::new(Memory)).unwrap();
    let names = ["PreviewMuxAsk", "PreviewModernAsk", "PreviewPanelAsk"];
    let compiled = compile(&root(), &names);
    for name in names {
        let page = compiled.component(name).unwrap().create().unwrap();
        let answers = Rc::new(RefCell::new(Vec::new()));
        let log = answers.clone();
        page.set_global_callback("App", "answer", move |arguments| {
            log.borrow_mut().push(arguments[0].clone());
            Value::Void
        })
        .unwrap();
        page.show().unwrap();
        page.window().take_snapshot().unwrap();
        let send = |event| page.window().dispatch_event(event);
        send(WindowEvent::WindowActiveChanged(true));
        let press = |key: Key| send(WindowEvent::KeyPressed { text: key.into() });
        send(WindowEvent::KeyPressRepeated {
            text: Key::Return.into(),
        });
        press(Key::Return);
        press(Key::Tab);
        press(Key::Return);
        let expected = [Value::Bool(true), Value::Bool(false)];
        assert_eq!(*answers.borrow(), expected, "{name}");
    }
}

enum Input {
    /// 在第一点按下，经过其余各点，在最后一点松开。
    Mouse(&'static [(f32, f32)]),
    /// 同上，但是还没有松开。
    Drag(&'static [(f32, f32)]),
    Release((f32, f32)),
    Keys(&'static str),
    /// 在这一点上滚动几格，正数向上。
    Wheel((f32, f32), f32),
    /// 过了几毫秒。
    Wait(u64),
    /// 程序写完了最早的一项，把结果送回界面。
    Answer,
    /// 同上，但是最后收下的是这一个。
    Instead(&'static str),
    /// 最早的一项没有写成，各项的值都没有变。没有在写的时，下一项一提出就被拒绝。
    Refused,
    /// 程序自己把界面的值换成新的。
    Done(&'static str),
    /// 换到这个模式，各项的值正好和原来的一样；没有写完的不写了。
    Mode(i32),
    /// 还按着就被打断：触控时改成滚动，或者控件停用了。
    Lost,
}

/// 一个打开的窗口，程序那一头由测试扮演。
struct Desk {
    page: ComponentInstance,
    /// 界面要求做的事，按次序。
    calls: Rc<RefCell<Vec<String>>>,
    /// 还没有写完的。
    waiting: Rc<RefCell<VecDeque<String>>>,
    /// 下一项一提出就拒绝。
    refuses: Rc<Cell<bool>>,
}

/// 显示着的窗口自己留着自己，不关就一直占着内存。
impl Drop for Desk {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.page.hide().unwrap();
        }
    }
}

impl Desk {
    /// `late`：等到 `Input::Answer` 才算写完，否则立刻写完。
    fn open(page: &ComponentDefinition, late: bool) -> Self {
        let page = page.create().unwrap();
        page.show().unwrap();
        let desk = Self {
            page,
            calls: Rc::default(),
            waiting: Rc::default(),
            refuses: Rc::default(),
        };
        for (global, callback) in [
            ("App", "act"),
            ("App", "power-limits"),
            ("App", "set-custom"),
            ("Gear", "change"),
            ("Gear", "write"),
        ] {
            let this = desk.page.as_weak();
            let (calls, waiting) = (desk.calls.clone(), desk.waiting.clone());
            let refuses = desk.refuses.clone();
            desk.page
                .set_global_callback(global, callback, move |arguments| {
                    let words = arguments.iter().map(|argument| match argument {
                        Value::Number(number) => number.to_string(),
                        Value::String(text) => text.to_string(),
                        other => panic!("{other:?}"),
                    });
                    let mut words: Vec<_> = words.collect();
                    if matches!(callback, "power-limits" | "set-custom") {
                        words.insert(0, callback.into());
                    }
                    let call = words.join(" ");
                    calls.borrow_mut().push(call.clone());
                    if refuses.take() {
                        refused(&this.unwrap());
                    } else if late {
                        waiting.borrow_mut().push_back(call);
                        waits(&this.unwrap(), &waiting.borrow());
                    } else {
                        done(&this.unwrap(), &call, false);
                    }
                    Value::Void
                })
                .unwrap();
        }
        desk.send(WindowEvent::WindowActiveChanged(true));
        desk
    }

    /// 和事件循环一样，每个事件之后处理定时器和 `changed`。
    fn send(&self, event: WindowEvent) {
        self.page.window().dispatch_event(event);
        slint::platform::update_timers_and_animations();
    }

    fn click(&self, points: &[(f32, f32)], release: bool) {
        let button = PointerEventButton::Left;
        let mut points = points.iter().map(|&(x, y)| LogicalPosition::new(x, y));
        let mut position = points.next().unwrap();
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerPressed { position, button });
        for next in points {
            position = next;
            self.send(WindowEvent::PointerMoved { position });
        }
        if release {
            self.send(WindowEvent::PointerReleased { position, button });
        }
    }

    fn keys(&self, keys: &str) {
        for text in keys.chars().map(SharedString::from) {
            self.send(WindowEvent::KeyPressed { text: text.clone() });
            self.send(WindowEvent::KeyReleased { text });
        }
    }

    fn input(&self, input: &Input) {
        match input {
            Input::Mouse(points) => self.click(points, true),
            Input::Drag(points) => self.click(points, false),
            Input::Release((x, y)) => self.send(WindowEvent::PointerReleased {
                position: LogicalPosition::new(*x, *y),
                button: PointerEventButton::Left,
            }),
            Input::Keys(keys) => self.keys(keys),
            Input::Wheel((x, y), notches) => {
                let position = LogicalPosition::new(*x, *y);
                self.send(WindowEvent::PointerMoved { position });
                self.send(WindowEvent::PointerScrolled {
                    position,
                    delta_x: 0.,
                    delta_y: notches * 60.,
                });
            }
            Input::Wait(time) => {
                CLOCK.set(CLOCK.get() + time);
                slint::platform::update_timers_and_animations();
            }
            Input::Answer | Input::Instead(_) => {
                let call = self.waiting.borrow_mut().pop_front();
                if let Some(call) = call {
                    waits(&self.page, &self.waiting.borrow());
                    let result = match input {
                        Input::Instead(other) => other,
                        _ => call.as_str(),
                    };
                    done(&self.page, result, false);
                }
                slint::platform::update_timers_and_animations();
            }
            Input::Refused => {
                if self.waiting.borrow_mut().pop_front().is_some() {
                    waits(&self.page, &self.waiting.borrow());
                    refused(&self.page);
                    slint::platform::update_timers_and_animations();
                } else {
                    self.refuses.set(true);
                }
            }
            Input::Done(call) => done(&self.page, call, false),
            Input::Lost => self.send(WindowEvent::PointerExited),
            Input::Mode(mode) => {
                self.waiting.take();
                waits(&self.page, &self.waiting.borrow());
                done(&self.page, &format!("mode {mode}"), false);
                slint::platform::update_timers_and_animations();
            }
        }
    }

    /// 指针和焦点都离开窗口，正在输入的数字这时也要存下；动画也做完。
    fn leave(&self) {
        self.send(WindowEvent::PointerExited);
        self.send(WindowEvent::WindowActiveChanged(false));
        self.input(&Input::Wait(500));
    }

    fn picture(&self) -> Vec<u8> {
        let picture = self.page.window().take_snapshot().unwrap();
        picture.as_bytes().to_vec()
    }
}

/// 与 app.rs 的 `fail` 相同：界面回到生效的值。
fn refused(page: &ComponentInstance) {
    let Value::Number(before) = page.get_global_property("App", "refused").unwrap() else {
        panic!();
    };
    let now = Value::Number(before + 1.);
    page.set_global_property("App", "refused", now).unwrap();
}

/// 与 app.rs 的 `push` 相同：哪些改动还没有写完。
fn waits(page: &ComponentInstance, waiting: &VecDeque<String>) {
    let any = |kinds: &[&str]| {
        let mut calls = waiting.iter().map(|call| call.split(' ').next().unwrap());
        Value::Bool(calls.any(|call| kinds.contains(&call)))
    };
    let mut waits = Struct::default();
    waits.set_field("power".into(), any(&["power-limits"]));
    waits.set_field("clocks".into(), any(&["clock-offsets", "clock-limit"]));
    waits.set_field("charge".into(), any(&["charge"]));
    page.set_global_property("App", "waits", Value::Struct(waits))
        .unwrap();
}

/// 程序做完一件事以后，把界面的值换成新的。`fresh`：窗口是在这之后才打开的，
/// 按键的命令也由程序给出；开着的窗口里，程序只存下。
fn done(page: &ComponentInstance, call: &str, fresh: bool) {
    let read = |global: &str, name: &str| page.get_global_property(global, name).unwrap();
    let rows = |global, name| match read(global, name) {
        Value::Model(rows) => rows,
        other => panic!("{other:?}"),
    };
    let with = |fields: Value, name: &str, value: Value| {
        let mut fields = Struct::try_from(fields).unwrap();
        assert!(fields.get_field(name).is_some(), "{name}");
        fields.set_field(name.into(), value);
        Value::Struct(fields)
    };
    let field = |fields: &Value, name: &str| {
        let fields = Struct::try_from(fields.clone()).unwrap();
        fields.get_field(name).unwrap().clone()
    };
    let set_status = |name: &str, value: Value| {
        let status = with(read("App", "status"), name, value);
        page.set_global_property("App", "status", status).unwrap();
    };
    let status = |name: &str, value: f64| set_status(name, value.into());
    let status_flag = |name: &str, value: bool| set_status(name, value.into());
    // 与 app.rs 的 `update` 相同：没有变的行不动。
    let row = |global, model, index, name: &str, value: Value| {
        let rows = rows(global, model);
        let old = rows.row_data(index).unwrap();
        let new = with(old.clone(), name, value);
        if new != old {
            rows.set_row_data(index, new);
        }
    };
    let text = |text: &str| Value::String(text.into());
    let (what, rest) = call.split_once(' ').unwrap();
    let number = |index: usize| -> f64 { rest.split(' ').nth(index).unwrap().parse().unwrap() };
    match what {
        "key-timeout" if number(0) == 0. => status("key-timeout-ac", number(1)),
        "key-timeout" => status("key-timeout-battery", number(1)),
        "hibernate" => status("hibernate", number(0)),
        "charge" => {
            status("charge-limit", number(0));
            let Value::Number(writes) = read("App", "charge-writes") else {
                panic!();
            };
            let writes = Value::Number(writes + 1.);
            page.set_global_property("App", "charge-writes", writes)
                .unwrap();
        }
        "charge-6080" => status_flag("charge-6080", number(0) == 1.),
        "clock-offsets" => {
            status("gpu-core", number(0));
            status("gpu-memory", number(1));
        }
        "clock-limit" => status("gpu-clock-limit", number(0)),
        "overlay-size" => status("overlay-size", number(0)),
        "power-limits" => {
            status("power-total", number(0));
            status("power-slow", number(1));
            if number(2) >= 0. {
                row("App", "fast-power", 0, "value", number(2).into());
            }
        }
        "dpi" => {
            let slots = rows("Gear", "rows").row_data(2).unwrap();
            let Value::Model(names) = field(&slots, "options") else {
                panic!("{slots:?}");
            };
            let name = names.row_data(number(0) as usize).unwrap();
            let name = SharedString::try_from(name).unwrap();
            let dpi: f64 = name.split_once('\n').unwrap().1.parse().unwrap();
            row("Gear", "rows", 2, "value", number(0).into());
            let slot = format!("dpi-value-{}", number(0));
            row("Gear", "rows", 3, "id", text(&slot));
            row("Gear", "rows", 3, "value", dpi.into());
        }
        "dpi-value-0" | "dpi-value-1" => row("Gear", "rows", 3, "value", number(0).into()),
        // 换到另一个按键：同一行变成它的命令。
        "key" => {
            row("Gear", "rows", 10, "id", text("launch-1"));
            row("Gear", "rows", 10, "text", text("notepad.exe"));
        }
        // 每输入一次，设备那边都把这一页再送回来。
        "launch-0" | "launch-1" => row("Gear", "rows", 10, "text", text(rest)),
        "matrix_text" => row("Gear", "below", 0, "text", text(rest)),
        "matrix-reset" => row("Gear", "below", 0, "text", text("Hello!")),
        "matrix_text_font" => row("Gear", "below", 1, "value", number(0).into()),
        "set-custom" if fresh => {
            let (slot, command) = rest.split_once(' ').unwrap();
            let slot = slot.parse().unwrap();
            row("App", "bindings", slot, "custom", text(command));
        }
        "bind-reset" => {
            for slot in 0..5 {
                row("App", "bindings", slot, "custom", text(""));
            }
        }
        "set-custom" => {}
        "mode" => status("mode", number(0)),
        // 新的读数，同时有一项设置变了。
        "reading" => {
            let gauges = with(read("App", "gauges"), "cpu-temp", number(0).into());
            page.set_global_property("App", "gauges", gauges).unwrap();
            set_status("version", text(rest));
        }
        other => panic!("{other}"),
    }
}

struct Case {
    page: &'static str,
    late: bool,
    inputs: &'static [Input],
    /// 应该要求程序做的事，按次序。
    calls: &'static [&'static str],
    /// 最后要和做完这些事以后新开的窗口一样；没有写时与 `calls` 相同。
    looks: Option<&'static [&'static str]>,
}

/// 操作以后，窗口的样子要和用存下的值新开的一样。
#[test]
fn what_is_shown_is_what_was_stored() {
    use Input::{
        Answer, Done, Drag, Instead, Keys, Lost, Mode, Mouse, Refused, Release, Wait, Wheel,
    };
    const EMPTY: Case = Case {
        page: "",
        late: false,
        inputs: &[],
        calls: &[],
        looks: None,
    };
    let cases = [
        // 数字框有焦点时点箭头。
        Case {
            page: "PreviewExtra",
            inputs: &[
                Mouse(&[(440., 311.)]),
                Mouse(&[(479., 306.)]),
                Mouse(&[(479., 306.)]),
            ],
            calls: &["key-timeout 1 61", "key-timeout 1 62"],
            ..EMPTY
        },
        // 输入以后不离开就点箭头。
        Case {
            page: "PreviewExtra",
            inputs: &[Mouse(&[(435., 560.)]), Keys("300"), Mouse(&[(481., 555.)])],
            calls: &["hibernate 300 0", "hibernate 310 0"],
            ..EMPTY
        },
        // 按回车以后接着输入。
        Case {
            page: "PreviewExtra",
            inputs: &[Mouse(&[(435., 311.)]), Keys("30\n40")],
            calls: &["key-timeout 1 30", "key-timeout 1 40"],
            ..EMPTY
        },
        // 点进去又离开，没有输入就不写。
        Case {
            page: "PreviewExtra",
            inputs: &[Mouse(&[(435., 311.)]), Mouse(&[(435., 560.)])],
            ..EMPTY
        },
        // 输入到一半时，前一次写完了。
        Case {
            page: "PreviewExtra",
            late: true,
            inputs: &[Mouse(&[(481., 555.)]), Keys("30"), Answer, Keys("0")],
            calls: &["hibernate 70 0", "hibernate 300 0"],
            ..EMPTY
        },
        // 点得比写入快：晚回来的旧值不能把数字拉回去。
        Case {
            page: "PreviewExtra",
            late: true,
            inputs: &[
                Mouse(&[(481., 555.)]),
                Mouse(&[(481., 555.)]),
                Answer,
                Mouse(&[(481., 555.)]),
                Answer,
                Answer,
            ],
            calls: &["hibernate 70 0", "hibernate 80 0", "hibernate 90 0"],
            ..EMPTY
        },
        // 一直没有写成：过一会儿换回真正的值。
        Case {
            page: "PreviewExtra",
            late: true,
            inputs: &[Mouse(&[(481., 555.)]), Wait(3000)],
            calls: &["hibernate 70 0"],
            looks: Some(&[]),
        },
        // `NumericUpDownWithUnit`：有焦点时滚一格是三步，没有焦点时不动。
        Case {
            page: "PreviewExtra",
            inputs: &[
                Wheel((435., 311.), 1.),
                Mouse(&[(435., 311.)]),
                Wheel((435., 311.), 1.),
                Wheel((435., 311.), -2.),
            ],
            calls: &["key-timeout 1 63", "key-timeout 1 57"],
            ..EMPTY
        },
        // 打了命令以后恢复默认。
        Case {
            page: "PreviewExtra",
            inputs: &[Mouse(&[(395., 53.)]), Keys("a"), Mouse(&[(423., 21.)])],
            calls: &["set-custom 0 a", "bind-reset 0 0"],
            ..EMPTY
        },
        // 用键盘改滑杆：松开按键时写入，新版在停下来以后才写。
        Case {
            page: "PreviewFans",
            inputs: &[Keys("\t\t\t\t\t\t\u{f703}\u{f703}\u{f702}")],
            calls: &[
                "power-limits 46 46 -1",
                "power-limits 47 47 -1",
                "power-limits 46 47 -1",
            ],
            ..EMPTY
        },
        Case {
            page: "PreviewSettings3",
            inputs: &[
                Mouse(&[(420., 30.)]),
                Keys("\t\t\t\t\t\t\t\t\t\t\t\u{f703}\u{f703}"),
                Wait(800),
            ],
            calls: &["overlay-size 110 0"],
            ..EMPTY
        },
        // 拖动时推动了另一个滑杆，回到原位才松开。
        Case {
            page: "PreviewFans",
            inputs: &[Mouse(&[(84., 225.), (140., 225.), (84., 225.)])],
            calls: &["power-limits 45 81 -1"],
            ..EMPTY
        },
        Case {
            page: "PreviewFans",
            inputs: &[Mouse(&[(84., 284.), (40., 284.), (84., 284.)])],
            calls: &["power-limits 17 45 -1"],
            ..EMPTY
        },
        // 前一次还没写完就拖回原位：也要送出去，否则最后写下的是前一次的。
        Case {
            page: "PreviewFans",
            late: true,
            inputs: &[
                Mouse(&[(84., 284.), (140., 284.)]),
                Mouse(&[(140., 284.), (84., 284.)]),
                Answer,
                Answer,
            ],
            calls: &["power-limits 45 81 -1", "power-limits 45 45 -1"],
            ..EMPTY
        },
        // 前一次的结果在拖动时才到，不能让 sPPT 低于 SPL。
        Case {
            page: "PreviewFans",
            late: true,
            inputs: &[
                Mouse(&[(84., 225.), (140., 225.)]),
                Drag(&[(140., 225.), (200., 225.)]),
                Answer,
                Release((200., 225.)),
            ],
            calls: &["power-limits 81 81 -1", "power-limits 120 120 -1"],
            ..EMPTY
        },
        // 用 Tab 选中的滑杆，拖一次只写一次。
        Case {
            page: "PreviewFans",
            inputs: &[
                Keys("\t\t\t\t\t\t"),
                Mouse(&[(140., 225.), (200., 225.), (110., 225.)]),
            ],
            calls: &["power-limits 62 120 -1"],
            ..EMPTY
        },
        // 第一个偏移还没写完就改第二个：两个都要留下。
        Case {
            page: "PreviewThirdGpu",
            late: true,
            inputs: &[
                Mouse(&[(134., 164.), (200., 164.)]),
                Mouse(&[(134., 226.), (200., 226.)]),
                Answer,
                Answer,
            ],
            calls: &["clock-offsets 145 0", "clock-offsets 145 290"],
            ..EMPTY
        },
        Case {
            page: "PreviewThirdModern",
            late: true,
            inputs: &[
                Mouse(&[(522., 304.), (560., 304.)]),
                Mouse(&[(522., 332.), (560., 332.)]),
                Answer,
                Answer,
            ],
            calls: &["clock-offsets 150 0", "clock-offsets 150 295"],
            ..EMPTY
        },
        // 同一个滑杆又改了一次，先前一次的结果才到：接着改另一个时，后一次改的还在。
        Case {
            page: "PreviewFans",
            late: true,
            inputs: &[
                Mouse(&[(84., 225.), (140., 225.)]),
                Mouse(&[(140., 225.), (200., 225.)]),
                Answer,
                Mouse(&[(200., 284.), (150., 284.)]),
            ],
            calls: &[
                "power-limits 81 81 -1",
                "power-limits 120 120 -1",
                "power-limits 87 87 -1",
            ],
            ..EMPTY
        },
        Case {
            page: "PreviewThirdModern",
            late: true,
            inputs: &[
                Mouse(&[(522., 304.), (560., 304.)]),
                Mouse(&[(560., 304.), (540., 304.)]),
                Answer,
                Mouse(&[(522., 332.), (560., 332.)]),
            ],
            calls: &[
                "clock-offsets 150 0",
                "clock-offsets 70 0",
                "clock-offsets 70 295",
            ],
            ..EMPTY
        },
        Case {
            page: "PreviewFans",
            late: true,
            inputs: &[
                Keys("\t\t\t\t\t\t\u{f703}\u{f703}\u{f703}"),
                Answer,
                Keys("\u{f703}"),
            ],
            calls: &[
                "power-limits 46 46 -1",
                "power-limits 47 47 -1",
                "power-limits 48 48 -1",
                "power-limits 49 49 -1",
            ],
            ..EMPTY
        },
        // 没有写成：滑杆和列表都回到真正的值。
        Case {
            page: "PreviewThirdModern",
            late: true,
            inputs: &[Mouse(&[(522., 304.), (560., 304.)]), Refused],
            calls: &["clock-offsets 150 0"],
            looks: Some(&[]),
        },
        Case {
            page: "PreviewSettings3",
            late: true,
            inputs: &[
                Mouse(&[(420., 30.)]),
                Keys("\t\t\t\t\t\t\t\t\t\t\t\u{f703}\u{f703}"),
                Wait(800),
                Refused,
            ],
            calls: &["overlay-size 110 0"],
            looks: Some(&[]),
        },
        Case {
            page: "PreviewModern",
            late: true,
            inputs: &[Mouse(&[(588., 539.)]), Mouse(&[(588., 510.)]), Refused],
            calls: &["power-mode 1 0"],
            looks: Some(&[]),
        },
        // 看别的页时撤销了改动，回来以后滑杆在新的位置。
        Case {
            page: "PreviewThirdFans",
            inputs: &[
                Mouse(&[(84., 225.), (200., 225.)]),
                Mouse(&[(135., 17.)]),
                Done("power-limits 40 45 60"),
                Mouse(&[(48., 17.)]),
            ],
            calls: &["power-limits 120 120 120"],
            looks: Some(&["power-limits 40 45 60"]),
            ..EMPTY
        },
        // 还没轮到写就换了模式，两个模式的值又正好一样：显示新模式的。
        Case {
            page: "PreviewFans",
            late: true,
            inputs: &[Mouse(&[(84., 225.), (140., 225.)]), Mode(1)],
            calls: &["power-limits 81 81 -1"],
            looks: Some(&["mode 1"]),
        },
        // `TrackFast_Scroll`、`TrackTotal_Scroll`：三个滑杆在拖动时就互相推动，推开的不会回来。
        Case {
            page: "PreviewThirdFans",
            inputs: &[Drag(&[(138., 343.), (40., 343.)])],
            looks: Some(&["power-limits 17 17 17"]),
            ..EMPTY
        },
        Case {
            page: "PreviewThirdFans",
            inputs: &[Drag(&[(84., 225.), (200., 225.)])],
            looks: Some(&["power-limits 120 120 120"]),
            ..EMPTY
        },
        Case {
            page: "PreviewThirdFans",
            inputs: &[Mouse(&[(138., 343.), (40., 343.), (138., 343.)])],
            calls: &["power-limits 17 17 80"],
            ..EMPTY
        },
        Case {
            page: "PreviewThirdFans",
            inputs: &[Mouse(&[(84., 225.), (200., 225.), (84., 225.)])],
            calls: &["power-limits 45 120 120"],
            ..EMPTY
        },
        // 删掉 60，输入 300，不离开就点加号。
        Case {
            page: "PreviewSettings2",
            inputs: &[
                Mouse(&[(130., 342.)]),
                Keys("\u{8}\u{8}300"),
                Mouse(&[(301., 341.)]),
            ],
            calls: &["key-timeout 1 300", "key-timeout 1 310"],
            ..EMPTY
        },
        // 输入以后不离开就换到别的页，再回来。
        Case {
            page: "PreviewSettings2",
            inputs: &[
                Mouse(&[(130., 342.)]),
                Keys("\u{8}\u{8}300"),
                Mouse(&[(420., 30.)]),
                Mouse(&[(258., 30.)]),
            ],
            calls: &["key-timeout 1 300"],
            ..EMPTY
        },
        // 打了命令以后换到别的页，再回来接着打。
        Case {
            page: "PreviewSettings",
            inputs: &[
                Mouse(&[(640., 352.)]),
                Keys("a"),
                Mouse(&[(420., 30.)]),
                Mouse(&[(95., 30.)]),
                Mouse(&[(640., 352.)]),
                Keys("b"),
            ],
            calls: &["set-custom 6 calc.exea", "set-custom 6 calc.exeab"],
            ..EMPTY
        },
        // 在数字框里输入以后，不离开就拖旁边的滑杆。
        Case {
            page: "PreviewMouse",
            inputs: &[
                Mouse(&[(718., 171.)]),
                Keys("\u{8}0"),
                Mouse(&[(575., 171.), (620., 171.)]),
            ],
            calls: &["dpi-value-1 10350"],
            ..EMPTY
        },
        // 输入以后不离开就换到另一档：数字是给原来那一档的。
        Case {
            page: "PreviewMouse",
            inputs: &[
                Mouse(&[(718., 171.)]),
                Keys("\u{8}\u{8}50"),
                Mouse(&[(350., 130.)]),
            ],
            calls: &["dpi-value-1 1650", "dpi 0"],
            looks: Some(&["dpi 0"]),
            ..EMPTY
        },
        // `NumericUpDown`：方向键按 `Increment` 增减。
        Case {
            page: "PreviewMouse",
            inputs: &[Mouse(&[(718., 171.)]), Keys("\u{f700}\u{f700}\u{f701}")],
            calls: &["dpi-value-1 1650", "dpi-value-1 1700", "dpi-value-1 1650"],
            ..EMPTY
        },
        // 到了上限再按方向键不算改动：换到另一档以后，框里是那一档的数字。
        Case {
            page: "PreviewMouse",
            inputs: &[
                Mouse(&[(718., 171.)]),
                Keys("99999\n\u{f700}"),
                Mouse(&[(350., 130.)]),
            ],
            calls: &["dpi-value-1 36000", "dpi 0"],
            looks: Some(&["dpi 0"]),
            ..EMPTY
        },
        // 还没有收下就从别处换了一档（鼠标上的按钮）：输入的数字不是给新的一档的。
        Case {
            page: "PreviewMouse",
            inputs: &[Mouse(&[(718., 171.)]), Keys("\u{8}\u{8}50"), Done("dpi 0")],
            looks: Some(&["dpi 0"]),
            ..EMPTY
        },
        // DPI 滑杆按比例分布，方向键仍然每次一格。
        Case {
            page: "PreviewMouse",
            inputs: &[Keys("\t\t\t\t\t\t\t\t\t\t\t\u{f703}"), Wait(800)],
            calls: &["dpi-value-1 1650"],
            ..EMPTY
        },
        Case {
            page: "PreviewMouseClassic",
            inputs: &[Keys("\t\t\t\t\t\t\t\t\t\t\t\u{f703}\u{f702}\u{f702}")],
            calls: &["dpi-value-1 1650", "dpi-value-1 1600", "dpi-value-1 1550"],
            ..EMPTY
        },
        // 从列表选过以后，方向键接着换，与 `ComboBox` 一样。
        Case {
            page: "PreviewMatrixClassic",
            inputs: &[
                Mouse(&[(300., 359.)]),
                Mouse(&[(300., 401.)]),
                Keys("\u{f700}\u{f701}"),
            ],
            calls: &[
                "matrix_text_font 1",
                "matrix_text_font 0",
                "matrix_text_font 1",
            ],
            ..EMPTY
        },
        // 拖到一半被打断：什么也不写，旋钮回到原来的位置。
        Case {
            page: "PreviewMouse",
            inputs: &[Drag(&[(575., 171.), (620., 171.)]), Lost],
            ..EMPTY
        },
        Case {
            page: "PreviewMouseClassic",
            inputs: &[Drag(&[(575., 171.), (620., 171.)]), Lost],
            ..EMPTY
        },
        Case {
            page: "PreviewPanel",
            inputs: &[Drag(&[(135., 162.), (175., 162.), (216., 162.)]), Lost],
            ..EMPTY
        },
        Case {
            page: "PreviewSettings3",
            inputs: &[Drag(&[(50., 106.), (42., 106.), (34., 106.)]), Lost],
            ..EMPTY
        },
        // 充电上限只有三档的机型收下的是 80：滑杆也回到 80，不停在选的地方。
        Case {
            page: "PreviewPanel",
            late: true,
            inputs: &[
                Done("charge 80 0"),
                Mouse(&[(260., 389.), (275., 389.)]),
                Instead("charge 80 0"),
            ],
            calls: &["charge 85 0"],
            looks: Some(&["charge 80 0"]),
        },
        Case {
            page: "PreviewClassic",
            late: true,
            inputs: &[
                Done("charge 80 0"),
                Mouse(&[(230., 478.), (250., 478.)]),
                Instead("charge 80 0"),
            ],
            calls: &["charge 85 0"],
            looks: Some(&["charge 80 0"]),
        },
        // `supportedValues`：这些机型按一次方向键，从 80 直接到 100，再按一次回到 80。
        Case {
            page: "PreviewPanel",
            inputs: &[
                Done("charge-6080 1"),
                Done("charge 80 0"),
                Keys("\u{19}\u{19}\u{19}\u{19}\u{19}\u{19}\u{19}\u{f703}"),
                Wait(800),
                Keys("\u{f702}"),
                Wait(800),
            ],
            calls: &["charge 100 0", "charge 80 0"],
            looks: Some(&["charge-6080 1", "charge 80 0"]),
            ..EMPTY
        },
        // 打命令时换到另一个按键：接着打的是另一个的命令。
        Case {
            page: "PreviewKeys",
            inputs: &[
                Mouse(&[(400., 383.)]),
                Keys("a"),
                Mouse(&[(45., 475.)]),
                Mouse(&[(400., 383.)]),
                Keys("b"),
            ],
            calls: &["launch-0 calc.exea", "key 2", "launch-1 notepad.exeb"],
            ..EMPTY
        },
        // 灯板的文字：按回车不会变回原来的，恢复默认才会。
        Case {
            page: "PreviewMatrix",
            inputs: &[Mouse(&[(400., 329.)]), Keys("a\n")],
            calls: &["matrix_text Hello!a"],
            ..EMPTY
        },
        Case {
            page: "PreviewMatrix",
            inputs: &[Mouse(&[(400., 329.)]), Keys("a"), Mouse(&[(225., 451.)])],
            calls: &["matrix_text Hello!a", "matrix-reset 0"],
            ..EMPTY
        },
    ];
    slint::platform::set_platform(Box::new(Memory)).unwrap();
    let mut names: Vec<_> = cases.iter().map(|case| case.page).collect();
    names.sort();
    names.dedup();
    let compiled = compile(&root(), &names);
    let mut failures = Vec::new();
    for case in cases {
        let page = compiled.component(case.page).unwrap();
        let desk = Desk::open(&page, case.late);
        case.inputs.iter().for_each(|input| desk.input(input));
        if !matches!(case.inputs, [.., Drag(_)]) {
            desk.leave();
            while !desk.waiting.borrow().is_empty() && case.looks.is_none() {
                desk.input(&Answer);
            }
        }
        let calls = desk.calls.take();
        let fresh = Desk::open(&page, false);
        for call in case.looks.unwrap_or(case.calls) {
            done(&fresh.page, call, true);
        }
        fresh.leave();
        if calls != case.calls {
            failures.push(format!("{} {:?}\n  得到 {calls:?}", case.page, case.calls));
        } else if desk.picture() != fresh.picture() {
            failures.push(format!("{} {:?}\n  样子不同", case.page, case.calls));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 滑杆的名字；它提出的改动，自己的值是其中第几个数；生效的值是 `Status` 的哪一项。
const SLIDERS: [(&str, &str, usize, &str); 9] = [
    ("SPL", "power-limits", 0, "power-total"),
    ("sPPT", "power-limits", 1, "power-slow"),
    ("Core", "clock-offsets", 0, "gpu-core"),
    ("Memory", "clock-offsets", 1, "gpu-memory"),
    ("Core Clock Offset", "clock-offsets", 0, "gpu-core"),
    ("Memory Clock Offset", "clock-offsets", 1, "gpu-memory"),
    ("Core Clock Limit", "clock-limit", 0, "gpu-clock-limit"),
    ("Stop charging at", "charge", 0, "charge-limit"),
    ("Battery Charge Limit", "charge", 0, "charge-limit"),
];

/// 读屏软件看到的一个滑杆。
struct Seen {
    name: String,
    value: f64,
    maximum: f64,
    focused: bool,
    at: LogicalPosition,
    width: f32,
}

impl Desk {
    fn sliders(&self) -> Vec<Seen> {
        let window = WindowInner::from_pub(self.page.window());
        let focus = window.focus_item.borrow().upgrade();
        let mut found = Vec::new();
        see(
            &ItemRc::new_root(window.component()),
            focus.as_ref(),
            &mut found,
        );
        found
    }

    /// 还在写的滑杆停在最后选的值上，别的停在生效的值上；不是这样时返回说明。
    fn wrong_slider(&self) -> Option<String> {
        let Ok(Value::Struct(status)) = self.page.get_global_property("App", "status") else {
            panic!();
        };
        let waiting = self.waiting.borrow();
        let kind = |call: &String| call.split(' ').next().unwrap().to_owned();
        self.sliders().into_iter().find_map(|seen| {
            let (_, asks, place, field) = SLIDERS.iter().find(|known| known.0 == seen.name)?;
            let wanted = match waiting.iter().rev().find(|call| kind(call) == *asks) {
                Some(call) => call.split(' ').nth(place + 1)?.parse().unwrap(),
                // 频率的偏移和上限一起等：没有写成的，等另一项写完才换回去。
                None if waiting.iter().any(|call| call.starts_with(&asks[..5])) => return None,
                None => match status.get_field(field) {
                    Some(Value::Number(value)) => *value,
                    other => panic!("{field}: {other:?}"),
                },
            };
            // 不限制频率时停在最右边。
            let unlimited = *asks == "clock-limit" && wanted == 0.;
            let wanted = if unlimited { seen.maximum } else { wanted };
            let Seen { name, value, .. } = seen;
            (value != wanted).then(|| format!("{name} 是 {value}，应该是 {wanted}"))
        })
    }
}

fn see(item: &ItemRc, focus: Option<&ItemRc>, found: &mut Vec<Seen>) -> bool {
    let place = found.len();
    let mut focused = focus == Some(item);
    let mut child = item.first_child();
    while let Some(item) = child {
        focused |= see(&item, focus, found);
        child = item.next_sibling();
    }
    if item.accessible_role() == AccessibleRole::Slider {
        let text = |property| item.accessible_string_property(property).unwrap();
        let number = |property| text(property).parse().unwrap();
        let area = item.geometry();
        let at = item.map_to_window(area.origin);
        found.insert(
            place,
            Seen {
                name: text(AccessibleStringProperty::Label).into(),
                value: number(AccessibleStringProperty::Value),
                maximum: number(AccessibleStringProperty::ValueMaximum),
                focused,
                at: LogicalPosition::new(at.x, at.y + area.size.height / 2.),
                width: area.size.width,
            },
        );
    }
    focused
}

/// 随便拖动、按方向键，写入有的成功有的失败，有的在还按着时才有结果。
#[test]
fn sliders_show_the_latest_choice_and_then_what_is_in_effect() {
    const PAGES: [&str; 5] = [
        "PreviewModern",
        "PreviewThirdModern",
        "PreviewThirdGpu",
        "PreviewPanel",
        "PreviewClassic",
    ];
    slint::platform::set_platform(Box::new(Memory)).unwrap();
    let compiled = compile(&root(), &PAGES);
    // xorshift，每次运行都一样。
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut dice = |sides: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as usize % sides
    };
    for name in PAGES {
        let page = compiled.component(name).unwrap();
        for _ in 0..30 {
            let desk = Desk::open(&page, true);
            desk.picture();
            let known = |seen: &Seen| SLIDERS.iter().any(|slider| slider.0 == seen.name);
            let focused = |desk: &Desk| {
                desk.sliders()
                    .iter()
                    .any(|seen| seen.focused && known(seen))
            };
            // 点过滑杆以后焦点就不在它上面了，所以一半的回合只用键盘。
            let keyboard = dice(2) == 0;
            for _ in 0..dice(30) {
                desk.keys("\t");
            }
            while keyboard && !focused(&desk) {
                desk.keys("\t");
            }
            let steps = RefCell::new(Vec::new());
            let act = |what: String, input: &Input| {
                steps.borrow_mut().push(what);
                desk.input(input);
            };
            for step in 1..=40 {
                let sliders: Vec<_> = desk.sliders().into_iter().filter(known).collect();
                let slider = &sliders[dice(sliders.len())];
                let mut point = || {
                    let part = dice(100) as f32 / 100.;
                    (slider.at.x + slider.width * part, slider.at.y)
                };
                let (from, to) = (point(), point());
                match dice(8) {
                    0..=2 if keyboard => {
                        let keys =
                            ["\u{f702}", "\u{f703}", "\u{f703}\u{f703}", "\t\u{19}"][dice(4)];
                        act(format!("按 {keys:?}"), &Input::Keys(keys));
                    }
                    held @ 0..=2 => {
                        let what = format!("{} 从 {from:?} 拖到 {to:?}", slider.name);
                        steps.borrow_mut().push(what);
                        desk.click(&[from, to], false);
                        if held == 0 && !desk.waiting.borrow().is_empty() {
                            let result = if dice(2) == 0 {
                                Input::Answer
                            } else {
                                Input::Refused
                            };
                            act("还按着就有了一项的结果".into(), &result);
                        }
                        act("松开".into(), &Input::Release(to));
                    }
                    3 | 4 => act("写成一项".into(), &Input::Answer),
                    5 => act("一项没有写成".into(), &Input::Refused),
                    _ => act("过 400 毫秒".into(), &Input::Wait(400)),
                }
                if dice(3) == 0 || step == 40 {
                    act("过 1 秒".into(), &Input::Wait(1000));
                    if let Some(wrong) = desk.wrong_slider() {
                        panic!("{name}：{wrong}\n{}", steps.borrow().join("\n"));
                    }
                }
            }
        }
    }
}

/// 读数在按下和松开之间到，或者在点开的列表还开着时到，都和它在点之前到一样。
#[test]
fn a_reading_does_not_disturb_a_click() {
    const READING: Input = Input::Done("reading 70");
    // 显卡模式、分页、滑杆和两个列表。
    const CLICKS: [(&str, &[(f32, f32)]); 8] = [
        ("PreviewClassic", &[(28., 161.)]),
        ("PreviewClassic", &[(154., 161.)]),
        ("PreviewClassic", &[(336., 161.)]),
        ("PreviewFans", &[(140., 21.)]),
        ("PreviewFans", &[(224., 21.)]),
        ("PreviewModern", &[(504., 469.)]),
        ("PreviewModern", &[(462., 539.)]),
        ("PreviewModern", &[(588., 539.)]),
    ];
    slint::platform::set_platform(Box::new(Memory)).unwrap();
    let names = ["PreviewClassic", "PreviewFans", "PreviewModern"];
    let compiled = compile(&root(), &names);
    let mut failures = Vec::new();
    for (page, at) in CLICKS {
        let page = compiled.component(page).unwrap();
        let after = |inputs: &[Input]| {
            let desk = Desk::open(&page, true);
            inputs.iter().for_each(|input| desk.input(input));
            desk.send(WindowEvent::PointerExited);
            desk.input(&Input::Wait(500));
            (desk.calls.take(), desk.picture())
        };
        let before = after(&[READING, Input::Mouse(at)]);
        let between = [Input::Drag(at), READING, Input::Release(at[0])];
        for (when, inputs) in [
            ("没有点到", &[READING][..]),
            ("按着时", &between),
            ("点了以后", &[Input::Mouse(at), READING]),
        ] {
            if (after(inputs) == before) == (when == "没有点到") {
                failures.push(format!("{} {at:?}：{when}", page.name()));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 列表还开着，它那一行就被移走：外设断线、换了配置，或者关上窗口再打开另一个外设。
#[test]
fn a_row_can_leave_while_its_list_is_open() {
    slint::platform::set_platform(Box::new(Memory)).unwrap();
    let names = ["PreviewMatrix", "PreviewMatrixClassic"];
    let compiled = compile(&root(), &names);
    for name in names {
        let desk = Desk::open(&compiled.component(name).unwrap(), true);
        let gear = |property: &str| desk.page.get_global_property("Gear", property);
        let Ok(Value::Model(rows)) = gear("below") else {
            panic!("{name}");
        };
        let rows = Rc::new(VecModel::from_iter(rows.iter()));
        let model = Value::Model(rows.clone().into());
        desk.page
            .set_global_property("Gear", "below", model)
            .unwrap();
        let closed = desk.picture();
        desk.click(&[(300., 359.)], true);
        assert!(desk.picture() != closed, "{name}：列表没有打开");
        rows.set_vec(vec![]);
        desk.input(&Input::Wait(500));
        desk.picture();
    }
}

/// `for` 里写出来的数组只能是常量：引用了状态，状态每变一次数组就重新建立，
/// 那时按着的按钮和打开的列表都会消失。
#[test]
fn a_written_out_list_does_not_depend_on_the_state() {
    let mut found = Vec::new();
    for file in std::fs::read_dir(root().join("ui")).unwrap() {
        let path = file.unwrap().path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let loops = text.match_indices("for ").filter_map(|(at, _)| {
            let (item, list) = text[at..].split_once(" in ")?;
            (!item.contains('\n')).then(|| (at, until(list, '{')))
        });
        // 写在属性里、再给 `for` 用的。
        let properties = text.match_indices("]> ").filter_map(|(at, start)| {
            let line = until(&text[at + start.len()..], ';');
            let (name, list) = line.split_once(':')?;
            let used = text.contains(&format!(" in root.{name}:"));
            used.then_some((at, list))
        });
        for (at, list) in loops.chain(properties) {
            let made = list.replace("[]", "").contains(['[', '(']);
            let state = ["App.", "Gear.", "root.", "self.", "parent."];
            if made && state.iter().any(|name| list.contains(name)) {
                let line = text[..at].lines().count();
                found.push(format!("{}:{line}", path.display()));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// 到括号外面的第一个 `end` 为止。
fn until(text: &str, end: char) -> &str {
    let mut depth = 0;
    let stop = text.find(|c| {
        let found = depth == 0 && c == end;
        depth += i32::from("([{".contains(c)) - i32::from(")]}".contains(c));
        found
    });
    &text[..stop.unwrap()]
}

/// 输入到一半时点别的地方：先存下输入的数字，那一次点击才起作用。
#[test]
fn a_click_elsewhere_comes_after_the_typed_number() {
    // 一页、它的一个数字框，以及输入 900 以后应该存下的。
    let cases = [
        ("PreviewExtra", (435., 311.), "key-timeout 1 900"),
        ("PreviewSettings2", (440., 263.), "hibernate 900 0"),
        ("PreviewMouse", (718., 171.), "dpi-value-1 900"),
    ];
    let next = AtomicUsize::new(0);
    let work = || {
        slint::platform::set_platform(Box::new(Memory)).unwrap();
        let names = cases.map(|(page, ..)| page);
        let compiled = compile(&root(), &names);
        let pages = names.map(|page| compiled.component(page).unwrap());
        let mut points = Vec::new();
        for (index, page) in pages.iter().enumerate() {
            let size = Desk::open(page, true).page.window().size();
            // 每 14 点一行，相邻两行错开，最小的按钮也点得到。
            for y in (7..size.height).step_by(14) {
                for x in (7 + y % 28..size.width).step_by(28) {
                    points.push((index, x as f32, y as f32));
                }
            }
        }
        let mut failures = Vec::new();
        while let Some(&(index, x, y)) = points.get(next.fetch_add(1, Ordering::Relaxed)) {
            let (page, field, wanted) = cases[index];
            // 新版的文字框有焦点时，右端多一个清空的按钮。
            if index == 1 && (520. ..546.).contains(&x) && (y - field.1).abs() < 14. {
                continue;
            }
            let desk = Desk::open(&pages[index], true);
            desk.click(&[field], true);
            desk.keys("\u{8}\u{8}\u{8}\u{8}900");
            desk.click(&[(x, y)], true);
            desk.leave();
            let calls = desk.calls.take();
            // 点另一个数字框的箭头时，两个数字互不相干，先后都可以。
            let free =
                |call: &&String| !call.starts_with("key-timeout") && !call.starts_with("hib");
            let first = calls.iter().find(|call| *call == wanted || free(call));
            if first.is_none_or(|call| call != wanted) {
                failures.push(format!("{page} {field:?} 点 ({x}, {y})：{calls:?}"));
            }
        }
        failures
    };
    let failures: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8).map(|_| scope.spawn(work)).collect();
        let workers = workers.into_iter();
        workers.flat_map(|worker| worker.join().unwrap()).collect()
    });
    assert!(
        failures.is_empty(),
        "{} 处：\n{}",
        failures.len(),
        failures[..failures.len().min(20)].join("\n")
    );
}
