# Technical Specification: USB Polling Rate Overclocking (`hidusbf`-Style)

**Target Hardware:** PlayStation Controllers (DualShock 4 / DualSense / DualSense Edge) over USB.\
**Target OS:** Windows 10 / 11 (x64).\
**Goal:** Reduce USB input latency from default `4 ms–8 ms` (`125 Hz–250 Hz`) down to **`1 ms` (`1000 Hz`)** or **`0.125 ms–0.5 ms` (`2000 Hz–8000 Hz`)** by overriding the USB endpoint `bInterval` descriptor at the driver level—the same mechanism used by **hidusbf**.

---

## 1. How `hidusbf` Works (Core Mechanism)

Every USB HID device advertises a **polling interval (`bInterval`)** inside its USB Interrupt IN Endpoint Descriptor. The Windows USB host controller driver (`usbhub3.sys` / `usbxhci.sys`) reads this value during device enumeration and schedules polling accordingly.

* **Full-Speed USB (USB 1.1 / 2.0 FS):** `bInterval` is expressed directly in **milliseconds** ($1\text{ ms}$ to $255\text{ ms}$).
  * `bInterval = 8` $\rightarrow 125\text{ Hz}$ (`8 ms`)
  * `bInterval = 4` $\rightarrow 250\text{ Hz}$ (`4 ms`)
  * `bInterval = 2` $\rightarrow 500\text{ Hz}$ (`2 ms`)
  * `bInterval = 1` $\rightarrow 1000\text{ Hz}$ (`1 ms`)
* **High-Speed USB (USB 2.0 HS):** `bInterval` uses the formula $2^{(bInterval - 1)} \times 125\ \mu\text{s}$.
  * `bInterval = 4` $\rightarrow 1000\text{ Hz}$ (`1 ms`)
  * `bInterval = 3` $\rightarrow 2000\text{ Hz}$ (`0.5 ms`)
  * `bInterval = 2` $\rightarrow 4000\text{ Hz}$ (`0.25 ms`)
  * `bInterval = 1` $\rightarrow 8000\text{ Hz}$ (`0.125 ms`)

### The Filter Driver Interception

Instead of modifying hardware firmware, a `hidusbf`-style tool installs a **WDM/KMDF Lower Filter Driver** directly beneath `hidusb.sys` for a specific USB device instance (`VID_XXXX&PID_XXXX`).

1. **Intercept Configuration Descriptor Requests:** When Windows sends `URB_FUNCTION_GET_DESCRIPTOR_FROM_DEVICE` (for `USB_CONFIGURATION_DESCRIPTOR_TYPE`), the filter driver passes the request down to the USB bus driver.
2. **Patch `bInterval` on Completion:** In the IRP completion routine, the filter walks the returned descriptor buffer looking for `USB_ENDPOINT_DESCRIPTOR_TYPE` (`0x05`) where:
   * `bmAttributes & USB_ENDPOINT_TYPE_MASK == USB_ENDPOINT_TYPE_INTERRUPT` (`0x03`)
   * `bEndpointAddress & 0x80` (Interrupt **IN** endpoint)
3. **Overwrite Value:** It replaces `endpointDesc->bInterval` with the user's configured target interval before returning the IRP up to `hidusb.sys`.
4. **Re-enumerate Device:** The user-mode app disables and re-enables the USB device node (via SetupAPI) so Windows re-reads the patched descriptor and applies the new polling schedule.

---

## 2. PlayStation Controller Hardware Notes

* **DualShock 4 (CUH-ZCT1 / ZCT2):**
  * Defaults to **250 Hz (`4 ms`)** over USB.
  * Cleanly supports **1000 Hz (`1 ms`)** overclocking.
