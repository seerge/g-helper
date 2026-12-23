# Differences from G-Helper

Compared with G-Helper commit `ddece35f5cb3`.

## Missing

No missing feature is known at the moment. This page said the same before and was wrong, so there may
be more. Most of the code needs hardware that was not available. These checks were made, and what
they found is fixed apart from the differences below:

- A review on 2026-12-22 compared about 715 behaviors with the source and found about 120 differences.
- On 2026-12-23 a script found more, among them that color profiles could not be downloaded. It checks
  that every setting, model name, message, web address and longer hexadecimal number in G-Helper's
  source is also in the port. It is `tools/codegen/compare_source.py`, and `skipped.tsv` beside it
  gives the reason for each exception. It compares names, not behavior.
- On the same day, a search for ported functions that the program never called led to about 45 more.
- Six reviews of the changes for 0.295.3, the last one cut short, then confirmed about 60 mistakes, some
  of them older. The last ones concerned sliders, number fields, and changes made while another setting is being written.

## Different on purpose

- When the firmware rejects a value, the previous one or the default of the performance mode is
  restored. If that fails, all writes stop until the program restarts.
- When you edit a fan curve, it ends at 100 °C at most, with points at least 1 °C apart and the last
  one at 60 % or more. A curve from G-Helper that breaks these limits is not taken over. Curves from
  the firmware are written unchanged.
- After an unexpected shutdown, a saved undervolt is not applied automatically.
- Nothing is written while `GHelper.exe` or another program that changes the same settings is running.
- Failed writes are shown on the screen. The new interface lists changes and can undo them.
- Color profiles are downloaded from ASUS only when you ask for them.
- If the firmware refuses a MUX change, the laptop is not restarted.
- Updates come from the releases of this fork. If administrator rights are needed
  to replace its file and you refuse, the program keeps running.
- Starting the program again shows the running copy. G-Helper replaces it.
- The brightness and sleep keys use Windows functions instead of the ASUS driver.
- Nothing is written to the firmware watchdog.
- If the ASUS driver is missing, the program shows the same question as G-Helper but stays open and
  only reads.
- The default CPU temperature limit of the Ryzen 9 5900HS is 93 °C, as read from the processor.
  G-Helper uses 96 °C.
- A sleeping NVIDIA GPU is not woken to read its temperature. The value from the firmware is shown.
- A version of G-Helper that you chose to skip is not skipped here, because the updates differ.
- After clamshell mode, the lid action you had before comes back, even if it was "do nothing".
- The windows for accessories, AniMe Matrix, Slash and ROG Ally have G-Helper's controls but share one
  layout.
- The tray menu also has **Open** and an entry that switches between the two interfaces.
- On-screen messages get wider when their text would not fit.
- A click on a slider does not give it the keyboard focus. Press Tab to reach it.
- If the mode changes while a change of a power limit, fan curve or GPU clock, or **Factory Defaults**, still
  waits for another write, it is dropped. G-Helper stores it for the mode you left.
- Texts that only the new interface has are in English and Chinese. The other 19 languages show them
  in English, next to G-Helper's translations.
- The `debug` panel sends nothing while writes are locked. Like G-Helper's, it checks and undoes
  nothing, so a wrong value can change fan or power settings.

## Tested

All tests were on one GA401QM with BIOS `GA401QM.416` and Windows 11. A script repeats the first part
with the file of each release since 0.295.3, and `TEST-RESULTS.txt` in the release has every step:

| Feature | Result |
| --- | --- |
| Silent, Balanced, Turbo | Accepted by the firmware, and the Windows power mode followed |
| Fan curves and CPU power limits, on and off | Accepted by the firmware |
| GPU clock limit while the GPU sleeps | Accepted by the driver |
| 60 Hz and 120 Hz | Read back from Windows |
| Eco and Standard | Read back from the firmware, and the GPU was usable again |
| Boot sound | Read back from the firmware |
| Keyboard brightness | Sent. The keyboard cannot report it |
| Both interfaces | Every main window opened, and the program quit without an error |

These were tested separately, by hand or with a script, and some of them only with earlier versions:

| Feature | Result |
| --- | --- |
| CPU power and temperature limits | Read back through PawnIO |
| CPU boost, saved with the mode | Read back from Windows |
| Charge limit | Accepted by the firmware |
| GPU clock offsets | Read back from the driver |
| NVIDIA services with Eco and Standard | Stopped and started, and the GPU was usable again |
| Battery report and tray icon options | Worked |
| Overlay, on-screen messages and the `debug` panel | Worked |
| Number fields, sliders and **Undo**, with the mouse, the wheel and the keyboard | The stored values matched what was entered |
| A fan curve, a power limit and GPU clocks changed again while an earlier change was being written | The latest values were shown and stored |
| Unplugging and plugging in the charger | Mode and refresh rate followed |
| Waking from Modern Standby | Mode applied again |
| Start at sign-in after a reboot | Worked |

After leaving Eco, Windows may set up the NVIDIA driver again, which took between 5 and more than
16 seconds. After two changes 4 seconds apart, the GPU was unusable until the next reboot. The
cause is not known, so wait a while between changes.

## Not tested

- Every other laptop model, and Windows 10
- The additions since 0.295, apart from the rows above. Most need hardware that the GA401QM lacks.
- AMD discrete GPUs, and CPU power on Intel through PawnIO
- Restarting with administrator rights when Windows asks for them
- Setting the charge limit through WMI at startup when the ASUS driver does not answer
- Ultimate mode (MUX), RGB lighting, a middle fan, GPU power limits and fan hysteresis
- CPU power limits, iGPU undervolting and per-core undervolting through PawnIO
- ASUS mice, keyboards and headsets, AniMe Matrix, Slash, ROG Ally and XG Mobile. Their windows
  were opened with simulated devices, and unit tests cover the packets.
- USB-C charging, closing the lid, hibernation and long-term undervolting
