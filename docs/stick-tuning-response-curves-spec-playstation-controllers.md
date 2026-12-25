# Feature Specification: Stick Tuning & Response Curves (Aim Consistency)

**Target Hardware:** PlayStation Controllers (DualShock 4 / DualSense / DualSense Edge) via USB HID or Bluetooth.\
**Target Platform:** PC (Windows/Linux) or Embedded/WebHID.\
**Goal:** Provide low-latency, competitive-grade analog stick tuning, deadzone control, response curve shaping, and precision calibration—similar to GameSir Connect or DualSense Edge software.

---

## 1. Input Data Pipeline (PlayStation HID)

### Raw Input Format

PlayStation controllers report analog stick axes as unsigned 8-bit integers (`0` to `255`):

* **Left Stick X/Y:** `LX`, `LY`
* **Right Stick X/Y:** `RX`, `RY`
* **Center (Neutral):** `127` or `128` (depends on unit calibration)

### Step 1: Normalization

Convert raw `uint8` values to signed floating-point vectors in `[-1.0, 1.0]`:

$$
x = \frac{\text{raw}_x - c_x}{127.5}, \quad y = \frac{\text{raw}_y - c_y}{127.5}
$$

*(Where $c_x, c_y$ are the calibrated resting center values, defaulting to `127.5`).*

> **Note for AI Agent:** Always process **Stick X and Y together as a 2D vector** $\vec{v} = (x, y)$ rather than independent 1D axes when applying radial deadzones and response curves. Independent axial processing causes "square-gate bias" and inconsistent diagonal aim speed.

---

## 2. Core Algorithms

### A. Radial Deadzones (Inner & Outer)

Convert the normalized vector $\vec{v} = (x, y)$ to polar coordinates:

* **Magnitude (Radius):** $r = \sqrt{x^2 + y^2}$
* **Unit Direction:** $\hat{u} = \left(\frac{x}{r}, \frac{y}{r}\right)$ (for $r > 0$)

Let $d_{\text{in}} \in [0.0, 0.5]$ be the **Inner Deadzone** and $d_{\text{out}} \in [0.5, 1.0]$ be the **Outer Deadzone** (default `1.0`).

1. **If $r \le d_{\text{in}}$:** Output $(0.0, 0.0)$.
2. **If $r \ge d_{\text{out}}$:** Clamp magnitude $r_{\text{scaled}} = 1.0$.
3. **Otherwise (Rescaled Linear Range):**

   $$
   r_{\text{scaled}} = \frac{r - d_{\text{in}}}{d_{\text{out}} - d_{\text{in}}}
   $$

* **Zero Deadzone Mode ($d_{\text{in}} = 0.0$):** Supported for Hall-effect / TMR modded DualSense controllers.
* **Anti-Deadzone (Optional Advanced Feature):** Adds a minimum output floor $a_{\text{in}}$ for games with hardcoded internal deadzones:

  $$
  r_{\text{out}} = a_{\text{in}} + r_{\text{curve}} \cdot (1.0 - a_{\text{in}})
  $$

---

### B. Stick Response Curves

Take the rescaled magnitude $r_{\text{scaled}} \in [0, 1]$ and pass it through a shaping function $f(r)$ to produce $r_{\text{curve}} \in [0, 1]$.

#### Supported Curve Presets

1. **Linear (Default / Raw Muscle Memory):**

   $$
   f(r) = r
   $$
2. **Power / Exponential (Precision Micro-Adjustments):**

   $$
   f(r) = r^{\gamma}
   $$
   * $\gamma > 1.0$ (e.g., `1.5` to `2.5`): Slower, finer center control for micro-aiming; ramps quickly near the edge.
   * $\gamma < 1.0$ (e.g., `0.5` to `0.8`): Aggressive / "Instant" feel for fast snap-turns.
3. **S-Curve / Cubic Bezier (Custom Multi-Point):** Allow users to define control points $(P_1, P_2)$ or a 3-to-5-point lookup table (LUT) interpolated via **monotone cubic spline** or **linear interpolation** for zero-overhead runtime evaluation.
   * For optimal CPU performance during 1000Hz–8000Hz polling, **pre-bake the active curve into a 256- or 1024-entry float LUT** whenever the user edits the curve.

---

### C. Axial Deadzone (Optional Toggle)

