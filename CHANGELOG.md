# Changelog

## 0.1.1 · Windows x64 preview

- Added a protected Default and independent WZ Pro v1 for DualSense, DualShock 4 and DualSense Edge. Deleting a preset leaves other models and their USB assignments intact.

- Hide or unhide a wired DualSense and DualShock 4 independently while both virtual outputs stay connected.
- Restore saved profiles, output modes and visibility per USB port at sign-in. Stop disables resume for that port. Exiting Polygon preserves the choices.

- Replaced Dashboard with Controller. Select by USB device and port to edit profiles, tune sticks and check polling.
- Run simultaneous virtual controllers. Switching the editor preserves the other sessions. Each output has its own Stop button.

- Added first-run setup, Windows administrator launch and verified HidHide application registration for hidden controllers.
- Added the removable WZ Pro v1 preset. Existing copies keep their settings.
- Consolidated virtual output on ViGEmBus. Retired profiles keep their tuning and require enabling output again.
- The per-user installer now uses %LOCALAPPDATA%\Polygon.

- Keep compatible profiles on one virtual controller in a separate engine process. Closing the window while output is active keeps the session in the tray. Stop output or exit from the tray to release it.

- Confirm switching Windows startup between Polygon copies. Keep active profiles connected on reselection, delay hiding until first virtual submission and show peak input and output gaps.

## 0.1.0 · Windows x64 preview

- Added version, project credits and links under Settings → About.

- Resume the last selected profile, emulation and HidHide on launch. Wait for devices at Windows sign-in.
- Choose from six profile colors, with green as the default. Wired DualSense output drives the lightbar on port 3.

- Verify HidHide before connecting a virtual controller and retry temporary startup failures.

- Close to tray keeps virtual controllers and pending profile activation running.

## 7C · Wired game output

- Route tuned DualShock 4 and DualSense Edge sticks to Xbox 360 or DualShock 4 through ViGEmBus.
- Correct Xbox stick centering at startup.
- Delete saved profiles and drafts with confirmation. Default stays protected.

## 7C · Controller profiles

- Choose a controller by picture and see its profiles with matching icons.
- Create a profile in one click. Setup uses white Uninstall text on deep red.

## 7C · In-app updates and driver detection

- Check GitHub inside Polygon. Download a verified Windows release and restart to install.
- Setup refreshes on entry. Removed drivers show Install even when Windows retains a stopped service.
- Red Uninstall buttons open a confirmation dialog immediately.

## 7C · Setup, quick profiles and updates

- Added confirmed uninstall options and direct reinstall for ViGEmBus and HidHide. Simplified Updates with one primary button.

- Check drivers before starting output and offer verified vendor setup for missing components.
- Create DualSense, Xbox 360 or DS4 output profiles with the current USB rate.
- Open releases, report a bug or request a feature on GitHub from Updates.

## 7B · Saved actions, controller visibility

- Added profile selection on Dashboard, rate verification, automatic routing and per-step status. Added a zero-deadzone DualSense preset.
- Restored live stick previews during output. Added scoped HidHide cleanup on stop, profile changes, close and loss of the main process.

## Game output prototype

- Added Xbox 360 and DS4 compatibility through existing ViGEmBus, a HidHide Client shortcut, profile snapshots and session counters.

## Phase 7A · single-PC DualSense test

- Added separate Apply and Restore controls for the installed HIDUSBF filter on port 3. The helper confirms the interruption, saves the starting rate and checks the returning gamepad, audio function, open pipe and report rate. Comparison targets remain passive.

## 0.1.1 · Windows x64 preview

- Keep compatible profiles on one virtual controller in a separate engine process. Closing the window while output is active keeps the session in the tray. Stop output or exit from the tray to release it. · Phase 7 testing · 2026-12-24

- Added read-only DualSense backend qualification, automatic 1000 Hz observation in USB polling and the --check-dualsense probe. The probe checks both gamepad and audio functions before and after measurement.

- Added a DualSense-only 1000 Hz endpoint and delivery check. The offline request now rejects non-DualSense hardware and requires a matching observation before simulated success. Live control remains blocked.

- Applied the supplied artwork to the sidebar, tray, native title and executable resources.
- Added a USB controller picker, model-specific preview profiles, local per-port verification targets and explicit CLI selection. DualShock 4 revision 2 and DualSense passed short wired measurements. Original DS4 and Edge physical checks remain open.
- Added constant-memory continuous checks, reused interval storage for jitter and removed an extra chart allocation. Report delivery warnings now flag disagreement with open-pipe timing.
- Documented the [privileged implementation plan](PRIVILEGED-USB-PLAN.md). All current device access remains read-only.

## Phase 6 Windows integration · 2026-12-24

- Added a tray menu, saved-profile switching, second-launch restoration, independent hide preferences and window placement.
- Added opt-in per-user startup, quiet Windows notifications and bounded session diagnostics.
- Added a per-user preview installer with integrity checks, upgrade rollback and removal.

## Phase 5 native desktop · 2026-12-24

- Added a native CPUI dashboard, stick editor, USB timing view, profile library and settings.
- Added live local previews, linked edits, custom curves and calibration review. Users can save, import and export profiles.
- Shared read-only measurements with the CLI. Minimize cancels sampling. The existing 250 Hz configuration stays intact.

## Phase 4 read-only USB · 2026-12-24

- Added inventory, selected-controller endpoint inspection, service and filter status, and a timed verifier with device identity rechecks.
- Added an isolated simulation for driver lifecycle and failure recovery. No live driver controls or rate changes.

## Phase 3 core · 2026-12-24

- Added read-only tuned previews, dual stick calibration, 1024-entry curves, versioned JSON settings, device removal notifications and release benchmarks.
- Recorded the new 250 Hz baseline after the user reset and verified a local calibration profile. Live hardware coverage remains USB DualSense only.

## Technical validation · 2026-12-24

- Adopted Polygon as the working name.
- Added independent read-only Windows USB/HID and CPUI lifecycle probes. Measured physical stick travel and report delivery on one USB DualSense.

## Foundation · 2026-12-24

- Documented the Polygon design proposal, subsystem boundaries and phased acceptance criteria.
- Recorded the Windows development environment and read-only USB DualSense inventory.
- Identified unresolved USB scheduling and virtual output requirements and defined validation and recovery gates.

