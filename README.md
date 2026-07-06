# Handy

Hands-free computer control in Rust: a webcam turns your hand into the mouse —
move the cursor, pinch to click, drag, and Ctrl+click — precise enough to
manipulate 3D objects in any software (Blender, CAD, game engines). A local
Whisper voice channel adds spoken commands ("undo") and free dictation.

Fully local and private: no cloud, and the camera only runs while control is
engaged.

> **Status: early development.** Phase 1 of 7 (project skeleton) is done —
> the background app runs with a tray icon, activation state machine, and
> config, but hand tracking is not wired up yet. This is also a deliberate
> Rust learning project.

## How it will work

- **Cursor** — relative "trackpad" motion from the index fingertip, One-Euro
  smoothing, plus a precision slow-mode pose for fine 3D work.
- **Clicks** — index+thumb pinch = left, middle+thumb = right, hold = drag,
  modifier pose while pinching = Ctrl+click.
- **Voice** — local Whisper (`whisper-rs`): command mode (phrase → shortcut)
  and dictation mode.
- **Activation** — global hotkey toggle *or* gesture-to-wake (open palm),
  your choice; the mouse never moves while Idle.

The full architecture, gesture vocabulary, stack rationale, and phased
roadmap live in [DESIGN.md](DESIGN.md).

## Stack

Rust end-to-end: [`ort`](https://ort.pyke.io/) (ONNX Runtime) running the
MediaPipe hand models, `nokhwa` (camera), `enigo` (input injection),
`whisper-rs` (speech-to-text), `tray-icon` + `global-hotkey` + `winit`
(background app / control plane).

## Running (Phase 1 skeleton)

Requires Rust and, on Linux, `gtk3` + `libappindicator-gtk3` for the tray.

```sh
cargo run -p app
```

A config is created at `~/.config/handy/config.toml` on first run. The
skeleton logs fake gesture intents gated by the Idle/Active state machine:

- `Ctrl+Alt+Space` — toggle Active/Idle (X11/Windows; limited on native Wayland)
- tray menu — toggle, switch activation mode, quit
- stdin fallback — `t` toggle, `m` switch mode, `q` quit

## Roadmap

1. ~~Skeleton: workspace, tray, hotkey, config, state machine~~ ✅
2. Vision: camera capture + ONNX hand-landmark pipeline
3. Cursor: relative mapping + smoothing via `enigo`
4. Gestures: pinch FSM → clicks, drags, modifier-clicks
5. Activation modes: hotkey toggle vs gesture-to-wake
6. Voice: VAD + Whisper, command table + dictation
7. Polish: per-OS input backends, Wayland path, calibration, packaging

## License

MIT
