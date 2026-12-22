# Differences from G-Helper

Compared with G-Helper commit `ddece35f5cb3`.

## Missing

A review on 2026-12-22 compared about 715 behaviors with the source and found about 120 new
differences. 0.295.1 fixes all of them except those listed on this page. The review read code, so it
may have missed some, and most of the fixes need hardware that was not available.

- If the driver does not answer when Windows starts, the charge limit is not set through WMI.
- The `debug` setting, which opens G-Helper's panel for sending raw ACPI writes, is ignored.
- The overlay chart has no dotted line for the total, no axis line and no cells in the use bars.
- The overlay's position, size and list of values are not taken over from G-Helper's settings.
- G-Helper's `gc` setting is ignored: it controls .NET memory, which this program does not have.

## Different on purpose

- When the firmware rejects a value, the previous one is restored. If that fails, all writes stop
  until the program restarts.
- Fan curves end at 100 °C at most, with points at least 1 °C apart and the last one at 60 % or more.
- After an unexpected shutdown, a saved undervolt is not applied automatically.
- On AMD models whose firmware offers no power endpoint, CPU power limits are written through PawnIO,
  as in G-Helper.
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

## Tested

All tests were on one GA401QM with BIOS `GA401QM.416` and Windows 11. The keyboard light cannot
report its state, so its effects were only sent.

| Feature | Result |
| --- | --- |
| Silent, Balanced, Turbo | Accepted by the firmware |
| Fan curves | Accepted by the firmware |
| CPU boost, saved with the mode | Read back from Windows |
| CPU power limits | Read back through PawnIO |
| Charge limit | Accepted by the firmware |
| Eco and Standard | Read back from the firmware, and the GPU was usable again |
| GPU clocks | Read back from the driver |
| CPU temperature limit | Read back through PawnIO |
| Battery report and tray icon options | Worked |
| Unplugging and plugging in the charger | Mode and refresh rate followed |
| Waking from Modern Standby | Mode applied again |
| Start at sign-in after a reboot | Worked |

After leaving Eco, Windows may set up the NVIDIA driver again, which took between 5 and more than
16 seconds. After two changes 4 seconds apart, the GPU was unusable until the next reboot. The
cause is not known, so wait a while between changes.

## Not tested

- Every other laptop model, and Windows 10
- The additions in 0.295 and 0.295.1, apart from the rows above. Most need hardware that the GA401QM lacks.
- AMD discrete GPUs, and CPU power on Intel through PawnIO
- Restarting with administrator rights when Windows asks for them
- Ultimate mode (MUX), RGB lighting, a middle fan, GPU power limits and fan hysteresis
- CPU power limits, iGPU undervolting and per-core undervolting through PawnIO
- ASUS mice, keyboards and headsets, AniMe Matrix, Slash, ROG Ally and XG Mobile. Their windows
  were opened with simulated devices, and unit tests cover the packets.
- USB-C charging, closing the lid, hibernation and long-term undervolting
