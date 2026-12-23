# GHelper_Rust

![GHelper_Rust：从托盘打开的面板和风扇窗口](docs/images/hero.png)

[G-Helper](https://github.com/seerge/g-helper) 的 Rust 移植版，用于 ASUS 笔记本。只有一个可执行文件，不需要
.NET 运行时，逻辑与 G-Helper 0.295（提交 `ddece35f5cb3`）一致。它不是 ASUS 官方产品，也不是 G-Helper 的官方版本。[English](README.md)

> [!WARNING]
> 只实测过一台笔记本：ROG Zephyrus G14 GA401QM，BIOS `GA401QM.416`，Windows 11。
> 其他型号和设备的功能都照 G-Helper 源码移植，没有实测。本程序会写入固件，风险自负。

## 资源占用

![与 G-Helper 对比 CPU、内存和磁盘占用](docs/images/footprint.zh-CN.svg)

| 只有托盘图标 | Rust 版 | G-Helper |
| --- | ---: | ---: |
| 刚启动后 60 秒内的 CPU 时间 | 16 ms | 422 ms |
| 内存，工作集，刚启动后 | 26.0 MB | 113.3 MB |
| 内存，工作集，过一段时间 | 4.3 MB | 16.8 MB |
| 内存，私有内存，刚启动后 | 7.3 MB | 37.2 MB |
| 内存，私有内存，过一段时间 | 12.6 MB | 35.3 MB |
| 磁盘，程序 | 21.9 MB | 5.9 MB |
| 磁盘，.NET 10 桌面运行时 | 不需要 | 170.8 MB，可与其他程序共用 |

CPU 和内存在 GA401QM 上测量。Rust 版每次发布都重新量，NVIDIA 显卡开着：“刚启动后”从启动 20 秒后量起，
“过一段时间”是窗口打开又关掉的 15 秒后，每个数字都取两次中较高的。G-Helper 0.291 在两天各量过一次：
一次在启动后不到一分钟，一次在它已经运行了一段时间之后。后一次的 20 秒里量不到 CPU 时间，所以两个程序闲
下来以后，CPU 时间几乎没有差别。两个程序在窗口关掉后都会把内存还给 Windows，工作集说明不了多少，比较私有
内存更准。

浮层或“所有读数”页要显示显卡功耗时会加载 NVIDIA 的 NVML，约多占 12 MB，重启程序后才释放。磁盘大小取自
G-Helper 0.295 和 .NET 10.0.16。

## 新版界面

| 风扇和功耗 | 设置 |
| --- | --- |
| ![风扇曲线、功耗上限、显卡频率和降压](docs/images/fans.png) | ![自动化和按键绑定](docs/images/settings.png) |

## 功能

- 性能模式和自定义模式；风扇曲线、功耗上限、CPU 睿频、Windows 电源模式、显卡频率和功耗按模式分别保存
- 显卡模式：Eco、Standard、Optimized、Ultimate
- 刷新率、画面模式、充电上限、键盘灯、按键绑定、游戏浮层
- 未实测：单个按键的颜色、ScreenPad、OLED 调光、方向键锁定、触摸屏、数字键盘，以及其他只有部分机型才有的设置
- 装有 [PawnIO](https://pawnio.eu/) 驱动时，可设置 CPU 温度上限和降压
- 未实测：ASUS 鼠标、键盘、耳机，AniMe Matrix、Slash、ROG Ally、XG Mobile

有两套界面，随时可以切换。经典版的外观与 G-Helper 一样；新版从托盘打开，并保留可以撤销的改动记录。与 G-Helper 一样，
显示哪些功能由固件的回应决定，改动立刻生效。

缺少什么、哪里不同、测过什么，见[差异列表](docs/differences.md)（英文）。各版本的改动见[更新日志](CHANGELOG.md)。
从 0.295.3 起，每个版本都附有测试结果 `TEST-RESULTS.txt`（英文）。

## 下载

从 [Releases](https://github.com/medking82/g-helper/releases) 下载 `GHelper_Rust.exe`，直接运行，不需要安装。
放在哪个文件夹都可以，设置保存在 `%APPDATA%\asus-laptop-control`；程序旁边有 `asus-laptop-control.json` 时用那一份。
第一次运行会沿用 G-Helper 的设置。程序没有签名，第一次运行时 Windows 可能会提醒。

有新版本时，程序会问要不要下载，然后替换自己的文件并重新启动。不想检查更新时，先退出程序，再把
`settings.json` 里的 `"skip_updates"` 设为 `true`。

## 使用前

- 先退出 G-Helper。`GHelper.exe` 运行时，本程序不写入任何设置。
- 需要 ASUS System Control Interface 驱动，没有时只能读取。
- 显卡频率和浮层里的帧率需要管理员权限。与 G-Helper 一样，改动这类设置时，程序会在你同意后以管理员身份重新启动。
- 还没有设置过的值，会从已有的 G-Helper 配置读取。

## 编译

用 [rustup](https://rustup.rs/) 安装 Rust，并安装 Visual Studio 的 C++ 生成工具，然后在本目录运行：

```powershell
cargo build --release --locked -p asus-laptop-control
```

程序在 `target\release\asus-laptop-control.exe`，可以直接运行。要安装或更新到 Program Files，以管理员身份运行：

```powershell
powershell -ExecutionPolicy Bypass -File tools\app\install.ps1 -Source target\release\asus-laptop-control.exe
```

测试也能在 Linux 上运行：`cargo test --workspace`。

## 许可证

与 G-Helper 一样是 GPL-3.0。取自其他项目的部分见 [NOTICE](NOTICE)。
