# Changelog

## 0.17.4
- Resync after standby: Tabula now notices the wall clock jumping (PC woke up) and sends everything again (hub, motherboard, RAM; a few times, as devices are not always ready right after waking).
- New "Risincronizza luci" button (Sincronizza luci page) and tray menu item to do the same by hand.

## 0.17.3
- Colour fade without flashing: during a fade the motherboard LEDs and the RAM keep one connection open and only send colours (before, every step re-detected the devices and re-sent the full configuration, which made some of them blink). The log no longer fills with one block of lines per step.

## 0.17.2
- Colour fade reworked: it is now a plain cross-fade (constant total light, no bright bump in the middle), updated every 40 ms, with an adjustable length (0.5-6 s). The old walk round the colour wheel is an option ("Passa per le tinte intermedie").
- Follow Windows colour: new "Tono" slider (cooler <-> warmer) to choose which way an in-between colour (say green-yellow) is pushed, up to 40 degrees of hue.
- While fading, sensors are still read at the normal rate.

## 0.17.1
- Follow Windows colour: new option "Passaggio graduale tra i colori" fades from the old accent to the new one in about 1.5 s instead of jumping.
- The accent colour is now read straight from the registry every 0.3 s (it used to start `reg.exe` every 3 s), so the lights react faster and with less overhead. Part of the remaining delay is Windows itself updating the colour after a wallpaper change.

## 0.17.0
- Removed the Attack Shark mouse experiments (command, logging tool, notes): the mouse keeps its own software.
- Code clean-up: no compiler or clippy warnings, one unused function removed.
- Lights: each fan or strip is its own card and the cards sit side by side when the window is wide enough; bigger rings.
- Colour calibration now works per primary: for each device you set what is sent for pure red, pure green and pure blue (3 x 3 values); every other colour and effect follows. Old per-channel settings are still honoured.
- Follow Windows colour: new option "Colore più netto" (with an intensity slider) that keeps the hue of the accent but makes it pure and bright, so pastel accents are no longer washed out on the LEDs.

## 0.16.1
- `tabula mouse` now shows its result in a window and saves `mouse.txt`, so it works from a shortcut too.

## 0.16.0
- Attack Shark X1 (first step): `tabula mouse` shows battery, DPI stages and report rate; `tabula mouse dpi <stage> <dpi>` and `tabula mouse rate <1000|500>` change them. Works with the 2.4 GHz dongle (decoded from a real trace); the cable is tried too but untested. Protocol notes in `docs/`.

## 0.15.2
- Developer tool (not part of Tabula): `tools/hidlog`, a logging proxy for hidapi.dll used to record the traffic of the Attack Shark software, built by CI as a separate pre-release.

## 0.15.1
- New command `tabula hidscan`: read-only list of the HID interfaces and, for the Attack Shark mouse dongle, its report descriptors (saved to `hidscan.txt`). First step towards managing the mouse from Tabula.

## 0.15.0
- New look following the new mock-up: darker palette, page title in the top bar, underlined tabs, new Overview (temperature/fan cards, device list with status, quick profile), on/off switches.
- New: **Calibra colori**. Per-device red/green/blue gain (hub channel 1 and 2, board LEDs, ARGB strip, RAM module 1 and 2) so the same colour looks the same on different controllers. Applied to every colour sent, including effects and the Windows accent colour. A test colour can be shown on all devices while tuning.
- Hub fan speeds (rpm) are now read from the controller and shown in the Overview.
- Hub lighting: per-channel header with name and brightness, "Colori per singolo LED" is a switch.
- Brightness sliders show percentages.

## 0.14.1
- Overview redesigned: temperature tiles, device list with status dots, fan bars.
- Removed the non-functional "+ Aggiungi dispositivo" placeholder from the menu.

## 0.14.0
- New: **Segui il colore di Windows** (Sincronizza luci). The lights take the Windows accent colour, so changing the wallpaper changes the lights too.
- Polled every 3 s; effects and brightness are kept, only colours change. Per-device checkboxes (hub, motherboard, RAM).
- Needs Windows Settings > Personalization > Colors > "Accent color: Automatic" to follow the wallpaper.

