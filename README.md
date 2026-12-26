<p align="center">
  <img src="assets/polygon-mark-1024-transparent.png" width="92" alt="Polygon logo">
</p>

<h1 align="center">Polygon</h1>

<p align="center">
  <strong>Fine-tune your PlayStation controller for Windows.</strong><br>
  Shape each stick’s response, see what Windows receives and take your settings into games.
</p>

<p align="center">
  <strong>Windows 10 & 11 · x64</strong>  ·  Wired USB  ·  v0.1.1 preview  ·  <a href="LICENSE">GPL-3.0-only</a>
</p>

<p align="center">
  <a href="https://github.com/mfshaho/polygon/releases"><strong>Download for Windows ↗</strong></a>  ·
  <a href="#quick-start">Quick start</a>  ·
  <a href="#controller-support">Controller support</a>  ·
  <a href="#build-from-source">Build from source</a>
</p>

[![Controller picker with three example output sessions](docs/screenshots/controllers.png)](docs/screenshots/controllers.png)

<p align="center">
  <a href="#profiles">Profiles</a>  ·
  <a href="#stick-tuning">Stick tuning</a>  ·
  <a href="#game-output">Game output</a>  ·
  <a href="#usb-polling">USB polling</a>  ·
  <a href="#setup">Setup</a>  ·
  <a href="#settings">Settings</a>  ·
  <a href="#updates">Updates</a>
</p>

The **Controller** compares raw input in blue with the tuned preview in green. The graph shows how evenly reports arrive in Windows. The screenshots use example profiles in Polygon’s native interface. The controller picker uses three simulated sessions. The USB measurement is from a five-second wired DualSense capture.

## Using several controllers

1. Open **Controller** and choose **Select** beside a wired device. Use **Scan USB** after plugging in another controller.
2. Choose a matching profile, or open **Game output** and start an Xbox 360 or DualShock 4 target.
3. Return to **Controller** and select the next device. Start its output in the same way. The first device stays connected.
4. Use **Stop** on a single row to release that output. **Exit Polygon and stop all outputs** ends every session.

Profile lists are filtered by model. The selected USB port remembers its profile when saved. For two controllers of the same model, use distinct profiles for different tuning. Use **Hide** or **Unhide** beside an active wired DualSense or DualShock 4. The device must be on a physical USB port. Polygon preserves existing HidHide entries. A pre-existing hidden device remains hidden when Polygon releases its lease.

Enable **Start with Windows**, **Restore each controller’s saved profile on launch** and **Apply saved game output and HidHide on launch**. Save each controller’s profile on its usual port. Polygon restores matching saved outputs independently for up to 45 seconds. Manual Hide, Unhide and Stop choices override that port until you reapply the profile or manually restart output. Tray Exit preserves resume preferences. Stop all outputs before changing USB rates or drivers. Polling measurements and virtual output are separate.

## Quick start

On first launch, approve the Windows administrator prompt. Windows can ask again at sign-in. Use the same Windows account to keep access to your settings. The setup guide checks ViGEmBus and HidHide and offers verified vendor installers. USB rate tools are optional and require separate manual setup.

Connect your wired controller for the HidHide check. When normal cloaking hides a connected supported input, Polygon registers its current executable in HidHide Applications and verifies that entry. This access persists across sessions. Run **Setup → Check HidHide access** after moving the executable. To revoke it, remove the path under Applications in HidHide Client. Polygon leaves global cloaking, inverse mode and existing device entries unchanged.

DualSense, DualShock 4 and DualSense Edge each have a protected **Default** and an independent **WZ Pro v1**. Default starts in preview mode. You can edit or delete WZ Pro v1 for one model without changing the others. New copies inherit the saved DualSense stick tuning. DS4 and Edge keep their current USB rate. Edge leaves HidHide off. Profiles using a retired output keep their tuning with automatic output disabled. Select Xbox 360 or DualShock 4 and save to re-enable game output.

![First-run driver checks and setup options](docs/screenshots/welcome.png)

