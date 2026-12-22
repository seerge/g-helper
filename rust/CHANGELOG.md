# Changelog

## 0.295.2 (2026-12-23)

The remaining small differences from G-Helper 0.295.

- Overlay: the dotted line for total power, the axis line, use bars in cells, and G-Helper's text sizes and spacing. It stops while the display is off and keeps its chart when you turn it off and on.
- If the ASUS driver does not answer when Windows starts, the saved charge limit is set through WMI. Untested.
- `"debug": 1` shows G-Helper's panel for sending ACPI commands. Wrong values can change fan or power settings, and nothing is undone.
- On-screen messages have G-Helper's size, place and look, and no longer take the focus.
- The tray menu has headings, and its tooltip shows the same text as G-Helper's.
- Readings are refreshed every 2 seconds, and memory is returned to Windows when the window closes. `gc` set to 0 turns that off.
- The new interface has the Donate button, and its temperature limit follows Fahrenheit.
- Fixed: the saved color gamut was written at every start, and `sensors_always` stopped working once the window was hidden.

[What is still different](docs/differences.md)

### 中文

补上与 G-Helper 0.295 之间剩下的小差异。

- 浮层：总功耗虚线、坐标轴线、分格的占用条，以及与 G-Helper 相同的字号和间距。屏幕关闭时停止，关掉再打开后图表仍在。
- 开机时 ASUS 驱动没有回应，会改经 WMI 设置已保存的充电上限。未经实测。
- `"debug": 1` 会显示 G-Helper 的 ACPI 指令面板。写错数值可能改变风扇或电源设置，而且不会自动还原。
- 屏幕提示的大小、位置和外观与 G-Helper 相同，也不再抢走焦点。
- 托盘菜单加上分组标题，托盘提示文字与 G-Helper 相同。
- 读数每 2 秒更新一次；关闭窗口后把内存还给 Windows，`gc` 设为 0 可以关掉。
- 新版界面有捐款按钮，温度上限也会跟随华氏度显示。
- 修正：每次启动都会写入保存的色域；窗口隐藏后 `sensors_always` 不再有效。

[还有哪些不同](docs/differences.md)（英文）

## 0.295.1 (2026-12-22)

G-Helper is still at 0.295. This version fixes the differences found by comparing the port with its source again. They were not listed before. Tested on a GA401QM; what needs other hardware follows the source and is untested.

Settings that were wrong or lost:

- The CPU boost choice is saved with each performance mode. PCIe and standby network choices are saved too.
- No charge limit is written until you set one, so a limit set in MyASUS stays.
- M key bindings are written to the keyboard again after a restart or wake.
- When there are no settings yet, they are taken over from G-Helper, including GPU mode, which was swapped on some models. A damaged settings file is restored from a backup.
- If the firmware refuses a mode, the other settings of that mode are still applied.

Added:

- AMD discrete GPUs: readings, detection of programs in use, and Eco.
- **Stop GPU Applications** on models without Eco.
- Other sources for CPU temperature and power when the firmware reports none.
- Frame rate in the overlay on Windows 10, and overlay colors, battery choice, background opacity and reset.
- After you choose something that needs administrator rights, Windows asks for them and the program restarts, as in G-Helper.
- Fan speeds in percent, Fahrenheit in charts and the tray, 28 preset colors, hints for the buttons, pictures in the on-screen messages, and dragging all curve points with Shift.
- A settings file named `asus-laptop-control.json` next to the program is used if it exists.
- The settings `backlight_type`, `clamshell_delay`, `fan_scale`, `keyboard_timeout_refresh`, `no_gpu`, `no_rgb`, `overlay_exclude`, `refresh_delay`, `ui_mode` and `usb_packet_logger` now work.

[What is still different](docs/differences.md)

### 中文

G-Helper 仍是 0.295。这个版本修正重新逐项对照源码后找到的差异，这些差异之前没有列出。已在 GA401QM 上测试；需要其他硬件的部分照源码移植，未经实测。

原来写错或没保存的设置：

- CPU 睿频会随性能模式保存；PCIe 省电和待机联网的选择也会保存。
- 没设过充电上限时不再写入，MyASUS 里设好的上限不会被改掉。
- 重启或唤醒后，M 键设置会重新写进键盘。
- 还没有设置时，会沿用 G-Helper 的设置；部分机型的显卡模式之前会读反，已修正。设置文件损坏时从备份恢复。
- 固件拒绝某个模式时，该模式的其他设置仍会套用。

新增：

- AMD 独显：读数、检测正在使用的程序，以及 Eco。
- 没有 Eco 的机型有“停止使用 GPU 的程序”按钮。
- 固件没有回报 CPU 温度或功耗时，改用其他来源。
- Windows 10 的浮层可以显示帧率；浮层可以调颜色、电池显示、背景透明度和重置。
- 选择需要管理员权限的项目后，Windows 会询问，程序随后重新启动，与 G-Helper 相同。
- 风扇可显示百分比，图表和托盘支持华氏度，28 个预设颜色，按钮提示，屏幕提示带图标，按住 Shift 可同时拖动曲线上的所有点。
- 程序旁边有 `asus-laptop-control.json` 时，使用这个设置文件。
- 配置文件里的 `backlight_type`、`clamshell_delay`、`fan_scale`、`keyboard_timeout_refresh`、`no_gpu`、`no_rgb`、`overlay_exclude`、`refresh_delay`、`ui_mode` 和 `usb_packet_logger` 现在有效。

