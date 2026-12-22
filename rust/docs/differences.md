# Differences from G-Helper

Compared with G-Helper commit `ddece35f5cb3`.

## Missing

The port is not complete. A review on 2026-12-22 compared about 715 behaviors with the source, and
about four in five matched. These gaps matter most, and work on them is in progress:

- The CPU boost choice is not saved with the mode, and an imported value can overwrite it.
- If you never set a charge limit, the port writes 100 %, which can replace a limit set in MyASUS.
- M key bindings are not written to the keyboard again after a restart or wake.
- AMD discrete GPUs show no use, clock, memory or power, and Eco does not notice that one is in use.
- Models without Eco have no button to stop programs that use the GPU.
- There is no other source when the firmware does not report the CPU temperature.
- The overlay has no frame rate on Windows 10.
- On models whose name contains 503, or with `gpu_mode_force_set`, a GPU mode saved by G-Helper is
  applied with Eco and Standard swapped.

These settings, which exist only in G-Helper's configuration file, are ignored: `backlight_type`,
`clamshell_delay`, `debug` (the ACPI test panel), `fan_scale`, `keyboard_timeout_refresh`, `no_gpu`,
`no_rgb`, `overlay_exclude`, `refresh_delay`, `ui_mode` and `usb_packet_logger`.

## Different on purpose

- When the firmware rejects a value, the previous one is restored. If that fails, all writes stop
  until the program restarts.
- Fan curves end at 100 °C at most, with points at least 1 °C apart and the last one at 60 % or more.
- After an unexpected shutdown, a saved undervolt is not applied automatically.
- On AMD models whose firmware offers no power endpoint, CPU power limits are written through PawnIO,
  as in G-Helper. This needs administrator rights; the program says so and does not restart itself.
- Color profiles are downloaded from ASUS only when you ask for them.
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
| Fan curves | Accepted by the firmware |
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
- The additions in 0.295, apart from the rows above. Most need hardware that the GA401QM lacks.
- Ultimate mode (MUX), RGB lighting, a middle fan, GPU power limits and fan hysteresis
- CPU power limits, iGPU undervolting and per-core undervolting through PawnIO
- ASUS mice, keyboards and headsets, AniMe Matrix, Slash, ROG Ally and XG Mobile. Their windows
  were opened with simulated devices, and unit tests cover the packets.
- USB-C charging, closing the lid, hibernation and long-term undervolting
