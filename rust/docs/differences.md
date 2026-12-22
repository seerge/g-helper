# Differences from G-Helper

Compared with G-Helper commit `ddece35f5cb3`.

## Missing

- Per-key custom keyboard effects
- Laptops whose lighting only works through Windows Dynamic Lighting (S560, M540, UX760)
- ScreenPad, arrow lock, OLED dimming and the touchscreen switch
- Touchpad handling in tablet mode
- CPU power limits on AMD models whose firmware offers no power endpoint

## Different on purpose

- When the firmware rejects a value, the previous one is restored. If that fails, all writes stop
  until the program restarts.
- Fan curves end at 100 °C at most, with points at least 1 °C apart and the last one at 60 % or more.
- After an unexpected shutdown, a saved undervolt is not applied automatically.
- If the firmware refuses a MUX change, the laptop is not restarted.
- Updates come from the releases of this fork. The program replaces its own file and keeps running if
  administrator rights are refused.
- Starting the program again shows the running copy. G-Helper replaces it.
- The brightness and sleep keys use Windows functions instead of the ASUS driver.
- Nothing is written to the firmware watchdog.

## Tested

All tests were on one GA401QM with BIOS `GA401QM.416` and Windows 11. The keyboard light cannot
report its state, so its effects were only sent.

| Feature | Result |
| --- | --- |
| Silent, Balanced, Turbo | Accepted by the firmware |
| Fan curves and CPU power limits | Accepted by the firmware |
| Charge limit | Accepted by the firmware |
| Eco and Standard | Read back from the firmware, and the GPU was usable again |
| GPU clocks | Read back from the driver |
| CPU temperature limit | Read back through PawnIO |
| Unplugging and plugging in the charger | Mode and refresh rate followed |
| Waking from Modern Standby | Mode applied again |
| Start at sign-in after a reboot | Worked |

After leaving Eco, Windows may set up the NVIDIA driver again, which took between 5 and more than
16 seconds. After two changes 4 seconds apart, the GPU was unusable until the next reboot. The
cause is not known, so wait a while between changes.

## Not tested

- Every other laptop model, and Windows 10
- Ultimate mode (MUX), RGB lighting, a middle fan, GPU power limits and fan hysteresis
- ASUS mice, keyboards and headsets, AniMe Matrix, Slash, ROG Ally and XG Mobile. Their windows
  were opened with simulated devices, and unit tests cover the packets.
- USB-C charging, closing the lid, hibernation and long-term undervolting
