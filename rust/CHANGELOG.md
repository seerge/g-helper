# Changelog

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
