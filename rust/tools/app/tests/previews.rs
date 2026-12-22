//! 用每一种语言把 `preview.slint` 的每个画面画一次。
//! 崩溃或 Slint 报错（例如读不懂的路径）就失败；画面只在内存里，不需要桌面。
//! 要看图时设 `PREVIEWS_TO=<文件夹>`，写成 PPM；`PREVIEWS_FROM=<文件夹>` 改画别的版本的 `ui` 和 `lang`。
#![cfg(not(windows))]

use slint::platform::software_renderer::SoftwareRenderer;
use slint::platform::{Key, Platform, Renderer, WindowAdapter, WindowEvent, WindowProperties};
use slint::{PhysicalSize, PlatformError, Window, WindowSize};
use slint_interpreter::{
    CompilationResult, Compiler, ComponentDefinition, ComponentHandle, DefaultTranslationContext,
    DiagnosticLevel, Value,
};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};

thread_local! {
    static MESSAGES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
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

/// 设置与 `build.rs` 相同。
fn compile(root: &Path) -> CompilationResult {
    let mut compiler = Compiler::default();
    compiler.set_edition((1, 19));
    compiler.set_style("fluent".into());
    compiler.set_default_translation_context(DefaultTranslationContext::None);
    compiler.set_translation_domain(env!("CARGO_PKG_NAME").into());
    compiler.set_bundled_translations_path(root.join("lang"));
    let compiled = ready(compiler.build_from_path(root.join("ui/preview.slint")));
    let errors: Vec<_> = compiled
        .diagnostics()
        .filter(|item| item.level() == DiagnosticLevel::Error)
        .map(|item| item.to_string())
        .collect();
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    compiled
}

/// 画一个画面，返回 Slint 的报错。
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
    let folder = |name| std::env::var_os(name).map(PathBuf::from);
    let root = folder("PREVIEWS_FROM").unwrap_or(env!("CARGO_MANIFEST_DIR").into());
    let output = folder("PREVIEWS_TO");
    let languages = languages(&root.join("lang"));
    assert!(languages.len() > 20, "{languages:?}");
    // 界面对象不能跨线程，所以每个线程各编译一份，再分着画。
    let next = AtomicUsize::new(0);
    let work = || {
        slint::platform::set_platform(Box::new(Memory)).unwrap();
        let compiled = compile(&root);
        let mut pages: Vec<_> = compiled.components().collect();
        pages.sort_by_key(|page| page.name().to_owned());
        assert!(pages.len() > 50, "{}", pages.len());
        // 建立过一个画面才有语言可选；和程序一样先选语言，再建立要看的画面。
        drop(pages[0].create().unwrap());
        let mut failures = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(language) = languages.get(index / pages.len()) else {
                return failures;
            };
            failures.extend(draw(
                &pages[index % pages.len()],
                language,
                output.as_deref(),
            ));
        }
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
    let compiled = compile(env!("CARGO_MANIFEST_DIR").as_ref());
    for name in ["PreviewMuxAsk", "PreviewModernAsk", "PreviewPanelAsk"] {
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
