# Changelog

## 0.2.0 (2026-12-22)

The first version with a download.

- The program is now called G-Helper-Rust and is a single file, `GHelper_Rust.exe`, that runs from any folder. It no longer needs the Visual C++ runtime.
- It uses less memory in the tray: 7 MB of private memory instead of 22 MB on the GA401QM. The NVIDIA libraries are loaded only while they are needed.
- Fixed: the ROG key and the function keys that arrive as Windows events did nothing unless the program ran as administrator.
- Fixed: running another copy took over the startup task. As in G-Helper, the task now moves only when its program is missing or older.

### 中文

第一个提供下载的版本。

- 程序改名为 G-Helper-Rust，只有一个文件 `GHelper_Rust.exe`，放在任何文件夹都能运行，也不再需要 VC++ 运行库。
- 在托盘时占用的内存更少：GA401QM 上私有内存从 22 MB 降到 7 MB。NVIDIA 的程序库只在用到时加载。
- 修复：不以管理员身份运行时，ROG 键和经 Windows 事件传来的功能键没有反应。
- 修复：运行另一份程序会抢走开机启动任务。现在与 G-Helper 一样，只在任务里的程序不存在或版本较旧时才改。

## 0.1.0 (2026-12-22)

The first public source, without a download. It ports G-Helper commit `ddece35f5cb3`, with a classic
interface and a new one. [Differences from G-Helper](docs/differences.md)

首次公开的源码，没有提供下载。移植自 G-Helper 提交 `ddece35f5cb3`，有经典版和新版两套界面。
