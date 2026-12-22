# Differences from G-Helper

Compared with G-Helper commit `ddece35f5cb3`.

## Missing

Nothing is known to be missing. A review on 2026-12-22 compared about 715 behaviors with the source
and found about 120 new differences. 0.295.1 and 0.295.2 fix them, apart from the ones below. The
review read code, so it may have missed some, and most of the fixes need hardware that was not
available.

## Different on purpose

- When the firmware rejects a value, the previous one is restored. If that fails, all writes stop
  until the program restarts.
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
- The tray menu also has **Open** and an entry that switches between the two interfaces.
- On-screen messages get wider when their text would not fit.
- The `debug` panel sends nothing while writes are locked. Like G-Helper's, it checks and undoes
  nothing, so a wrong value can change fan or power settings.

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
| Overlay, on-screen messages and the `debug` panel | Worked |
| Unplugging and plugging in the charger | Mode and refresh rate followed |
| Waking from Modern Standby | Mode applied again |
| Start at sign-in after a reboot | Worked |

After leaving Eco, Windows may set up the NVIDIA driver again, which took between 5 and more than
16 seconds. After two changes 4 seconds apart, the GPU was unusable until the next reboot. The
cause is not known, so wait a while between changes.

## Not tested

- Every other laptop model, and Windows 10
- The additions in 0.295, 0.295.1 and 0.295.2, apart from the rows above. Most need hardware that the GA401QM lacks.
- AMD discrete GPUs, and CPU power on Intel through PawnIO
- Restarting with administrator rights when Windows asks for them
- Setting the charge limit through WMI at startup when the ASUS driver does not answer
- Ultimate mode (MUX), RGB lighting, a middle fan, GPU power limits and fan hysteresis
- CPU power limits, iGPU undervolting and per-core undervolting through PawnIO
- ASUS mice, keyboards and headsets, AniMe Matrix, Slash, ROG Ally and XG Mobile. Their windows
  were opened with simulated devices, and unit tests cover the packets.
- USB-C charging, closing the lid, hibernation and long-term undervolting
