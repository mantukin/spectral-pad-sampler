<p align="center">
  <img src="pad-sampler-app/src/assets/app-icon.webp" width="160" height="160" alt="Spectral Pad Sampler Logo">
</p>

<h1 align="center">Spectral Pad Sampler</h1>

<p align="center">
  <strong>A Rust-powered toolkit for creating atmospheric ambient pads from spectral fingerprints of any audio</strong>
</p>

<p align="center">
  <a href="#about">About</a> •
  <a href="#features">Features</a> •
  <a href="#repository-structure">Structure</a> •
  <a href="#installation-and-build">Build</a> •
  <a href="#credits--third-party-dependencies">Credits</a>
</p>

<p align="center">
  <img src="showcase/app-screenshot.webp" width="700" alt="Spectral Pad Sampler — Tauri Desktop App">
</p>

---

## About

**Spectral Pad Sampler** is a complete sound-design toolchain that generates lush, evolving ambient pads from any audio source — vocals, guitars, field recordings, noise, percussion loops, or anything else you feed it.

The core algorithm analyzes the spectral composition of a source file via a configurable STFT (Short-Time Fourier Transform), averages the frequency magnitudes across all analysis frames, and resynthesizes a new audio signal using randomized phases seeded by a user-controlled value. The resulting timbre captures the harmonic "fingerprint" of the original recording while producing a completely new, continuously evolving drone.

The generated (or raw-loaded) sound is then loaded into a fully polyphonic, pitch-shifting sampler with ADSR envelopes, filters, loop modes, time-stretch, reverse playback, and BPM-synced grid snapping.

The project ships in two forms:

