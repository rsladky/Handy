# Handy — Gesture & Voice Computer Control (Design Doc)

> Status: **Design only — no implementation yet.** This document is the agreed
> specification. When you're ready to build, this can be copied into the repo as
> `~/Perso/Handy/DESIGN.md`.

## Context

You want a background application that turns a plain webcam + microphone into a
hands-free control surface for your computer, with the primary use case being
**manipulating 3D objects in any software** (Blender, CAD, game engines) without
touching a mouse or keyboard. The core need: move the cursor, left/right click,
and issue modifier-clicks (e.g. `Ctrl`+click) via hand gestures, plus an
optional voice channel for dictation and command shortcuts. It must run quietly
in the background and be toggleable so it never fights you while you type.

This is also a deliberate **Rust learning project** — the stack is chosen to be
fully Rust end-to-end, accepting that the hand-tracking model wiring is more
manual than Python/MediaPipe would be.

## Decisions (locked in)

| Choice | Decision |
|---|---|
| Language / core stack | **Rust** (full stack, learning goal) |
| Target platforms | **Cross-platform** (Linux X11/Wayland, Windows, macOS) via an input-abstraction layer |
| Hand tracking inference | **`ort` (ONNX Runtime)** running MediaPipe hand models converted to ONNX |
| Build approach | **Rust from the start** (use MediaPipe reference for model I/O) |
| Cursor mapping | **Hybrid** — relative/trackpad motion + smoothing + a precision slow-mode gesture |
| Gesture vocabulary | **Pinch-based** (index+thumb = left, middle+thumb = right, hold = drag) |
| Voice processing | **Local Whisper** (`whisper-rs` / whisper.cpp) |
| Voice behaviour | **Both** command mode (keyword → shortcut) and dictation mode (speech → typed text) |
| Activation | **User-selectable**: hotkey toggle *or* gesture-to-wake |
| UI | **Tray icon + TOML config file** (`tray-icon` + `global-hotkey`) |

## Goals / Non-Goals

**Goals**
- Low-latency (< ~50 ms hand→cursor) relative cursor control usable for precise 3D work.
- Reliable left / right / drag / modifier-click with low false-positive rate.
- Fully local, private (no cloud, camera only active when engaged).
- Background/tray-resident, cross-platform, single Rust binary + model assets.

**Non-Goals (v1)**
- Multi-user or network features.
- Full sign-language vocabulary — a small fixed gesture set only.
- Replacing the keyboard entirely — voice is an assist, not a full text IDE.
- Perfect Wayland input parity (see Risks — Wayland injection is experimental).

## Architecture

A multi-threaded pipeline connected by channels (`crossbeam-channel`). No async
runtime needed; each stage is a thread.

```
 ┌────────────┐   frames   ┌──────────────┐  landmarks  ┌───────────────┐
 │  Camera    │──────────▶ │ Hand Tracker │───────────▶ │  Gesture FSM  │
 │ (nokhwa)   │            │ (ort/ONNX)   │             │ + Cursor map  │
 └────────────┘            └──────────────┘             └──────┬────────┘
                                                                │ intents
 ┌────────────┐  audio    ┌──────────────┐  text/cmd   ┌───────▼────────┐
 │ Microphone │─────────▶ │ Voice Engine │───────────▶ │  Input Router  │
 │ (cpal)     │           │ (whisper-rs) │             │  (enigo)       │
 └────────────┘           └──────────────┘             └───────┬────────┘
                                                               ▼
 ┌────────────────────────────────────────┐          OS mouse/keyboard
 │ Control plane: tray-icon, global-hotkey,│          events
 │ config (TOML), activation state machine │
 └────────────────────────────────────────┘
```

**Control plane** owns the app state (`Active` / `Idle` / mode), reacts to the
hotkey and tray menu, and gates whether the Gesture FSM and Voice Engine are
allowed to emit input. When idle, the camera stream is paused (privacy + CPU).

## Tech Stack (crates)

| Concern | Crate | Notes |
|---|---|---|
| Camera capture | `nokhwa` | Cross-platform webcam; request MJPEG/RGB frames. |
| Inference | `ort` (2.0.0-rc.x) | ONNX Runtime wrapper; production-ready, GPU EPs (CUDA/DirectML/CoreML) optional. |
| Tensors / image prep | `ndarray`, `image`, `fast_image_resize` | Letterbox resize + normalize for model input. |
| Input injection | `enigo` | Mouse move/click + key events on Win/macOS/X11; Wayland behind experimental feature flag (see Risks). |
| Global hotkey | `global-hotkey` | For the activation toggle. |
| Tray UI | `tray-icon` (+ `winit` event loop) | Status icon, menu: On/Off, activation mode, quit. |
| Voice STT | `whisper-rs` | Bindings to whisper.cpp; ships a local `ggml` model (e.g. `base.en`/`small`). |
| Audio capture | `cpal` | Cross-platform mic input; feed 16 kHz mono to Whisper. |
| VAD (optional) | `webrtc-vad` or energy gate | Detect speech start/stop to segment Whisper input. |
| Config | `serde` + `toml` | `config.toml` hot-reload optional via `notify`. |
| Channels / threads | `crossbeam-channel` | Stage-to-stage messaging. |
| Logging | `tracing` + `tracing-subscriber` | Diagnostics; log to file in background mode. |
| Errors | `anyhow` (app) / `thiserror` (libs) | |