1. **Open Polygon.** Download `polygon.exe` from [Releases](https://github.com/mfshaho/polygon/releases) and run it. Approve the Windows administrator prompt. The preview is unsigned. You can also [build it locally](#build-from-source).
2. **Connect over USB.** If several controllers are connected, select the one you want to measure. In **Profiles**, choose **New profile**.
3. **Try a curve.** Open **Tune sticks**, move a stick slowly and watch the two dots. Turn off **Start game output when selected** if you only want to preview changes.
4. **Play with your tuning.** Check **Setup** for the driver your game output needs. Enable output, choose **Save and apply** and wait for the checks to finish before opening the game.

> [!TIP]
> Choose **Save and apply** in Stick tuning or Profiles to update both sticks on the next input report after the engine receives the change. Switch enabled profiles in the window or tray without unplugging the virtual controller. Keep the same physical controller, virtual mode, and use **Keep rate** or the measured USB rate. If a change requires a reconnect, the current session stays active until you choose **Stop output**. Selecting Default or another saved profile with output disabled stops the session.

## Controller support

| Wired input | What the game can see | Current coverage |
| --- | --- | --- |
| **DualSense** | Xbox 360 or DualShock 4 | Optional HidHide and supported lightbar controls. |
| **DualShock 4** | Xbox 360 or DualShock 4 | Xbox stick centering verified on revision 09CC. Revision 05C4 still needs hardware testing. |
| **DualSense Edge** | Xbox 360 or DualShock 4 | Experimental mapping tested with offline reports. Physical validation is pending. |

The desktop preview requires USB. Xbox 360 and DualShock 4 output carry both tuned sticks, triggers and standard buttons. They do not relay motion, touch coordinates or game feedback.

## Profiles

Keep a different feel for each game. Select a connected controller to filter the library, then duplicate a profile to experiment without losing your original. **Default** stays protected. You can export individual profiles as JSON and import them with automatic output disabled.

Each profile has one of six colors. Green is the default. On the supported port 3 DualSense configuration, the lightbar follows the active output profile. Other models show the color in Polygon.

![Profiles with all three controller models, color-coded presets and per-profile output options](docs/screenshots/profiles.png)

## Stick tuning

Start with **Linear** for an even response. Try **Precise** for smaller movements near the center or **Dynamic** for a quicker response. **Custom** lets you drag points or enter exact values. Tune the sticks separately or link their settings.

![Stick tuning with a five-point custom curve, deadzone sliders, input monitor and calibration controls](docs/screenshots/stick-tuning.png)

| If you notice… | Try this |
| --- | --- |
| The stick moves while untouched | Release both sticks and choose **Measure center** for two seconds. Review the result before applying it. |
| Small movements still cause drift | Increase **Inner** gradually until the tuned dot stays centered at rest. |
| Full travel varies around the rim | Choose **Measure ring** and rotate both sticks around their outer edges for five seconds. |
| The game ignores small movements | Check the game’s own deadzone first. A small **Anti-deadzone** can help if the game has a fixed threshold. |

## Game output

Choose the virtual controller your game supports. Xbox 360 and DualShock 4 output use ViGEmBus.

If a game sees both physical and virtual controllers, enable **Hide physical controller during output** before starting the game. Polygon waits for the first virtual submission before hiding the physical device. Wait for Hidden before opening the game. In Game output, **Longest gap** shows peak pauses between physical reports and between virtual submissions since connection. These readings cannot confirm game acceptance. **Stop output** ends the session and removes temporary visibility entries.

![Game output with a physical DualSense, Xbox 360 output and HidHide options](docs/screenshots/game-output.png)

## USB polling

Choose **Verify for 5 s** to compare the controller’s advertised interval, the open USB pipe and the reports delivered to Windows. The graph shows recent intervals. The timing panel shows the median, slower reports and jitter.

In this capture the controller advertised **4 ms**, the open pipe showed **1 ms**, and Windows received **5,004 reports** at about **1,000 Hz**. This measures delivery to Windows. It does not establish physical bus timing or end-to-end game latency.

> [!IMPORTANT]
> The screenshot shows a lab machine with HIDUSBF and a separate privileged helper. The public ZIP excludes the helper. Setting a verification target only changes the comparison shown in Polygon.

![USB polling with measured report timing, endpoint intervals, jitter and lab-only rate controls](docs/screenshots/usb-polling.png)

## Setup

Previewing stick curves requires no virtual controller driver. **Setup** refreshes when opened. For supported components, **Install** opens a verified vendor wizard and **Uninstall** asks for confirmation. Drivers are shared across Windows applications.

| Component | When you need it |
| --- | --- |
| ViGEmBus | Xbox 360 or DualShock 4 output. The upstream project is retired. |
| HidHide | Optional duplicate-input prevention for wired DualSense and DualShock 4 |
| HIDUSBF and USB helper | Separate experimental rate-control setup. Neither is required to measure reports. |

![Setup showing component status, uninstall actions and manual USB setup details](docs/screenshots/setup.png)

## Settings

If another Polygon executable starts with Windows, choose **Use this copy** and verify both paths first. To pick up where you left off, enable **Start with Windows**, **Start hidden in the tray**, **Restore each controller’s saved profile on launch** and **Apply saved game output and HidHide on launch**. Save your changes. Polygon waits up to 45 seconds for the selected model and drivers. Any actual USB rate change still needs confirmation.

While output is active, closing the window keeps the background engine running. Reopen Polygon from the tray or launch the app again. **Exit Polygon and stop all outputs** releases the controller. Forced termination of the desktop also ends the engine session. Profiles are stored locally in `%LOCALAPPDATA%\Polygon`. Review device and game labels before sharing JSON.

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

| Directory | Contents |
| --- | --- |
| `src/` | Shared Rust library, stick processing, USB measurements and CLI |
| `desktop/` | Native CPUI app, profiles, tray and output sessions |
| `ui-probe/` | Standalone UI experiment |
| `installer/` | Windows packaging and installation scripts |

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