| Variant | Technology | Use case |
|---|---|---|
| **Desktop App** | [Tauri 2](https://v2.tauri.app/) — HTML/CSS/JS frontend, Rust backend | Standalone sound design and experimentation |
| **VST3 Plugin** | [nih-plug](https://github.com/robbert-vdh/nih-plug) + [egui](https://github.com/emilk/egui) GUI | Integrates directly into any VST3-compatible DAW |

Both variants share the same Rust DSP engine and offer feature parity.

---

## Features

### Audio Input

* **Supported formats**: WAV, FLAC, OGG Vorbis, MP3, M4A/AAC — decoded via [Symphonia](https://github.com/pdeljanov/Symphonia) (compiled with all codecs enabled).
* **File selection**: Click the drop zone to open a native file dialog, or **drag-and-drop** an audio file directly onto the window.
* **USE RAW mode**: Skip spectral synthesis entirely and load the source audio file directly into the sampler as a playable instrument — useful for loop slicing and general sampling.

### Spectral Pad Generation

The pad generator applies the following DSP pipeline to the loaded audio:

| Parameter | Range | Description |
|---|---|---|
| **Mode** | `MEAN` / `RMS` | `MEAN` — arithmetic mean of FFT magnitudes, yielding an airy, transparent timbre. `RMS` — root-mean-square averaging, producing thicker, energy-dense pads. |
| **FFT Size** | 1 024 — 65 536 | Window size for the STFT analysis. Larger values capture finer frequency resolution at the cost of temporal smearing. |
| **Hop %** | 5 — 100 % | Overlap between successive analysis frames (as a percentage of the FFT window). Lower values = more frames = smoother average. |
| **Duration** | 3 — 45 s | Length of the synthesized output signal. |
| **Fade** | 0 — 15 s | Fade-in and fade-out applied to the generated pad to eliminate clicks at boundaries. |
| **Seed** | 1 — 99 | Random seed for the phase randomization step. Same seed + same source = identical output, making results reproducible. |
| **Spectral Contrast** | on/off | Post-processing of the averaged magnitude spectrum to shape the tonal balance. Controlled by three sub-parameters: |
| ↳ Threshold | 1 — 99 % | Percentile cutoff separating "quiet" bins from "loud" bins. |
| ↳ Boost Exp | 0.2 — 2.0 | Exponent applied to bins above the threshold (amplification of harmonics). |
| ↳ Suppress Exp | 1.0 — 5.0 | Exponent applied to bins below the threshold (attenuation of noise/mud). |

### Polyphonic Sampler Engine

* **Volume ADSR Envelope** — Attack (0.01 – 8 s), Decay (0.01 – 8 s), Sustain (0.0 – 1.0), Release (0.05 – 10 s).
* **Low-Pass & High-Pass Filters** — Logarithmic cutoff from 20 Hz to 20 kHz.
* **Filter Envelope** — Modulates the LPF cutoff via the same ADSR shape, adding dynamic movement to the timbre.
* **Volume** — Master gain from 0.0 to 2.0.
* **Root Note** — Selectable from C3 to C5; defines the pitch center of the sample.
* **Mono / Stereo toggle** — Collapse stereo to mono in real-time.

### Playback Modes

| Mode | Description |
|---|---|
| **Resample** | Classical sampler pitch-shifting: the sample is resampled at different rates to change pitch, which also changes playback speed proportionally. |
| **Stretch** | Granular time-stretch mode powered by [Signalsmith Stretch](#credits--third-party-dependencies). Pitch is controlled independently from playback speed. Speed is adjustable from **0.10× to 3.00×** via an exponential slider. |
| **Reverse** | Invert the playback direction of the entire buffer. Works in both Resample and Stretch modes. |

### Loop & Range

* **Loop toggle** with configurable **crossfade** (0 / 10 / 25 / 50 / 100 / 200 / 500 ms) for seamless looping.
* **Start / End markers** — drag the handles directly on the waveform visualizer to set the active playback region.

### Waveform Visualizer

* **Horizontal zoom** — scroll the mouse wheel over the waveform canvas to zoom in/out (anchored to the cursor position, down to 0.5 % of the buffer).
* **Vertical zoom** — hold `Ctrl` + scroll to scale the waveform amplitude (0.2× to 50×).
* **Panning** — click and drag the waveform canvas to scroll through the buffer when zoomed in.
* **Real-time playhead cursors** — each active voice renders a color-coded cursor on the waveform, showing its current position in the buffer.
* **Active voice counter** — displayed in the header bar in real-time.

### BPM Grid & Snapping

When **Stretch** mode is active, the app provides a BPM-synced grid system:

* **Automatic BPM detection** — on file load, the app uses a neural beat-tracking model ([beat-this](#credits--third-party-dependencies)) to detect the tempo and first-beat offset. If the filename contains a BPM value (e.g. `loop_120bpm.wav`), it takes priority.
* **Manual BPM override** — editable BPM field for manual correction.
* **Grid Offset** — fine-tune the grid position in milliseconds.
* **Grid Division** — choose between 1/4, 1/8, 1/12, or 1/16 note subdivisions.
* **SNAP toggle** — when enabled, the start/end range markers snap to the nearest grid line, and grid lines are drawn on the waveform display.

### Input Methods

| Method | Details |
|---|---|
| **MIDI controller** | Plug-and-play via WebMIDI (Tauri app) or DAW MIDI routing (VST). Status LED and device name displayed in the header. |
| **Computer keyboard** | Piano layout mapped to QWERTY: white keys `A S D F G H J K L ;` → C D E F G A B C D E, black keys `W E T Y U O P` → C# D# F# G# A# C# D#. Two octaves visible. |
| **Virtual piano** | Click or drag across the on-screen piano keyboard with the mouse. |
| **Octave shift** | `◀ Oct -` and `Oct + ▶` buttons shift the keyboard range (octaves 1 – 7). Current range displayed on the LED panel. |

### Export

* **WAV export** — save the generated (or raw) pad to disk as a **24-bit WAV** file via a native save dialog.

### VST3 Plugin Specifics

* **Full egui GUI** — the VST3 plugin includes a complete graphical editor built with [`nih_plug_egui`](https://github.com/robbert-vdh/nih-plug), providing the same controls as the desktop app.
* **DAW parameter automation** — all sampler parameters (ADSR, filters, speed, loop, etc.) are exposed as automatable DAW parameters.
* **State persistence** — the plugin serializes its full state (loaded audio, file path, crop region, detected BPM, grid offset) into the DAW project, so sessions restore exactly as they were saved.
* **BPM sync** — can optionally sync playback speed to the DAW transport tempo.

---

## Repository Structure

| Directory | Description |
|---|---|
| `pad-sampler-app/` | Desktop Tauri 2 application. Frontend: HTML5 / CSS3 / Vanilla JS. Backend: Rust with [Rodio](https://github.com/RustAudio/rodio) for audio output and [Symphonia](https://github.com/pdeljanov/Symphonia) for decoding. |
| `pad-sampler-vst/` | VST3 plugin. Built with [nih-plug](https://github.com/robbert-vdh/nih-plug) + [nih_plug_egui](https://github.com/robbert-vdh/nih-plug) for the editor GUI. |
| `ssstretch/` | **Third-party library.** Rust FFI bindings for [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch) — a high-quality C++ time-stretching and pitch-shifting engine by [Signalsmith Audio](https://signalsmith-audio.co.uk/). Included as a local path dependency. |
| `models/` | **Third-party models.** Pre-trained ONNX neural network weights from the [beat-this-rs](https://github.com/danigb/beat-this-rs) project, used for AI-based BPM and beat-grid detection. |

---

## Installation and Build

### Ready-to-Use Installers (Windows)

Pre-compiled installers for both the standalone desktop application and the VST3 plugin are available on the [Releases](https://github.com/mantukin/spectral-pad-sampler/releases) page:

* **Spectral Pad Sampler App (v3.0.0)**:
  * `SPS_App_x64-setup.exe` — standard NSIS executable installer.
  * `SPS_App_x64.msi` — WiX-based MSI installer.
* **Spectral Pad Sampler VST3 Plugin (v3.0.0)**:
  * `SPS_VST3_Installer.exe` — automated installer that deploys the `PadSampler.vst3` bundle directly into your system's VST3 directory (`C:\Program Files\Common Files\VST3`) and registers the plugin in Windows (with full uninstall support and custom app icon in Apps & Features).

### Prerequisites

| Tool | Purpose |
|---|---|
| [Rust toolchain](https://rustup.rs/) | Compile all Rust crates |
| [Node.js](https://nodejs.org/) | Build the Tauri frontend assets |
| C++ compiler (MSVC / GCC / Clang) | Required by `ssstretch` to compile the Signalsmith Stretch C++ source |

### Tauri Desktop App

```bash
cd pad-sampler-app
npm install
npm run tauri dev       # development mode with hot-reload
npm run tauri build     # production .exe / .msi bundle
```

### VST3 Plugin

```bash
cd pad-sampler-vst
build_vst3.bat          # compiles + installs to C:\Program Files\Common Files\VST3\
```

The build script copies the compiled `.vst3` bundle to the system VST3 directory. Run it in an **elevated (Administrator) terminal** if the copy step fails due to permissions. Alternatively, manually copy `target/release/pad_sampler_vst.dll` to your DAW's VST3 scan folder.

---

## Credits & Third-Party Dependencies

This project is inspired by and builds upon the original concept of **Reverberated Averages** by **Marc Evanstein** — [marcevanstein.com/ReverberatedAverages](https://marcevanstein.com/ReverberatedAverages/). His web tool demonstrated the idea of averaging FFT magnitudes across analysis frames and resynthesizing audio with randomized phases, which forms the mathematical foundation of the spectral generation pipeline used here.

The following third-party projects are used as dependencies:

| Component | Author | Role in this project |
|---|---|---|
| [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch) | [Signalsmith Audio](https://signalsmith-audio.co.uk/) | C++ time-stretching and pitch-shifting engine, accessed via the [`ssstretch`](https://crates.io/crates/ssstretch) Rust FFI bindings. Powers the Stretch playback mode. |
| [beat-this-rs](https://github.com/danigb/beat-this-rs) | [danigb](https://github.com/danigb) | Rust port of the Beat This neural network for automatic BPM and beat-grid detection from audio. ONNX model weights are shipped in the `models/` directory. |
| [nih-plug](https://github.com/robbert-vdh/nih-plug) | [Robbert van der Helm](https://github.com/robbert-vdh) | Rust framework for building VST3 (and CLAP) audio plugins, including the `nih_plug_egui` crate for the plugin's graphical editor. |
| [Symphonia](https://github.com/pdeljanov/Symphonia) | [Philip Deljanov](https://github.com/pdeljanov) | Pure-Rust audio decoding library. Provides support for WAV, FLAC, OGG, MP3, and M4A/AAC formats. |
| [Rodio](https://github.com/RustAudio/rodio) | [RustAudio](https://github.com/RustAudio) | High-level audio playback library for the Tauri desktop app's audio output. |

All other code — the spectral averaging DSP pipeline, polyphonic sampler engine, ADSR envelopes, biquad filter processing, filter envelope routing, BPM filename parsing, waveform rendering, virtual keyboard, MIDI integration, drag-and-drop handling, and both the Tauri desktop app and VST3 plugin shells — was developed from scratch in Rust and JavaScript.