## Hand-Tracking Pipeline (the hard part)

MediaPipe's two-stage design, reimplemented over ONNX. Models are the MediaPipe
Hands models converted TFLite→ONNX (via `tf2onnx` + `onnx-simplifier`);
pre-converted versions exist (e.g. OpenCV Zoo `palm_detection_mediapipe` and
`handpose_estimation_mediapipe` on Hugging Face).

1. **Palm detection** (`palm_detection_full.onnx`) — run on the full frame only
   when no hand is currently tracked. Outputs anchor-based boxes + keypoints;
   requires **anchor decoding + non-max suppression** (implement in Rust).
2. **ROI derivation** — from the detected/previous palm, compute a rotated,
   padded crop of the hand.
3. **Hand landmark** (`hand_landmark_full.onnx`) — run each frame on the ROI;
   outputs **21 3D landmarks** + handedness + presence score.
4. **Tracking shortcut** — while presence score stays high, derive next-frame ROI
   from current landmarks and **skip palm detection** (MediaPipe's key latency
   trick). Re-run palm detection only when presence drops.

Landmarks (normalized) feed the Gesture FSM and cursor mapping. Start CPU-only;
add a GPU execution provider later if latency demands.

## Gesture Design

Cursor driven by the **index-fingertip (landmark 8)** / palm center; clicks by
**pinch distances** normalized against hand size (distance wrist→index-MCP) so
they're scale-invariant to how close the hand is to the camera.

**Cursor (hybrid mapping)**
- Default: **relative** motion — frame-to-frame fingertip delta × sensitivity,
  with **One-Euro filter** smoothing to kill jitter, and light acceleration.
- **Precision slow-mode**: a dedicated pose (e.g. pinky raised, or a soft
  half-pinch) scales sensitivity down for fine placement.
- Optional **clutch**: only move the cursor while the hand is in a "control"
  pose (open palm facing camera), so you can reposition your arm without drift.

**Click / modifier vocabulary (pinch-based)**
| Gesture | Action |
|---|---|
| Index + thumb pinch (tap) | Left click |
| Index + thumb pinch (hold) | Left button down → **drag**; release on unpinch |
| Middle + thumb pinch (tap) | Right click |
| Ring + thumb pinch | Middle click (orbit/pan in many 3D apps) |
| Held modifier pose (e.g. fist / thumb tucked) while pinching | **Ctrl + click** (extend to Shift/Alt) |
| Pinky raised / half-pinch | Precision slow-mode |
| Two hands (optional later) | One hand cursor, other hand issues clicks/modifiers |

All gestures pass through a **debounce + hysteresis** state machine (enter
threshold ≠ exit threshold, minimum dwell frames) to prevent flicker and
double-fires. Thresholds live in config and are tunable.

## Voice Subsystem

- `cpal` captures mic → ring buffer → VAD segments utterances → `whisper-rs`
  transcribes locally.
- **Command mode**: transcript matched against a config-defined command table
  (fuzzy/keyword) → mapped to `enigo` key chords or app intents
  (e.g. "undo" → `Ctrl+Z`, "select tool", "delete", "save").
- **Dictation mode**: transcript typed verbatim at the focus via `enigo`.
- Mode switch via a spoken keyword ("command mode" / "dictation mode"), tray
  menu, or a hotkey. Voice is **push-to-talk or wake-gated** by default so it's
  not always transcribing.

## Activation (user-selectable)

Config field `activation.mode = "toggle" | "gesture"`.
- **`toggle`**: `global-hotkey` (default `Ctrl+Alt+Space`) flips Active/Idle.
  Camera stream starts/stops with state.
- **`gesture`**: camera watches at low rate; a specific **wake pose** (e.g.
  open palm held ~1 s) transitions to Active; an **sleep pose** (or timeout of
  no hand) returns to Idle.
- Tray icon reflects state (color/label). Both modes gate input emission so the
  app never moves the mouse while Idle.

## Configuration (`config.toml`)

