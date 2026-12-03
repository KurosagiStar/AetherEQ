//! Clean, lock-free in-GUI microphone loopback monitor ("Escuchar Mic").
//! Uses an atomic SPSC ring buffer + linear resampling so differing sample rates
//! (e.g. 48 kHz mic -> 96/192 kHz DAC) never stutter or click.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

const RING_CAP: usize = 16384; // power of 2
const RING_MASK: usize = RING_CAP - 1;

struct LockFreeRing {
    buf: UnsafeCell<[f32; RING_CAP]>,
    write: AtomicUsize,
    read: AtomicUsize,
    primed: AtomicBool,
}

// SAFETY: Single producer (input audio thread) writes `write`, single consumer (output audio thread) writes `read`.
unsafe impl Sync for LockFreeRing {}

impl LockFreeRing {
    fn new() -> Self {
        Self {
            buf: UnsafeCell::new([0.0; RING_CAP]),
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            primed: AtomicBool::new(false),
        }
    }

    #[inline]
    fn available(&self) -> usize {
        self.write
            .load(Ordering::Acquire)
            .wrapping_sub(self.read.load(Ordering::Acquire))
    }

    #[inline]
    fn push(&self, sample: f32) {
        let w = self.write.load(Ordering::Relaxed);
        let r = self.read.load(Ordering::Acquire);
        if w.wrapping_sub(r) >= RING_CAP - 1 {
            return; // drop only on extreme overflow
        }
        unsafe {
            (*self.buf.get())[w & RING_MASK] = sample;
        }
        self.write.store(w.wrapping_add(1), Ordering::Release);
    }

    #[inline]
    fn pop(&self) -> Option<f32> {
        let r = self.read.load(Ordering::Relaxed);
        let w = self.write.load(Ordering::Acquire);
        if r == w {
            return None;
        }
        let s = unsafe { (*self.buf.get())[r & RING_MASK] };
        self.read.store(r.wrapping_add(1), Ordering::Release);
        Some(s)
    }
}

pub fn list_input_device_names() -> Vec<String> {
    let host = cpal::default_host();
    let mut names = Vec::new();
    if let Ok(devs) = host.input_devices() {
        for d in devs {
            if let Ok(name) = d.name() {
                names.push(name);
            }
        }
    }
    names
}

pub struct MicMonitor {
    _in_stream: cpal::Stream,
    _out_stream: cpal::Stream,
}

impl MicMonitor {
    pub fn start(preferred_mic: Option<&str>) -> Result<Self, String> {
        let host = cpal::default_host();
        let in_dev = if let Some(target) = preferred_mic.filter(|s| !s.is_empty()) {
            host.input_devices()
                .ok()
                .and_then(|mut it| it.find(|d| d.name().ok().as_deref() == Some(target)))
                .or_else(|| host.default_input_device())
        } else {
            host.default_input_device()
        }
        .ok_or_else(|| "No hay micrófono disponible.".to_string())?;

        let out_dev = host
            .default_output_device()
            .ok_or_else(|| "No hay dispositivo de salida predeterminado.".to_string())?;

        let in_cfg = in_dev
            .default_input_config()
            .map_err(|e| format!("Error config mic: {e}"))?;
        let out_cfg = out_dev
            .default_output_config()
            .map_err(|e| format!("Error config salida: {e}"))?;

        let in_ch = in_cfg.channels() as usize;
        let out_ch = out_cfg.channels() as usize;
        let in_sr = in_cfg.sample_rate().0 as f64;
        let out_sr = out_cfg.sample_rate().0 as f64;
        let ratio = (in_sr / out_sr).clamp(0.1, 8.0);
        let prime_samples = ((in_sr * 0.020) as usize).clamp(256, 4096); // ~20 ms jitter buffer

        let ring = Arc::new(LockFreeRing::new());
        let ring_in = Arc::clone(&ring);
        let ring_out = Arc::clone(&ring);

        let in_stream = in_dev
            .build_input_stream(
                &in_cfg.into(),
                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    for frame in data.chunks(in_ch.max(1)) {
                        ring_in.push(frame[0]);
                    }
                },
                |_| {},
                None,
            )
            .map_err(|e| format!("Error abriendo mic: {e}"))?;

        let mut phase = 0.0_f64;
        let mut s0 = 0.0_f32;
        let mut s1 = 0.0_f32;

        let out_stream = out_dev
            .build_output_stream(
                &out_cfg.into(),
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    if !ring_out.primed.load(Ordering::Relaxed) {
                        if ring_out.available() < prime_samples {
                            data.fill(0.0);
                            return;
                        }
                        ring_out.primed.store(true, Ordering::Relaxed);
                        s0 = ring_out.pop().unwrap_or(0.0);
                        s1 = ring_out.pop().unwrap_or(s0);
                    }

                    // Keep drift bounded if clocks diverge slightly
                    let max_lag = prime_samples * 4;
                    while ring_out.available() > max_lag {
                        let _ = ring_out.pop();
                    }

                    for frame in data.chunks_mut(out_ch.max(1)) {
                        let sample = s0 + (s1 - s0) * (phase as f32);
                        for ch in frame.iter_mut() {
                            *ch = sample;
                        }
                        phase += ratio;
                        while phase >= 1.0 {
                            phase -= 1.0;
                            s0 = s1;
                            if let Some(next) = ring_out.pop() {
                                s1 = next;
                            }
                        }
                    }
                },
                |_| {},
                None,
            )
            .map_err(|e| format!("Error abriendo salida: {e}"))?;

        in_stream
            .play()
            .map_err(|e| format!("Error iniciando mic: {e}"))?;
        out_stream
            .play()
            .map_err(|e| format!("Error iniciando salida: {e}"))?;

        Ok(Self {
            _in_stream: in_stream,
            _out_stream: out_stream,
        })
    }
}