## 0.13.1

- Navigation polish, closer to the mock-up: status dot on every device (green = connected / managed by Tabula), small group headings, dashed "+ Aggiungi dispositivo" placeholder for future devices (mouse...), Impostazioni and the version pinned at the bottom.

## 0.13.0

- New look: left navigation with an accent bar, a profile selector always visible at the top right, and effect tiles with small painted pictures (fixed, breathing, pulse, colour cycle, rainbow, chase, off) on the hub, motherboard, RAM and sync pages instead of drop-down lists. The hub still offers every effect in "Tutti gli effetti".

## 0.12.0

- New page "Sincronizza luci": pick devices (hub, motherboard, RAM) and one effect (fixed, breathing, colour cycle, rainbow, off), colour, brightness and speed, and apply it to all of them at once.
- Fans: the per-fan profile row now shows which preset the fan matches (Silenzioso / Bilanciato / Prestazioni) or "Personalizzato" when the curve, limits or filter were edited.

## 0.11.0

- The program is now called **Tabula** (was CamLite): tabula.exe, tabula.log, scheduled task "Tabula", new icon file name, README rewritten. Settings are untouched.
- Migration: a CamLite 0.10.x updater installs this build as camlite.exe (the zip carries a copy under that name for that reason). On first start it copies itself to tabula.exe, starts it, deletes camlite.exe and moves the autostart task to the new name.
- The log file is now tabula.log; the old camlite.log is left in place and can be deleted.

## 0.10.1

- Updater: after installing, CamLite now quits the old process cleanly (motherboard fans go back to the BIOS), starts the new version by itself and deletes the previous camlite.exe. `camlite update --no-restart` keeps the old behaviour. (Takes effect from the update after this one: the version doing the update is the one that decides.)

## 0.10.0

- New window layout, one page per device: Overview, Hub NZXT, Scheda madre, Memoria RAM and Impostazioni. Device pages have their own Ventole / Illuminazione tabs, so motherboard and RAM settings are no longer mixed in one tab. Each device's fan editor only shows that device's fans.
- New Overview page with temperatures, fans and device status.

## 0.9.1

- Startup reliability: after the Smart Device (re)connects, the lighting is sent again after 3 s and 10 s, and the motherboard and RAM LEDs are sent again 6 s and 25 s after the first apply, in case the controller was still initialising or other software reset it. A failed lighting update is retried on the next tick instead of being dropped.

## 0.9.0

- Self-update: `camlite update` (or `--check`) and a button in Generale > Aggiornamenti download the newest GitHub release, verify its SHA-256 and replace camlite.exe (the old one is kept as camlite.old.exe until the next start). settings.json is never touched. Uses the curl, tar and certutil that ship with Windows, so nothing new is linked in.

## 0.8.0

- Motherboard LEDs: animated effects (breathing, cycle, rainbow, wave) with speed. They are streamed by CamLite over the verified direct mode (about 15 frames per second), not by firmware effects.
- RAM LEDs: colour of each single LED (8 per module) in static mode.

## 0.7.0

- RAM LEDs: per-module colour (module 1 / module 2) and hardware effects of the ENE chip (breathing, flashing, spectrum, rainbow) with speed. Effects are experimental (register values from OpenRGB, not from Armoury Crate).

## 0.6.1

- Changing one setting no longer re-sends everything: NZXT lighting and fan duty are only rewritten when their own sections changed (board and RAM LEDs already worked this way).

## 0.6.0

- RAM LEDs (ENE controller "AUDA0-E6K5-0101" of the TEAMGROUP T-Force Delta RGB DDR5): solid colour, brightness, off. Registers taken from Armoury Crate's ENE HAL (direct-mode flag 0x8020, colour block 0x8100, apply 0x80A0); only that exact controller is written, and never the SPD hubs.

## 0.5.3

- `ramscan` also identifies ENE RGB controllers at the SMBus addresses that answer (0x70-0x77): reads the device name and a few configuration registers using the ENE register protocol (word write to command 0x00, read command 0x81) taken from Armoury Crate's ENE HAL. Still no colour/mode writes.