[还有哪些不同](docs/differences.md)（英文）

## 0.295 (2026-12-22)

The version number now follows G-Helper: this version ports 0.295 and the two commits after it. A third number, as in 0.295.1, marks changes to the Rust port only. The version before this one was 0.3.0.

This version adds the G-Helper features that were still missing. The earlier list of missing features was incomplete. Most of these depend on hardware that was not available, so they follow the source and are untested.

- Keyboard: colors for single keys, and lighting on the models that only support Windows Dynamic Lighting (S560, M540 and UX760).
- Screen: ScreenPad brightness, OLED dimming, multi-zone and mini LED choices, FHD mode on dual-mode panels, and color profiles.
- Extra settings: arrow lock, touchscreen, number pad, status LED, ambient light sensor, CPU cores and memory for the integrated GPU, each only where the laptop reports it.
- AMD: CPU power limits, undervolting per core and for the integrated GPU through PawnIO, for models whose firmware offers no power setting.
- GPU: recovery when the laptop starts with the GPU half switched off, and wider clock limits for models that allow them.
- Battery report, a notice when Windows energy saver is on, and an offer to open ASUS's uninstaller when Armoury Crate is running.
- Tray: a black and white icon, and an icon that follows the performance mode.
- More of G-Helper's settings that are only in its configuration file now work. [The rest are listed here](docs/differences.md).

### 中文

版本号改为与 G-Helper 一致：这个版本移植的是 0.295 和它之后的两个提交。只改 Rust 版时才加第三位，例如 0.295.1。上一个版本是 0.3.0。

这个版本补上之前还缺的 G-Helper 功能。之前列出的缺少项目并不完整。这些功能大多要特定硬件才能测，手边没有，所以是照源码移植，未经实测。

- 键盘：单个按键的颜色；只支持 Windows 动态光效的机型（S560、M540、UX760）也能调灯光。
- 屏幕：ScreenPad 亮度、OLED 调光、多分区与 Mini LED 选项、双模式屏幕的 FHD 模式，以及颜色配置文件。
- 更多设置：方向键锁定、触摸屏、数字键盘、状态灯、环境光传感器、CPU 核心数和核显内存。电脑回报支持才会显示。
- AMD：固件没有提供功耗设置的机型，可以经 PawnIO 调 CPU 功耗上限、逐核降压和核显降压。
- 显卡：开机时显卡处于半关闭状态会自动恢复；允许更大范围的机型，频率限制也跟着放宽。
- 电池报告；Windows 节能模式打开时会提示；Armoury Crate 正在运行时，可以打开 ASUS 的卸载程序。
- 托盘：黑白图标，以及随性能模式变色的图标。
- G-Helper 只写在配置文件里的设置，现在支持得更多。[还不支持的列在这里](docs/differences.md)（英文）。

## 0.3.0 (2026-12-22)

- The program can update itself. As in G-Helper, it checks GitHub when its window opens, at most once in 12 hours, and asks before it downloads. **No** skips that version. The version number in the window also starts the update, or opens the releases when there is none.
- The name is now written GHelper_Rust everywhere.
- 0.2.0 cannot update itself, so download this version once by hand.

### 中文

- 程序可以更新自己。与 G-Helper 一样，打开窗口时查询 GitHub，12 小时最多一次，下载前会先问；选“否”就跳过这个版本。点窗口里的版本号也能更新，没有新版本时会打开发布页。
- 名称统一写成 GHelper_Rust。
- 0.2.0 还不能自动更新，这个版本要手动下载一次。

## 0.2.0 (2026-12-22)

The first version with a download.

- The program is now called GHelper_Rust and is a single file, `GHelper_Rust.exe`, that runs from any folder. It no longer needs the Visual C++ runtime.
- It uses less memory in the tray: 7 MB of private memory instead of 22 MB on the GA401QM. The NVIDIA libraries are loaded only while they are needed.
- Fixed: function keys that arrive as Windows events, which G-Helper's source uses mainly for TUF, Vivobook and Zenbook, were not received unless the program ran as administrator.
- Fixed: running another copy took over the startup task. As in G-Helper, the task now moves only when its program is missing or older.

### 中文

第一个提供下载的版本。

- 程序改名为 GHelper_Rust，只有一个文件 `GHelper_Rust.exe`，放在任何文件夹都能运行，也不再需要 VC++ 运行库。
- 在托盘时占用的内存更少：GA401QM 上私有内存从 22 MB 降到 7 MB。NVIDIA 的程序库只在用到时加载。
- 修复：不以管理员身份运行时，收不到经 Windows 事件传来的功能键（按 G-Helper 源码，主要是 TUF、Vivobook 和 Zenbook）。
- 修复：运行另一份程序会抢走开机启动任务。现在与 G-Helper 一样，只在任务里的程序不存在或版本较旧时才改。

## 0.1.0 (2026-12-22)

The first public source, without a download. It ports G-Helper commit `ddece35f5cb3`, with a classic
interface and a new one. [Differences from G-Helper](docs/differences.md)

首次公开的源码，没有提供下载。移植自 G-Helper 提交 `ddece35f5cb3`，有经典版和新版两套界面。