Some competitive players prefer a slight axial deadzone (typically `0.02`–`0.05`) to keep horizontal tracking straight without unintended vertical drift:

* Apply only if enabled by the user:
  * If $|x| < d_{\text{axial}}$, set $x = 0$.
  * If $|y| < d_{\text{axial}}$, set $y = 0$.

---

### D. Reconstruct & Output

Convert back to Cartesian coordinates:

$$
x_{\text{out}} = \hat{u}_x \cdot r_{\text{curve}}, \quad y_{\text{out}} = \hat{u}_y \cdot r_{\text{curve}}
$$

Clamp output to `[-1.0, 1.0]`, then map to the target virtual controller format (e.g., ViGEmBus DualShock 4 `uint8` `[0, 255]` or XInput `int16` `[-32768, 32767]`).

---

## 3. Precision Calibration Workflow

Implement a guided 2-step calibration routine saved per controller serial number:

1. **Center Calibration (Drift & Resting Offset):**
   * Prompt user to release both sticks for **2 seconds**.
   * Sample at least `100` consecutive HID reports.
   * Compute mean $(c_x, c_y)$ and standard deviation $(\sigma_x, \sigma_y)$.
   * Recommend a minimum inner deadzone of $3 \times \max(\sigma_x, \sigma_y)$ if jitter is detected.
2. **Outer Ring Circularity Calibration:**
   * Prompt user to slowly rotate both sticks along the outer plastic gate for **5 seconds**.
   * Record the maximum radius $r_{\max}(\theta)$ across 16 or 32 angular sectors.
   * Compute **Average Circularity Error** (%):

     $$
     \text{Error (\%)} = \text{mean}\left(\left|r_{\max}(\theta) - 1.0\right|\right) \times 100
     $$
   * Optionally normalize per-sector gain so the user hits a true `1.0` circle in every direction.

---

## 4. UI / UX Requirements for the Agent

Build a clean, real-time configuration screen featuring:

1. **Live Dual-Stick Visualizer:**
   * Two circular radar plots showing raw input (translucent dot) vs. tuned output (solid bright dot).
   * Shaded rings for Inner Deadzone and Outer Deadzone.
   * Trailing dot/heatmap during calibration to inspect circularity.
2. **Interactive Curve Graph:**
   * X-axis: Physical Stick Deflection (`0%` to `100%`).
   * Y-axis: In-Game Output (`0%` to `100%`).
   * Draggable control points + dropdown for presets (`Linear`, `Precise`, `Dynamic`, `Custom`).
   * Real-time moving dot along the curve tracking the current stick magnitude $r$.
3. **Numeric Sliders & Independent L/R Toggle:**
   * Sliders + direct numeric entry for `Inner Deadzone`, `Outer Deadzone`, and `Curve Factor`.
   * Toggle to link or unlink Left Stick (movement) and Right Stick (aim) settings.
4. **Profile Persistence:**
   * Save/load JSON profiles per game (e.g., `fps_zero_dz.json`, `balanced.json`).

---

## 5. JSON Profile Schema

```json
{
  "profile_name": "Competitive FPS",
  "controller_type": "DualSense",
  "left_stick": {
    "center_offset": { "x": 127.8, "y": 127.2 },
    "inner_deadzone": 0.03,
    "outer_deadzone": 0.98,
    "axial_deadzone": 0.0,
    "anti_deadzone": 0.0,
    "curve_type": "linear",
    "curve_points": [[0.0, 0.0], [1.0, 1.0]]
  },
  "right_stick": {
    "center_offset": { "x": 128.1, "y": 127.5 },
    "inner_deadzone": 0.01,
    "outer_deadzone": 1.0,
    "axial_deadzone": 0.0,
    "anti_deadzone": 0.0,
    "curve_type": "power",
    "curve_gamma": 1.4,
    "curve_points": [[0.0, 0.0], [0.25, 0.14], [0.5, 0.38], [0.75, 0.67], [1.0, 1.0]]
  }
}
```

---

## 6. Performance & Latency Constraints

* **Zero Allocations in Hot Loop:** Do not allocate arrays/objects inside the HID polling thread.
* **Thread Priority:** Run the input processing loop at high priority to maintain consistent **1ms (1000Hz)** or lower latency.
* **Bypass Support:** If `inner_deadzone == 0`, `outer_deadzone == 1`, and `curve_type == "linear"`, allow a fast-path pass-through to minimize overhead.