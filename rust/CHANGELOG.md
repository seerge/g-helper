# Changelog

## 0.295.4 (2026-12-23)

Fixed:

- While a question such as "restart now?" was open, changes that were waiting for their turn were not written.
  If you then changed the same setting again, the old value could be written last.

### 中文

修正：

- “现在重启吗？”这类问题还没回答时，排着队的改动不会写入。这时再改同一项设置，最后写下的可能是旧值。

## 0.295.3 (2026-12-23)

Fixed:

- Color profiles could not be downloaded on any model. The address had one letter in the wrong case.
- In languages with a decimal comma, such as German and French, the fan charts showed the points without
  the lines.
- In the new interface of 0.295.2, the names of the performance modes overlapped, because the button beside
  them took too much room.
- On models with many power limits, the fan chart of the new interface was too low to read. The window is
  now taller there.
- The Updates window looked for NUC models under the wrong name.
- The new interface listed the mode applied at startup as a change from a mode to itself.
- Closing a message no longer answers a question that was open behind it.
- The ROG Ally window showed a picture of a mouse.
- When the firmware refused one setting of a performance mode, the settings after it were not applied.
- The switch for the boot sound was missing on models whose firmware does not report its state.
- A click was lost if new readings arrived, every one to two seconds, while the button was held down. This
  concerned the GPU mode buttons and the tabs of the fan window in the classic interface, and the slider
  for the GPU clock limit in the new one.
- In the new interface, the lists for the CPU boost and the Windows power mode closed by themselves.
- If you changed a fan curve, CPU power limit or GPU clock again while the previous change was still being
  written, the curve or slider could jump back, and a later edit could be lost. On FX507, FX517, FX707 and
  GU605M each edit of a curve also held up the next change for a second.
- If you changed a fan curve or CPU power limit within about a second after a performance mode was chosen
  or applied again, the old one could be written last. The window then showed values that were not in effect.
- If a fan curve, power limit or GPU clock could not be written, choosing the same value again did nothing.
- In the classic interface, the program could crash if you closed the window of an accessory while a list
  in it was open, and then opened another accessory.
- GPU clocks could not be set while the NVIDIA GPU was asleep, and a mode with saved GPU clocks took
  longer to apply.
- If the firmware refused the saved fan curve or power limits, all writes stopped after the fans were
  measured, until a restart.
- On models that need a fan curve for power limits, a refused curve also kept the limits from being written.
- In number fields, a number that had just been typed was lost when you clicked the arrows, the **+** and
  **−** buttons, another tab, DPI slot or profile. The DPI field of a mouse did not follow its slider and
  brought the old number back.
- Fields for key commands, clock formats and AniMe Matrix texts could show an old text, for example after
  Enter, **Reset** or a change of tab. The next letter then overwrote what was stored.
- **Undo** after a change of mode wrote into the mode selected now. It is now offered only in the mode that
  was changed. For the performance mode itself, it is offered only for the latest change.
- **Undo** of the fPPT limit did not restore the other two limits that had moved with it.
- A setting that was still being written could end up in the wrong mode if you changed or removed the mode
  meanwhile.
- If you changed one GPU clock offset right after the other, the first went back to its old value.
- On models that charge to 60–80 % or 100 %, the charge slider could show a limit that was not set, and
  the arrow keys did not get from 80 % to 100 %.
- The arrow keys changed nothing on the DPI slider of a mouse.
- If you typed a text for the AniMe Matrix and chose another picture at once, the window showed the
  controls of the wrong picture.
- The tips for **Auto** and **60Hz** were in English in the other 19 languages.
- In the classic interface, a long title such as a German mode name was drawn over the temperature
  beside it.

Closer to G-Helper:

- On-screen messages and questions use G-Helper's translations in the other 19 languages. They were in English.
- On the Advanced page, the red box shows what the processor answered after **Apply**. The headings and the order of the controls follow G-Helper, on the GPU page too.
- Changing the GPU mode and measuring the fans show their progress in the places where G-Helper shows it.
- The ROG Ally window has G-Helper's picture, button names and button order.
- Some keys, sliders and buttons, and the names for screen readers, read as in G-Helper.
- Long button names wrap to a second line, as in G-Helper. They were cut, for example in German.
- Questions have the **Yes** button on the left, and Enter presses it. The buttons were the other way round.
- After Eco or Standard is chosen, the refresh rate, the check of the GPU and the performance mode follow in
  G-Helper's order, also when the switch fails.
- The option for the NVIDIA services restarts both of them, waits 30 seconds at most for each, and is only
  shown with an NVIDIA GPU.
- Power values that you see but have never changed are applied together with the ones you changed.
- The CPU power sliders push each other while you drag, not only when you let go.
- The knob of a slider in the classic interface follows the pointer and changes its size, as in G-Helper.
- In the classic interface, the arrow keys change a list after you click it, not only after Tab.
- The mouse wheel and the Up and Down keys change a number field that has the focus. A typed DPI is rounded
  to the nearest step.
- XG Mobile gets the fan curve that its chart shows, without a change to the curve first.
- The time after which the keyboard light turns off can be typed, and nothing is written until you set it.
- The GPU temperature limit follows Fahrenheit, and the battery never shows more than 100 %.
- About 30 smaller differences in when and how settings are written. Most concern models that were not
  available for testing.

Corrected in the README:

- The CPU time and working set of G-Helper were measured less than a minute after its start, when both
  are much higher than later. The table now shows a second measurement too. Once both programs are idle,
  there is hardly a difference in CPU time, and the port uses less private memory.
- The program and .NET sizes given for G-Helper were about 5 % too high.

[What is still different](docs/differences.md)