```toml
[activation]
mode = "toggle"            # "toggle" | "gesture"
hotkey = "Ctrl+Alt+Space"
wake_pose = "open_palm"

[camera]
index = 0
width = 640
height = 480
fps = 30

[cursor]
sensitivity = 1.6
smoothing = 0.5           # One-Euro beta
precision_scale = 0.35
clutch_required = true

[gestures]
pinch_enter = 0.35        # normalized distance thresholds
pinch_exit  = 0.5
dwell_frames = 3

[voice]
enabled = true
model = "base.en"
default_mode = "command"  # "command" | "dictation"
push_to_talk = true

[[voice.commands]]
phrase = "undo"
keys   = "Ctrl+Z"
```

## Proposed Project Structure

```
Handy/
├─ Cargo.toml                 # workspace
├─ crates/
│  ├─ app/                    # binary: tray, control plane, wiring
│  ├─ vision/                 # camera + ort pipeline + landmarks
│  ├─ gestures/               # FSM, pinch detection, cursor mapping (One-Euro)
│  ├─ voice/                  # cpal + whisper-rs + command table
│  ├─ input/                  # enigo abstraction (per-OS quirks isolated here)
│  └─ config/                 # serde/toml types + defaults
├─ models/                    # palm_detection.onnx, hand_landmark.onnx
├─ assets/                    # tray icons
└─ config.toml
```

Isolating `input/` behind a trait (`fn move_rel`, `fn click`, `fn key_chord`)
keeps the cross-platform mess (esp. Wayland) in one place.

## Build Roadmap (phased, for when you implement)

1. **Skeleton**: workspace, tray icon, hotkey toggle, config load, logging. State machine with fake intents that log.
2. **Vision**: `nokhwa` capture → `ort` hand-landmark on a static ROI → draw/log 21 landmarks. Then add palm detection + NMS + the tracking shortcut.
3. **Cursor**: relative mapping + One-Euro smoothing via `enigo` (validate on X11/Windows first).
4. **Gestures**: pinch FSM → left/right/drag; then modifier poses → Ctrl+click.
5. **Activation modes**: wire toggle vs gesture-to-wake; camera pause on Idle.
6. **Voice**: `cpal` + VAD + `whisper-rs`; command table; then dictation typing.
7. **Polish**: per-OS input backends, Wayland path, calibration, packaging.

## Risks & Mitigations

- **Wayland input injection** — `enigo` Wayland support is experimental (libei,
  behind a feature flag) and buggy; may need `ydotool`/`uinput` (adds a
  permission/setup step) as a fallback backend. **Mitigate**: develop the cursor
  layer on X11 or Windows first; keep injection behind the `input/` trait so a
  Wayland-specific backend can be swapped in.
- **ONNX model wiring** — anchor decode + NMS + ROI math is fiddly. **Mitigate**:
  follow the MediaPipe paper/graph and validate landmark output visually before
  building gestures on top.
- **Latency/CPU** — full-res per-frame inference can be heavy. **Mitigate**: use
  the tracking shortcut (skip palm detect), downscale input, add a GPU execution
  provider (`ort` CUDA/DirectML/CoreML) if needed.
- **Gesture false-positives** — **Mitigate**: normalized thresholds +
  hysteresis + dwell frames, all tunable in config.
- **"Mouse runs away"** — **Mitigate**: clutch pose + hard Idle gating + a
  panic hotkey to force Idle.

## Verification (once built)

- **Vision**: debug window/overlay showing 21 landmarks tracking the hand at ≥ 30 fps.
- **Cursor**: hand motion moves the OS cursor smoothly; slow-mode reduces speed.
- **Clicks**: pinch triggers exactly one left click (test in a paint app);
  right pinch → context menu; hold-pinch drags a 3D object in Blender.
- **Modifier**: Ctrl+click multi-selects in Blender.
- **Activation**: hotkey toggles on/off; in gesture mode, wake pose engages and
  timeout disengages; camera LED off when Idle.
- **Voice**: "undo" reverts an action (command mode); dictation types spoken
  text into a text field; local-only (verify no network with `ss`/`tcpdump`).
- **Cross-platform**: smoke-test cursor+click on X11 and Windows; document
  Wayland setup steps.

## Sources
- [enigo — cross-platform input (Wayland experimental)](https://github.com/enigo-rs/enigo)
- [ort — ONNX Runtime for Rust](https://ort.pyke.io/)
- [MediaPipe Hands paper](https://arxiv.org/pdf/2006.10214)
- [OpenCV Zoo palm detection (ONNX)](https://huggingface.co/opencv/palm_detection_mediapipe)
- [OpenCV Zoo hand landmark (ONNX)](https://huggingface.co/opencv/handpose_estimation_mediapipe)
- [whisper-rs](https://github.com/tazz4843/whisper-rs)
- [nokhwa camera crate](https://crates.io/crates/nokhwa)
