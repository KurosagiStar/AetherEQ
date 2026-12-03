# AetherEQ

**Zero-service Windows Audio Processing Object (APO) & Studio GUI written 100% in Rust.**

A lightweight, native replacement for **Equalizer APO + Peace** (Headphones / IEMs / Speakers) and **SteelSeries Sonar** (Microphone AI Noise Suppression + Dynamics), running directly inside Windows' native `audiodg.exe` engine with **zero background services, zero virtual audio cables, and zero bloat**.

---

## Features

### Output Studio (Headphones / IEMs / Speakers)
- **Peace-style Vertical Parametric EQ:** 16 bands by default (expandable up to 32 bands), `f64` biquad precision (`Peaking`, `Low Shelf`, `High Shelf`, `Low Pass`, `High Pass`).
- **Real-Time Audio Updates:** Instant slider adjustments (`<50 ms`), scroll-wheel fine stepping, `Shift` precision drag, and per-band bypass toggles.
- **AutoEQ & Peace Preset Support:** Import `.txt` (AutoEQ / Equalizer APO), `.peace` (Peace presets), or `.json`, and export standard AutoEQ `.txt`.
- **Interactive Response Graph (`Ctrl+G`):** Real-time magnitude curve with frequency/dB crosshair readout and band markers.
- **Preamp, L/R Balance & Soft Brickwall Limiter (`-0.3 dBFS`):** Prevents digital clipping automatically.

### Microphone Studio (Sonar-grade Voice Chain)
- **CPU AI Noise Suppression (`RNNoise`):** Phase-aligned real-time neural denoising (`10 ms` frame, `<0.3%` CPU) + optional **Ultra (2x)** dual-pass mode.
- **Neural AI Voice Gate (`VAD`):** Uses neural speech probability + `180 ms` grace hold to block keyboard clicks and mute inter-syllable noise without clipping word endings.
- **Dynamics Chain:** Sub-sonic High-Pass (`80 Hz`) -> AI Denoiser -> AI VAD -> dB Noise Gate -> 16-band Voice EQ -> Vocal Compressor -> Brickwall Limiter.
- **Lock-Free Live Mic Monitor:** Zero-stutter resampled loopback monitor (`Escuchar Mic`) to tune your voice live; shuts off completely when closed.

### Zero Background Services & Portable Data
- **Native Windows COM APO (`new_apo.dll`):** Loaded directly by `audiodg.exe` via pure-Rust COM Aggregation (`IAudioProcessingObject`, `IAudioProcessingObjectRT`, `IAudioSystemEffects`). Close `AetherEQ.exe` and your EQ + AI Mic stay active with **0 background processes**.
- **100% Portable:** Stores your configuration and presets right next to the executable in `data\` (`data\config.json`, `data\presets\`, `data\mic_presets\`).

---

## Quick Install (Release)

1. Download the latest release zip (`AetherEQ-v0.1.0-win64.zip`) and extract `AetherEQ.exe` and `new_apo.dll` into the same folder.
2. Run **`AetherEQ.exe` as Administrator** (required once to register the COM APO in Windows).
3. Open the **Dispositivos / APO** tab:
   - Click **Registrar / Actualizar DLL COM**.
   - Click **Instalar APO** on your Headphones/Speakers and Microphone (Windows Audio restarts automatically).
4. Customize your Output EQ and Microphone chain in real time — then close `AetherEQ.exe` whenever you want!

> **Note:** Major Windows Updates or audio driver updates reset endpoint `FxProperties`. Simply open `AetherEQ.exe` as Admin -> **Dispositivos** -> **Instalar APO** to re-attach in 2 seconds (all your presets and settings remain intact).

---

## Building from Source

Requirements: Rust `1.80+` on Windows (`x86_64-pc-windows-msvc` or `x86_64-pc-windows-gnu`).

```powershell
cargo build --workspace --release
```

Outputs in `target\release\`:
- `AetherEQ.exe` (~4.5 MB, Fluent Glass GUI with embedded icon)
- `new_apo.dll` (~1.5 MB, native Windows COM APO)

### Workspace Layout
- `crates/shared` — Portable config, preset manager, AutoEQ `.txt` & `.peace` parser/exporter.
- `crates/dsp` — Zero-allocation real-time `f64` biquad EQ, RNNoise + VAD, Noise Gate, Compressor, Soft Limiter.
- `crates/apo` — Pure-Rust Windows COM APO (`cdylib`) with full `punkOuter` COM Aggregation.
- `crates/installer` — MMDevice enumerator, Peak Meter reader, `SeTakeOwnershipPrivilege` ACL manager & `FxProperties` installer.
- `crates/gui` — Fluent Glass `eframe`/`egui` desktop studio + lock-free `cpal` mic loopback monitor.

---

## License

MIT