### 中文

修正：

- 所有机型都下载不到色彩配置文件，因为网址有一个字母的大小写写错了。
- 德文、法文等用逗号作小数点的语言里，风扇曲线图只有点，没有线。
- 0.295.2 的新版界面里，旁边的按钮占了太多位置，性能模式的名称叠在一起。
- 功耗项目多的机型，新版界面的风扇曲线图被压得太矮，看不清。现在窗口会变高。
- 更新窗口用错误的名称查询 NUC 机型。
- 新版界面把启动时套用的模式记成“从平衡改为平衡”。
- 关闭一条消息时，不会再替它后面还没回答的问题作答。
- ROG Ally 窗口显示的是鼠标的图。
- 固件拒绝性能模式里的一项设置时，后面的设置都没有套用。
- 固件不回报开机音效状态的机型，没有显示这个开关。
- 读数每一两秒更新一次，正好在按着鼠标时更新，那一次点击就不算。受影响的是经典版的显卡模式按钮和风扇窗口的
  分页，以及新版的显卡频率上限滑杆。
- 新版界面里，CPU 睿频和 Windows 电源模式的列表会自己关上。
- 上一次改动还在写的时候又改风扇曲线、CPU 功耗上限或显卡频率，曲线或滑杆可能跳回去，后改的可能丢失。
  FX507、FX517、FX707 和 GU605M 每改一次曲线，下一项改动还要多等一秒。
- 选好性能模式或它重新套用后，一秒左右之内又改风扇曲线或 CPU 功耗上限，最后写下的可能是旧值，
  界面显示的却是新值。
- 风扇曲线、功耗上限或显卡频率没有写成时，再选同一个值不会重写。
- 经典版里，外设窗口的列表还开着就关上窗口，再打开另一个外设，程序可能崩溃。
- NVIDIA 显卡休眠时改不了显卡频率；存有显卡频率的模式也要更久才套用。
- 固件拒绝存着的风扇曲线或功耗上限时，测量风扇之后所有写入都会停止，要重启程序才恢复。
- 有的机型要有风扇曲线才接受功耗上限；曲线被拒绝时，功耗上限也没有写。
- 数字框里刚输入的数字，点箭头、加减号、别的页、别的 DPI 档或配置就丢了。鼠标的 DPI 框不跟随滑杆，离开时又
  写回旧的数字。
- 按键命令、时钟格式和 AniMe Matrix 文字的输入框，有时显示旧的文字，例如按 Enter、按**重置**或换页以后。
  接着打的字就会盖掉已经保存的内容。
- 换了模式以后按**撤销**，写进的是现在这个模式。现在只在改动时的模式里才能撤销。切换模式本身，只有最近
  一次可以撤销。
- 撤销 fPPT 时，跟着它变的另外两个上限没有恢复。
- 设置还没写完就换了模式或删掉那个模式时，可能存进别的模式。
- 刚改完一个显卡频率偏移就改另一个时，前一个会变回原来的值。
- 充电上限只有 60–80% 和 100% 的机型，滑杆可能停在没有生效的值，方向键也不能从 80% 到 100%。
- 方向键改不了鼠标的 DPI 滑杆。
- 给 AniMe Matrix 输入文字后马上选别的画面时，窗口显示的是另一种画面的设置。
- 其他 19 种语言里，**自动**和 **60Hz** 的提示是英文。
- 经典版里太长的标题（例如德文的模式名称）和旁边的温度叠在一起。

更接近 G-Helper：

- 其他 19 种语言的屏幕提示和询问改用 G-Helper 的译文，之前是英文。
- “高级”页按下**应用**后，红框会显示处理器的回应。各项的标题和次序与 G-Helper 相同，GPU 页也一样。
- 切换显卡模式和测量风扇时，进度显示在与 G-Helper 相同的位置。
- ROG Ally 窗口用 G-Helper 的机身图、按键名称和次序。
- 部分按键、滑杆和按钮的文字，以及读屏软件读到的名称，改为与 G-Helper 相同。
- 按钮的名称太长时和 G-Helper 一样换行；之前会被截短，例如德文。
- 询问时“是”在左边，按 Enter 就是选它；之前左右相反。
- 切换 Eco 或 Standard 后，刷新率、显卡检查和性能模式的次序与 G-Helper 相同，没有切换成功也会做。
- NVIDIA 服务的选项会重启两个服务，每个最多等 30 秒；只有 NVIDIA 显卡才显示。
- 画面上有、但你没有改过的功耗数值，会和改过的一起套用。
- CPU 的功耗滑杆在拖动时就互相推动，不用等到松开。
- 经典版滑杆的旋钮跟着指针走，大小也会变，与 G-Helper 相同。
- 经典版的列表点过以后就能用方向键换，不用先按 Tab。
- 数字框有焦点时，可以用滚轮和上下方向键改数字。输入的 DPI 取最接近的一格。
- XG Mobile 会用图上显示的风扇曲线，不必先改动曲线。
- 键盘灯自动关闭的时间可以直接输入，没有设过就不写入。
- GPU 温度上限也跟随华氏设置；电池最多显示 100%。
- 另有约 30 处较小的差异，都是设置在什么时候、怎样写入。多数涉及没有实机可以测试的机型。

README 更正：

- G-Helper 的 CPU 时间和工作集是在它启动后不到一分钟量的，那时两者都比之后高很多。表格现在也列出另一次
  测量。两个程序闲下来以后，CPU 时间几乎没有差别，Rust 版的私有内存较少。
- G-Helper 的程序和 .NET 大小之前多写了约 5%。

[还有哪些不同](docs/differences.md)（英文）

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