* **DualSense & DualSense Edge:**
  * Defaults to **250 Hz (`4 ms`)** over USB.
  * Cleanly supports **1000 Hz (`1 ms`)** (`bInterval = 1`).
  * **High-Rate Warning (2000Hz–8000Hz):** Overclocking above `1000 Hz` on Full-Speed USB devices can cause **audio dropouts (3.5mm jack)**, **jitter**, or **no improvement** if the controller's internal MCU only generates new reports at `1000 Hz`.
* **Bluetooth:** `hidusbf`-style USB filtering **does not apply** to Bluetooth connections.

---

## 3. Architecture (Two-Component Design)

### Component A: Kernel-Mode Filter Driver (`.sys`)

* **Framework:** WDM or KMDF (C/C++ via Windows Driver Kit).
* **Role:** Minimal-footprint lower filter attached via `LowerFilters` registry value on the target device's hardware key (`HKLM\SYSTEM\CurrentControlSet\Enum\USB\<VID_PID>\<Instance>`).
* **Responsibilities:**
  * Read target polling rate / `bInterval` from the device's registry parameters (`Rate`, `FilterOn`).
  * Intercept `IOCTL_INTERNAL_USB_SUBMIT_URB`.
  * Patch `bInterval` on matching Interrupt IN endpoints.
  * Fail gracefully (pass-through untouched) on any unexpected descriptor format to avoid BSODs.

### Component B: User-Mode Companion App (GUI / CLI)

* **Device Enumeration:** Use **SetupAPI** (`SetupDiGetClassDevs`) + `GUID_DEVINTERFACE_HID` to list connected USB HID devices, displaying:
  * Friendly Name (e.g., *Sony DualSense Wireless Controller*)
  * VID / PID (e.g., `054C:0CE6` for DualSense, `054C:05C4` / `054C:09CC` for DS4)
  * Current `bInterval` & Effective Polling Rate (`Hz`)
  * Filter Status (`Active` / `Inactive`)
* **Controls:**
  * Checkbox: **Filter On Device** (adds/removes driver from `LowerFilters`).
  * Dropdown: Target Rate (`Default`, `125`, `250`, `500`, `1000`, `2000`, `4000`, `8000` Hz).
  * Button: **Install / Restart Device** (calls `SetupDiChangeState` with `DICS_DISABLE` then `DICS_ENABLE`).
* **Real-Time Polling Rate Verifier:**
  * Read raw HID input reports on a dedicated high-priority thread using `QueryPerformanceCounter` (QPC).
  * Measure **Average Delta Time (`ms`)**, **Effective Rate (`Hz`)**, and **Jitter / Standard Deviation**.

---

## 4. Windows Security & Signing Constraints (CRITICAL)

Modern Windows 10/11 **will not load unsigned kernel drivers**. The AI agent must account for:

1. **Production Deployment:** Requires an **EV Code Signing Certificate** and **Microsoft WHQL / Attestation Signing** via the Windows Hardware Dev Center.
2. **Development / Testing:** Enable Test Signing mode (`bcdedit /set testsigning on`) or disable Secure Boot in UEFI during local driver development.
3. **Anti-Cheat Compatibility:** Unsigned or test-signed kernel drivers are blocked by kernel anti-cheats (Vanguard, EAC, BattlEye). Only properly signed filter drivers should be used in competitive titles.

---

## 5. Verification & Safety Checklist

* \[ \] **Only attach to targeted `VID:PID`**, never globally to all USB hubs or keyboards/mice unless explicitly requested.
* \[ \] **Rollback Button:** Include a one-click **"Restore Default"** option that removes the `LowerFilters` registry entry and restarts the device.
* \[ \] **Verify True Report Rate:** Display both the **negotiated `bInterval`** (what Windows *asks* for) and the **measured QPC rate** (how often the controller *actually* sends new frames) so users can spot fake/duplicate polls.
* \[ \] **Port Stability Check:** Warn the user if excessive USB errors or missed frames occur, advising them to use a direct **rear motherboard USB 2.0/3.0 port** (avoid front-panel hubs).