## 0.5.2

- `ramscan` now elevates itself, saves its result to `ramscan.txt` next to the exe and shows it in a message box; there is also a "Scansiona le RAM" button in the "Scheda madre" tab.

## 0.5.1

- `camlite ramscan` (run it from an Administrator prompt): read-only survey of the AMD SMBus through PawnIO `SmbusPIIX4` - lists the RAM SPD hubs (0x50-0x57) and candidate RGB controllers with their first registers. First step towards RAM RGB; nothing is written.

## 0.5.0

- Motherboard LEDs through the ASUS Aura USB controller (0B05:19AF, report 0xEC - protocol confirmed in Armoury Crate's `Aac3572MbHal`, commands as in OpenRGB): solid colour for the on-board/12 V RGB LEDs and for the addressable header, brightness, off. Settings in the "Scheda madre" tab; the controller's config table is logged to help add more features.

## 0.4.4

- Super I/O: after CamLite took control of a header, the whole hardware monitor started reading 0xFF (0 rpm, no temperatures). Every access now checks the chip answers and, if the firmware has locked its I/O space again, unlocks it automatically (logged as "locked again by the firmware").

## 0.4.3

- Motherboard headers are now opt-in one by one ("Chi comanda ogni intestazione"): an unticked header keeps its BIOS curve. Existing 0.4.x configs keep only the CPU fan active.
- Fans tab: unticked headers are hidden; new "apply only to this fan" preset buttons.
- Extra Super I/O dump 8 s after taking control (also reads the direct RPM registers) to investigate the RPM reading dropping to 0.

## 0.4.2

- Quitting (tray "Esci", Ctrl+C) just ends the process: the NZXT fans are no longer forced to 60%. Motherboard headers are still handed back to the BIOS.

## 0.4.1

- Super I/O diagnostics: a register dump is logged at detection, and a warning is logged if a written fan command cannot be read back. Added to investigate headers that read 0 rpm / 100%.

## 0.4.0

- Motherboard fan control (opt-in, "Scheda madre" tab): CPU Fan, Chassis Fan 1-4, CPU OPT and AIO Pump of the ASUS TUF GAMING B650-PLUS WIFI, through the Nuvoton NCT6799D Super I/O (PawnIO `LpcIO` module, register map ported from LibreHardwareMonitor).
- Live RPM/duty of every header and the board temperatures (`mobo.temp.*`) are exposed as sensors.
- Safety: CPU Fan/CPU OPT never below 20%, AIO Pump never below 50%; original BIOS mode is restored on exit, when the option is turned off, and on panic.
- Fans have a `kind` (`nzxt` default, `mobo`); profiles and presets apply to both.

## 0.3.0
- New: fan profiles. Three built-in presets (Silenzioso, Bilanciato, Prestazioni) plus your own. The settings you used before (the CAM import) are kept as the profile "Personalizzato"; edits made while one of your profiles is active are stored in it, edits to a preset can be saved as a new profile.
- New: lighting per device and per LED. Each fan/strip on a channel can have its own colour, a gradient, or individually painted LEDs (`super-fixed`, plus `super-breathing`); the controller's accessories are detected automatically. Packets verified byte-for-byte against liquidctl.
- New: LED calibration helper (lights one LED at a time) because the LED count of some devices is not documented. Defaults: AER RGB 2 = 8, F-series = 16, HUE 2 strip 300 mm = 12.
- Redesigned settings window: sidebar (top bar when narrow), rounded cards, chip selectors, curve plot that fills the window, status indicator.
- Settings: new `profiles` and `active_profile`, `segments` and `test_led` per LED channel (all optional, older files keep working).

## 0.2.0
- New: settings window (`camlite gui`, or double-click the exe again, or tray icon double-click): drag-and-drop fan curves, sensor selection per fan (single / hottest / average / weighted), lighting effect, colours, speed and brightness per LED channel, autostart toggle, safety and smoothing options.
- New: the background process now lives in the system tray (tooltip shows CPU/GPU temperature and fan duty). No console window in the release build; errors are shown in a dialog.
- New: settings are hot-reloaded: any change (from the window or by editing `settings.json`) applies immediately, without restarting and without the fan speed jumping.
- New: single instance. Starting the exe while it already runs opens the settings window instead.
- The window is a separate process, so the resident one stays small; live values are shared through a small temp-folder file only while the window is open.
- Settings are saved atomically (write + rename).
- `camlite autostart status` added.

## 0.1.4

- New: when started without administrator rights, `run` (and double-click) now asks for them through the
  normal Windows UAC prompt and restarts itself elevated. PawnIO needs this to read the CPU temperature.
  Use `--no-elevate` to skip. The scheduled task from `autostart on` is already elevated (no prompt).
- Docs: README updated accordingly.
- CI: every push to main now publishes a GitHub Release (`v<version>-build.<n>`) with a ready-to-use
  `CamLite-<version>.zip` (exe, settings.json, README, changelog) and the changelog section as notes.

## 0.1.3

- Fix: CPU temperature was unavailable ("AMDFamily17.bin not found") and fans stayed at the failsafe duty.
  The signed PawnIO AMD module (release 0.2.11) is now embedded in the exe - nothing to download.
- Change: PawnIO is now accessed directly through its device interface (DeviceIoControl), as LibreHardwareMonitor
  does, instead of through PawnIOLib.dll. A newer `AMDFamily17.bin` next to the exe still overrides the built-in one.
- Fix: Tctl decoding now also honours the TJ_SEL bits (matches LibreHardwareMonitor).
- New: per-CCD temperatures (`cpu.ccd1`..) and `cpu.ccds.max` for Zen 2/3/4/5, usable as fan sources.
- New: clearer driver errors (driver not installed / not elevated).
- CI: removed the module download step.
- Tests: 54.

## 0.1.2

- Fix: double-clicking `camlite.exe` printed the help and closed instantly. With no arguments it now
  starts the controller (same as `run`); on a startup error the window stays open ("Premi Invio")
  and the error is also written to `camlite.log`.
- New: application icon (orange fan) embedded in the exe.
- Fix (CI): the PawnIO module download step now passes `--pattern '*'` and can no longer fail the build.

## 0.1.1 - portable

- Change: fully portable. Settings are now `settings.json` next to the executable (was `config.json`);
  it is created with defaults on first run if missing. Log stays next to the exe too.
- Removed: `install-task.ps1` / `uninstall-task.ps1`.
- New (optional): `camlite autostart on|off` registers/removes a logon task through the built-in
  Task Scheduler (`schtasks`), no files installed.

## 0.1.0 - first build (phase 1)

- New: lightweight native replacement for NZXT CAM, controlling an NZXT Smart Device V2
  (fan duty on 3 channels, fixed/animated RGB on 2 channels). Release binary is ~0.6 MB.
- New: per-fan temperature source, selectable by sensor id; sources can be combined
  (`max`, `avg`, `weighted`, or a scaled/offset sensor), e.g. follow the CPU but never ignore the GPU.
- New: calm fan behaviour - temperature EMA smoothing plus asymmetric duty slew (fast up, slow down)
  and a send dead-band, so short Ryzen boost spikes no longer push fans to 100%.
- New: sensors: AMD Ryzen Tctl/Tdie via PawnIO, NVIDIA GPU via NVML.
- New: fail-safe duty when no temperature is available, on exit and on panic.
- New: automatic reconnect, re-initialisation after sleep/resume, keep-alive re-send of the duty.
- New: `camlite import-cam` converts the active NZXT CAM cooling curves, fan names, colors and
  brightness into `config.json` (your current CAM profile is already imported in the shipped config).
- New: CLI helpers: `sensors`, `status`, `fan`, `color`, `modes`, `init-config`.
- New: GitHub Actions workflow building the Windows exe, plus scheduled-task install/uninstall scripts.
- Tests: 47 unit tests; HID packets are verified against liquidctl.
- Known limits: Windows HID and PawnIO code paths are compiled and run only on Windows (CI); no GUI yet;
  motherboard fans/RGB and RAM RGB are planned for later phases.
