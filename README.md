<p align="center">
  <img src="assets/polygon-mark-1024-transparent.png" width="92" alt="Polygon logo">
</p>

<h1 align="center">Polygon</h1>

<p align="center">
  <strong>Fine-tune your PlayStation controller for Windows.</strong><br>
  Shape each stick’s response, see what Windows receives and take your settings into games.
</p>

<p align="center">
  <strong>Windows 10 & 11 · x64</strong>  ·  Wired USB  ·  v0.1.0 preview  ·  <a href="LICENSE">GPL-3.0-only</a>
</p>

<p align="center">
  <a href="https://github.com/mfshaho/polygon/releases"><strong>Download for Windows ↗</strong></a>  · 
  <a href="#quick-start">Quick start</a>  · 
  <a href="#controller-support">Controller support</a>  · 
  <a href="#build-from-source">Build from source</a>
</p>

[![Polygon dashboard showing a wired DualSense, both stick positions and a measured report rate of 1000.4 Hz](docs/screenshots/dashboard.png)](docs/screenshots/dashboard.png)

<p align="center">
  <a href="#profiles">Profiles</a>  · 
  <a href="#stick-tuning">Stick tuning</a>  · 
  <a href="#game-output">Game output</a>  · 
  <a href="#usb-polling">USB polling</a>  · 
  <a href="#setup">Setup</a>  · 
  <a href="#settings">Settings</a>  · 
  <a href="#updates">Updates</a>
</p>

The **Dashboard** compares raw input in blue with the tuned preview in green. The graph shows how evenly reports arrive in Windows. The screenshots use example profiles in Polygon’s native interface. The dashboard and USB measurements come from the same five-second capture of a wired DualSense.

## Quick start

