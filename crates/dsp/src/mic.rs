use crate::biquad::Biquad;
use crate::dynamics::{soft_limit, Compressor, NoiseGate};
use nnnoiseless::DenoiseState;
use shared::{EqBand, FilterType, MicConfig, MAX_MIC_EQ_BANDS};

const RNNOISE_FRAME: usize = DenoiseState::FRAME_SIZE; // 480 samples @ 48 kHz (10 ms)

/// Real-time Microphone (Sonar-style) processor:
/// High-Pass -> RNNoise (1x or 2x Ultra, phase-aligned) -> AI VAD Gate -> dB Noise Gate -> Voice EQ -> Compressor -> Limiter.
pub struct MicProcessor {
    sample_rate: f64,
    enabled: bool,
    ai_enabled: bool,
    ai_strength: f32,
    ai_dual_pass: bool,
    vad_gate_enabled: bool,
    vad_threshold: f32,
    gate_enabled: bool,
    comp_enabled: bool,
    limiter_enabled: bool,

    high_pass: Biquad,
    eq_bands: [Biquad; MAX_MIC_EQ_BANDS],
    eq_count: usize,
    gate: NoiseGate,
    comp: Compressor,

    // RNNoise states + phase-aligned buffers (zero allocations during audio callback)
    denoiser: Box<DenoiseState<'static>>,
    denoiser_pass2: Box<DenoiseState<'static>>,
    in_buf: [f32; RNNOISE_FRAME],
    mid_buf: [f32; RNNOISE_FRAME],
    out_buf: [f32; RNNOISE_FRAME],
    dry_buf: [f32; RNNOISE_FRAME],
    buf_pos: usize,

    // Neural VAD state (`werman` grace hold + smooth gain)
    last_vad: f32,
    vad_hold_samples: usize,
    vad_grace_samples: usize,
    vad_gain: f32,
    vad_attack_coeff: f32,
    vad_release_coeff: f32,
}

impl MicProcessor {
    pub fn new(sample_rate: f64) -> Self {
        let sr = sample_rate.max(8000.0);
        let sr_f = sr as f32;
        Self {
            sample_rate: sr,
            enabled: true,
            ai_enabled: true,
            ai_strength: 1.0,
            ai_dual_pass: false,
            vad_gate_enabled: true,
            vad_threshold: 0.45,
            gate_enabled: true,
            comp_enabled: true,
            limiter_enabled: true,
            high_pass: Biquad::identity(),
            eq_bands: [Biquad::identity(); MAX_MIC_EQ_BANDS],
            eq_count: 0,
            gate: NoiseGate::new(sr_f),
            comp: Compressor::new(sr_f),
            denoiser: DenoiseState::new(),
            denoiser_pass2: DenoiseState::new(),
            in_buf: [0.0; RNNOISE_FRAME],
            mid_buf: [0.0; RNNOISE_FRAME],
            out_buf: [0.0; RNNOISE_FRAME],
            dry_buf: [0.0; RNNOISE_FRAME],
            buf_pos: 0,
            last_vad: 1.0,
            vad_hold_samples: 0,
            vad_grace_samples: (0.180 * sr_f) as usize,
            vad_gain: 1.0,
            vad_attack_coeff: (-1.0 / (0.003 * sr_f)).exp(),
            vad_release_coeff: (-1.0 / (0.035 * sr_f)).exp(),
        }
    }

    pub fn update_config(&mut self, cfg: &MicConfig) {
        self.enabled = cfg.enabled;
        self.ai_enabled = cfg.ai_noise_suppression;
        self.ai_strength = cfg.ai_strength.clamp(0.0, 1.0);
        self.ai_dual_pass = cfg.ai_dual_pass;
        self.vad_gate_enabled = cfg.vad_gate_enabled;
        self.vad_threshold = cfg.vad_threshold.clamp(0.05, 0.95);
        self.gate_enabled = cfg.gate_enabled;
        self.comp_enabled = cfg.compressor_enabled;
        self.limiter_enabled = cfg.limiter_enabled;

        let hp_band = EqBand {
            enabled: cfg.high_pass_enabled,
            filter_type: FilterType::HighPass,
            freq_hz: cfg.high_pass_hz,
            gain_db: 0.0,
            q: 0.707,
        };
        self.high_pass.update_from_band(&hp_band, self.sample_rate);

        self.eq_count = cfg.bands.len().min(MAX_MIC_EQ_BANDS);
        for (i, b) in cfg.bands.iter().take(MAX_MIC_EQ_BANDS).enumerate() {
            self.eq_bands[i].update_from_band(b, self.sample_rate);
        }

        self.gate
            .configure(cfg.gate_threshold_db, cfg.gate_attack_ms, cfg.gate_release_ms);
        self.comp
            .configure(cfg.comp_threshold_db, cfg.comp_ratio, cfg.comp_makeup_db);
    }

    /// Processes interleaved float32 capture audio in-place (zero allocations).
    pub fn process_interleaved(&mut self, samples: &mut [f32], channels: usize) {
        if !self.enabled || channels == 0 {
            return;
        }

        for frame in samples.chunks_exact_mut(channels) {
            let mut s = frame[0];

            // 1. Sub-sonic / rumble High-Pass
            s = self.high_pass.process(s);

            // 2. AI Noise Suppression (RNNoise 1x or 2x Ultra, phase-aligned Dry/Wet)
            if self.ai_enabled {
                let wet = self.out_buf[self.buf_pos] / 32768.0;
                let aligned_dry = self.dry_buf[self.buf_pos];
                self.dry_buf[self.buf_pos] = s;
                self.in_buf[self.buf_pos] = s * 32768.0;
                self.buf_pos += 1;

                if self.buf_pos >= RNNOISE_FRAME {
                    self.buf_pos = 0;
                    if self.ai_dual_pass {
                        let vad1 = self.denoiser.process_frame(&mut self.mid_buf, &self.in_buf);
                        let _ = self.denoiser_pass2.process_frame(&mut self.out_buf, &self.mid_buf);
                        self.last_vad = vad1;
                    } else {
                        self.last_vad = self.denoiser.process_frame(&mut self.out_buf, &self.in_buf);
                    }
                    if self.last_vad >= self.vad_threshold {
                        self.vad_hold_samples = self.vad_grace_samples;
                    }
                }
                s = aligned_dry * (1.0 - self.ai_strength) + wet * self.ai_strength;

                // 2b. Neural AI Voice Gate (`werman`-style VAD + 180 ms grace hold)
                if self.vad_gate_enabled {
                    let target = if self.last_vad >= self.vad_threshold || self.vad_hold_samples > 0
                    {
                        if self.vad_hold_samples > 0 {
                            self.vad_hold_samples -= 1;
                        }
                        1.0
                    } else {
                        0.0
                    };
                    let coeff = if target > self.vad_gain {
                        self.vad_attack_coeff
                    } else {
                        self.vad_release_coeff
                    };
                    self.vad_gain = coeff * self.vad_gain + (1.0 - coeff) * target;
                    s *= self.vad_gain;
                }
            }

            // 3. dB Noise Gate
            if self.gate_enabled {
                s = self.gate.process(s);
            }

            // 4. Voice EQ
            for i in 0..self.eq_count {
                s = self.eq_bands[i].process(s);
            }

            // 5. Compressor
            if self.comp_enabled {
                s = self.comp.process(s);
            }

            // 6. Brickwall Limiter
            if self.limiter_enabled {
                s = soft_limit(s);
            }

            for ch in frame.iter_mut() {
                *ch = s;
            }
        }
    }
}
