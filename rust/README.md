# GHelper_Rust

![GHelper_Rust: the panel that opens from the tray, and the fan window](docs/images/hero.png)

A Rust port of [G-Helper](https://github.com/seerge/g-helper) for ASUS laptops. It is one
executable, needs no .NET runtime and follows the logic of G-Helper 0.295 (commit `ddece35f5cb3`). It is not an official ASUS
product or an official version of G-Helper. [简体中文](README.zh-CN.md)

> [!WARNING]
> Only one laptop has been tested: ROG Zephyrus G14 GA401QM, BIOS `GA401QM.416`, Windows 11.
> Everything for other models and devices is ported from G-Helper's source and untested.
> This program writes to the firmware. Use it at your own risk.

## Resource use

![CPU, RAM and disk use compared with G-Helper](docs/images/footprint.svg)

| Tray only, window never opened | Rust port | G-Helper |
| --- | ---: | ---: |
| CPU time in 60 seconds | 16 ms | 422 ms |
| RAM, working set | 24.9 MB | 113.3 MB |
| RAM, private memory | 7.3 MB | 37.2 MB |
| Disk, program | 21.5 MB | 6.2 MB |
| Disk, .NET 10 Desktop Runtime | not needed | 179.0 MB, shared with other apps |

CPU and RAM were measured on the GA401QM with the NVIDIA GPU on. G-Helper was measured once.
The port was measured twice, and the higher values are shown. After its classic window had been
opened and closed, it used 12 MB of private memory. Showing GPU power, in the overlay or under
All readings, loads NVIDIA's NVML, which adds about 12 MB until the port restarts. Disk sizes are for
G-Helper 0.295 and .NET 10.0.16. The updater script also keeps the previous version of the port,
which takes another 19 MB.

## The new interface

| Fans and power | Settings |
| --- | --- |
| ![Fan curve, power limits, GPU clocks and undervolt](docs/images/fans.png) | ![Automation and key bindings](docs/images/settings.png) |

## What it does

- Performance modes, including custom ones, with fan curves, power limits, CPU boost, Windows
  power mode, GPU clocks and power per mode
- GPU modes: Eco, Standard, Optimized and Ultimate
- Refresh rate, visual modes, charge limit, keyboard lighting, key bindings and a game overlay
- Untested: colors for single keys, ScreenPad, OLED dimming, arrow lock, touchscreen, number pad
  and other settings that only some models have
- CPU temperature limit and undervolting, if you install the [PawnIO](https://pawnio.eu/) driver
- Untested: ASUS mice, keyboards and headsets, AniMe Matrix, Slash, ROG Ally and XG Mobile

There are two interfaces, and you can switch at any time. The classic one looks like G-Helper.
The new one opens from the tray and keeps a list of changes that you can undo. As in G-Helper,
the firmware's answers decide which features are shown, and a change takes effect at once.

The [list of differences](docs/differences.md) covers what is missing, what behaves differently
and what has been tested. Changes in each version are in the [changelog](CHANGELOG.md).

## Download

Download `GHelper_Rust.exe` from the
[releases](https://github.com/medking82/g-helper/releases) and run it. There is nothing to
install. Keep it in any folder; its settings are in `%APPDATA%\asus-laptop-control`, or in a file
named `asus-laptop-control.json` next to the program if you put one there. On the first start it
takes over your G-Helper settings. It is not signed, so Windows may warn you the first time.

When a new version is out, the program asks whether to download it, and then replaces its own file
and restarts. To turn the check off, quit the program and set
`"skip_updates": true` in `settings.json`.

## Before you start

- Quit G-Helper first. The port does not write anything while `GHelper.exe` is running.
- You need the ASUS System Control Interface driver. Without it the port only reads.
- GPU clocks and the frame rate in the overlay need administrator rights. As in G-Helper, the
  program restarts itself with them after you change such a setting, if you agree.
- The port reads an existing G-Helper configuration for values you have not set yet.

## Build

Install Rust with [rustup](https://rustup.rs/) and the Visual Studio C++ build tools, then run in
this directory:

```powershell
cargo build --release --locked -p asus-laptop-control
```

The program is `target\release\asus-laptop-control.exe`, and you can run it from there. To install or update it in Program Files,
run this as administrator:

```powershell
powershell -ExecutionPolicy Bypass -File tools\app\install.ps1 -Source target\release\asus-laptop-control.exe
```

The tests also run on Linux: `cargo test --workspace`.

## Layout

| Path | Contents |
| --- | --- |
| `crates/asus-planner` | Model rules, packets and the order of steps, without any I/O |
| `crates/asus-acpi` | Reads and writes through the ASUS ACPI driver, with rollback |
| `crates/asus-hid` | Windows HID access |
| `crates/asus-model`, `config-compat` | Model names and G-Helper's configuration |
| `tools/app` | The Windows program and its two interfaces, made with [Slint](https://slint.dev/) |
| `tools/probe` | Command-line tool that only reads and prints JSON |

The port follows G-Helper commit `ddece35f5cb3`. `python3 tools/codegen/compare_source.py <G-Helper folder>`
checks that every setting, model name, text and number in its source is also here;
[`skipped.tsv`](tools/codegen/skipped.tsv) lists the exceptions and the reasons, in Chinese.

## License

GPL-3.0, like G-Helper. See [NOTICE](NOTICE) for the parts taken from other projects.