1. **Open Polygon.** Download and run `polygon.exe` from [Releases](https://github.com/mfshaho/polygon/releases) and as a standard user. The preview is unsigned. You can also [build it locally](#build-from-source).
2. **Connect over USB.** If several controllers are connected, select the one you want to measure. In **Profiles**, click its picture and choose **New profile**.
3. **Try a curve.** Open **Tune sticks**, move a stick slowly and watch the two dots. Turn off **Start game output when selected** if you only want to preview changes.
4. **Play with your tuning.** Check **Setup** for the driver your game output needs. Enable output, choose **Save and apply** and wait for the checks to finish before opening the game.

> [!TIP]
> If you change a curve while a virtual controller is running, return to **Profiles** and choose **Save and apply** to restart output with the new settings.

## Controller support

| Wired input        | What the game can see              | Current coverage                                                                                          |
| ------------------ | ---------------------------------- | --------------------------------------------------------------------------------------------------------- |
| **DualSense**      | DualSense, Xbox 360 or DualShock 4 | Native game input tested. Optional rumble, adaptive triggers and HidHide. Audio haptics are experimental. |
| **DualShock 4**    | Xbox 360 or DualShock 4            | Xbox stick centering verified on revision 09CC. Revision 05C4 still needs hardware testing.               |
| **DualSense Edge** | Xbox 360 or DualShock 4            | Experimental mapping tested with offline reports. Physical validation is pending.                         |

The desktop preview requires USB. Xbox 360 and DualShock 4 output carry both tuned sticks, triggers and standard buttons. They do not relay motion, touch coordinates or game feedback.

## Profiles

Keep a different feel for each game. Select a controller picture to filter the library, then duplicate a profile to experiment without losing your original. **Default** stays protected. You can export individual profiles as JSON and import them with automatic output disabled.

Each profile has one of six colors. Green is the default. On the supported port 3 DualSense configuration, the lightbar follows the active output profile. Other models show the color in Polygon.

![Profiles with all three controller models, color-coded presets and per-profile output options](docs/screenshots/profiles.png)

## Stick tuning

Start with **Linear** for an even response. Try **Precise** for smaller movements near the center or **Dynamic** for a quicker response. **Custom** lets you drag points or enter exact values. Tune the sticks separately or link their settings.

![Stick tuning with a five-point custom curve, deadzone sliders, input monitor and calibration controls](docs/screenshots/stick-tuning.png)

| If you notice…                    | Try this                                                                                                   |
| --------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| The stick moves while untouched   | Release both sticks and choose **Measure center** for two seconds. Review the result before applying it.   |
| Small movements still cause drift | Increase **Inner** gradually until the tuned dot stays centered at rest.                                   |
| Full travel varies around the rim | Choose **Measure ring** and rotate both sticks around their outer edges for five seconds.                  |
| The game ignores small movements  | Check the game’s own deadzone first. A small **Anti-deadzone** can help if the game has a fixed threshold. |

## Game output

Choose the virtual controller your game supports. Native DualSense output uses USB/IP for Windows. Xbox 360 and DualShock 4 output use ViGEmBus.

If a game sees both the physical and virtual DualSense, enable **Hide physical controller during output** before starting the game. Polygon checks HidHide before attaching the virtual device. **Stop output** ends the session and removes the visibility entries Polygon created.

![Game output with a physical DualSense, native virtual target, trigger effects, audio haptics and HidHide options](docs/screenshots/game-output.png)

## USB polling

Choose **Verify for 5 s** to compare the controller’s advertised interval, the open USB pipe and the reports delivered to Windows. The graph shows recent intervals. The timing panel shows the median, slower reports and jitter.

In this capture the controller advertised **4 ms**, the open pipe showed **1 ms**, and Windows received **5,004 reports** at about **1,000 Hz**. This measures delivery to Windows. It does not establish physical bus timing or end-to-end game latency.

> [!IMPORTANT]
> The screenshot shows a lab machine with HIDUSBF and a separate privileged helper. The public ZIP excludes the helper. Setting a verification target only changes the comparison shown in Polygon.

![USB polling with measured report timing, endpoint intervals, jitter and lab-only rate controls](docs/screenshots/usb-polling.png)

## Setup

Previewing stick curves requires no virtual controller driver. **Setup** refreshes when opened. For supported components, **Install** opens a verified vendor wizard and **Uninstall** asks for confirmation. Drivers are shared across Windows applications.

| Component              | When you need it                                                                  |
| ---------------------- | --------------------------------------------------------------------------------- |
| USB/IP for Windows     | Native virtual DualSense                                                          |
| ViGEmBus               | Xbox 360 or DualShock 4 output. The upstream project is retired.                  |
| HidHide                | Optional duplicate-input prevention for a physical DualSense                      |
| HIDUSBF and USB helper | Separate experimental rate-control setup. Neither is required to measure reports. |

![Setup showing component status, uninstall actions and manual USB setup details](docs/screenshots/setup.png)

## Settings

To pick up where you left off, enable **Start with Windows**, **Start hidden in the tray**, **Restore the last saved profile** and **Apply saved game output and HidHide on launch**. Save your changes. Polygon waits up to 45 seconds for the selected model and drivers. Any actual USB rate change still needs confirmation.

**Close to tray** keeps emulation active. Use **Exit** from the tray to end the session. Profiles are stored locally in `%LOCALAPPDATA%\Polygon`. Review device and game labels before sharing JSON.

<details>
<summary><strong>View startup, tray, diagnostics and About settings</strong></summary>

![Settings showing preview behavior, Windows integration, manual matching, diagnostics and About](docs/screenshots/settings.png)

</details>

## Updates

**Check for updates** compares the installed version with the latest stable GitHub release. Compatible signed packages can be downloaded and installed inside Polygon. The unsigned preview requires manual installation.

![Updates with the version number, Check for updates button, GitHub links and changelog](docs/screenshots/updates.png)

[Read the changelog](CHANGELOG.md) · [Report a bug](https://github.com/mfshaho/polygon/issues/new?title=Bug%20report) · [Request a feature](https://github.com/mfshaho/polygon/issues/new?title=Feature%20request)

## Build from source

Install stable Rust for `x86_64-pc-windows-msvc`, Visual Studio C++ Build Tools and a Windows SDK with `rc.exe`. From the repository root in an x64 Developer PowerShell, run

```powershell
cargo build --manifest-path desktop/Cargo.toml --release --locked
.\desktop\target\release\polygon.exe
```

<details>
<summary><strong>Project layout and tests</strong></summary>

| Directory    | Contents                                                        |
| ------------ | --------------------------------------------------------------- |
| `src/`       | Shared Rust library, stick processing, USB measurements and CLI |
| `desktop/`   | Native CPUI app, profiles, tray and output sessions             |
| `ui-probe/`  | Standalone UI experiment                                        |
| `installer/` | Windows packaging and installation scripts                      |

Run the default tests without a physical controller.

```powershell
cargo test --locked
cargo test --manifest-path desktop/Cargo.toml --locked
cargo test --manifest-path ui-probe/Cargo.toml --locked
```

Hardware tests are opt-in. Review each test and the [security guidance](SECURITY.md) before running it.

</details>

## Credits and license

Created by [**mfshaho**](https://github.com/mfshaho). Built with Rust and [CPUI](https://github.com/DEEIX-AI/cpui). See the [third-party notices](THIRD_PARTY_NOTICES.md) for dependency licenses and credits.

Copyright © 2026 mfshaho. Polygon is licensed under the [GNU General Public License v3.0 only](LICENSE), without warranty. This is an independent project. Product names and trademarks belong to their respective owners.
