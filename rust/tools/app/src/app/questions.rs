//! 会打断使用者的问题，每一种对应源码的一个 `MessageBox.Show(…, YesNo)`；其他改动按下就写。
//! 窗口只能经 `Core::ask` 提问，写入本身不带任何确认文字，所以要多问一件事，
//! 就得先在这里加一种并写明它在源码的哪里。

use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Question {
    /// `SetGPUMode`：换成独显输出，或者离开。
    UltimateOn,
    UltimateOff,
    /// `ToogleFHD`。
    DisplayMode,
    /// `ButtonCores_Click` 写入之前，`ComboAPU_SelectedIndexChanged` 写入之后。
    Restart,
    /// `AutoGPUMode`：独显正在使用，或者接着外接屏幕。
    GpuInUse,
    ExternalDisplay,
    /// `ToggleXGM`：从窗口断开。
    XgMobile,
    /// `ButtonArmoury_Click`。
    Armoury,
    /// `Program.Main`：连不上 ASUS ACPI。
    Driver,
    /// `CheckForUpdatesAsync`。
    Update,
}

impl Question {
    /// 写入之前要先问的；其他写入按下就执行。
    pub(super) fn before(action: Action) -> Option<Self> {
        match action {
            Action::GpuMux(2) => Some(Self::UltimateOn),
            Action::GpuMux(_) => Some(Self::UltimateOff),
            Action::Option(Choice::Fhd(_)) => Some(Self::DisplayMode),
            Action::Option(Choice::Cores(..)) => Some(Self::Restart),
            _ => None,
        }
    }

    /// 标题和内容，照抄源码。`version`：找到的新版本。
    pub(super) fn text(self, version: &str) -> (String, String) {
        let reboot = || t!("Reboot now?", "立即重新啟動？", "现在重启吗？");
        let eco = || t!("Eco Mode", "節能模式", "节能模式");
        match self {
            Self::UltimateOn => (
                reboot(),
                t!(
                    "Ultimate Mode requires restart",
                    "獨顯輸出需要重新啟動",
                    "切换到独显直连需要重启"
                ),
            ),
            Self::UltimateOff => (
                reboot(),
                t!(
                    "Switching off Ultimate Mode requires restart",
                    "關閉獨顯輸出需要重新啟動",
                    "关闭独显直连需要重启"
                ),
            ),
            Self::DisplayMode => (
                reboot(),
                t!(
                    "Changing display mode requires reboot",
                    "變更顯示解析度需要重新啟動",
                    "更改显示分辨率需要重启"
                ),
            ),
            Self::Restart => (
                t!("Restart now?", "現在重新啟動？", "现在重启？"),
                t!(
                    "Restart your device to apply changes",
                    "重新啟動裝置以套用變更",
                    "重新启动设备以应用更改"
                ),
            ),
            Self::GpuInUse => (
                eco(),
                t!(
                    "Looks like GPU is in heavy use, disable it?",
                    "顯示卡似乎正在使用，要停用嗎？",
                    "显卡似乎正在使用，要禁用吗？"
                ),
            ),
            Self::ExternalDisplay => (
                eco(),
                t!(
                    "Looks like external screen is connected to GPU, disable GPU anyway?",
                    "外接螢幕似乎接在顯示卡上，仍要停用顯示卡嗎？",
                    "外接屏幕似乎接在显卡上，仍要禁用显卡吗？"
                ),
            ),
            Self::XgMobile => (
                t!("Disabling XG Mobile", "停用 XG Mobile", "停用 XG Mobile"),
                t!(
                    "Did you close all applications running on XG Mobile?",
                    "已關閉所有在 XG Mobile 上執行的程式嗎？",
                    "已关闭所有在 XG Mobile 上运行的程序吗？"
                ),
            ),
            Self::Armoury => (
                String::from("Armoury Crate"),
                t!(
                    "Armoury Crate is active, download official uninstaller app?",
                    "Armoury Crate 正在執行，要下載官方的解除安裝程式嗎？",
                    "Armoury Crate 正在运行，要下载官方的卸载程序吗？"
                ),
            ),
            Self::Driver => (
                t!("Startup Error", "啟動錯誤", "启动错误"),
                t!(
                    "Can't connect to ASUS ACPI. Application can't function without it. Try to install Asus System Control Interface",
                    "無法連結到華碩 ACPI，應用程式無法執行。 請嘗試安裝 Asus System Control Interface",
                    "无法连接到ASUS ACPI。 没有它应用程序将无法运行。 请尝试安装Asus System Control Interface驱动。"
                ),
            ),
            Self::Update => {
                let download = t!("Download", "下載", "下载");
                (
                    t!("Update", "更新", "更新"),
                    format!("{download}: GHelper_Rust {version}?"),
                )
            }
        }
    }
}

impl Core {
    /// 在 `view` 上提问；`write` 是回答“是”之后执行的写入。
    pub(super) fn ask(
        &mut self,
        question: Question,
        view: View,
        write: Option<(Request, Proposal)>,
    ) {
        self.withdraw();
        let version = self.release.as_ref().map(|release| release.version.clone());
        let (title, body) = question.text(&version.unwrap_or_default());
        self.show_dialog(view, true, title, body);
        self.asked = Some((question, write));
    }

    /// 只有一个按钮的说明。
    pub(super) fn message(&mut self, view: View, title: String, body: String) {
        self.withdraw();
        self.show_dialog(view, false, title, body);
        self.push();
    }

    fn show_dialog(&mut self, view: View, question: bool, title: String, body: String) {
        self.dialog = Dialog {
            open: true,
            question,
            title: title.into(),
            body: body.into(),
        };
        self.dialog_view = view;
    }

    /// 还没回答的问题被别的内容盖住，或窗口关了：写入当作没有同意，其余的不算回答。
    pub(super) fn withdraw(&mut self) {
        self.dialog.open = false;
        if let Some((_, Some((request, _)))) = self.asked.take() {
            self.declined(request);
        }
    }

    fn declined(&mut self, request: Request) {
        if matches!(request.action, Action::GpuEco(_)) {
            let control = Arc::clone(&self.control);
            std::thread::spawn(move || control.keep_gpu_mode());
        }
        self.apply_screen(false);
    }

    pub(super) fn answer(&mut self, yes: bool) {
        self.dialog.open = false;
        match self.asked.take() {
            Some((_, Some((request, _)))) if !yes => self.declined(request),
            Some((_, Some((request, proposal)))) if self.queue.writing().is_none() => {
                self.start(request, proposal);
            }
            Some((_, Some((request, _)))) => self.queue.answered(request),
            Some((Question::Update, None)) if yes => self.install_release(),
            Some((Question::Update, None)) => {
                self.prefs.skip_version = self.release.as_ref().map(|found| found.version.clone());
                self.save_prefs();
            }
            Some((Question::Restart, None)) if yes => restart_windows(),
            Some((Question::Armoury, None)) if yes => open_link(ARMOURY_UNINSTALLER),
            Some((Question::Driver, None)) if yes => open_link(DRIVER_HELP),
            _ => {}
        }
        self.push();
        // 排着的里面可能还有要问的，等的就是这个问题。
        self.next();
    }
}

#[cfg(test)]
mod tests {
    use super::Question;
    use crate::control::Action;
    use crate::keyboard_light::KeyboardLight;
    use crate::screen::Choice;

    /// 源码按下就写的，不能多问一次。
    #[test]
    fn only_the_writes_that_ask_in_the_source_ask() {
        for (action, asked) in [
            (Action::GpuMux(2), Question::UltimateOn),
            (Action::GpuMux(0), Question::UltimateOff),
            (Action::GpuMux(1), Question::UltimateOff),
            (Action::Option(Choice::Fhd(1)), Question::DisplayMode),
            (Action::Option(Choice::Cores(1, 1)), Question::Restart),
        ] {
            assert_eq!(Question::before(action), Some(asked), "{action:?}");
        }
        for action in [
            Action::PerformanceMode(1),
            Action::GpuEco(1),
            Action::GpuEco(0),
            Action::XgMobile(false),
            Action::Refresh(60),
            Action::ChargeLimit(80),
            Action::BootSound(true),
            Action::Startup(true),
            Action::CalibrateFans,
            Action::AsusServices(false),
            Action::Keyboard(KeyboardLight::Level(1)),
            Action::Option(Choice::Vram(1)),
        ] {
            assert_eq!(Question::before(action), None, "{action:?}");
        }
    }

    #[test]
    fn the_update_question_names_the_version() {
        let (_, body) = Question::Update.text("0.296");
        assert_eq!(body, "Download: GHelper_Rust 0.296?");
    }
}
