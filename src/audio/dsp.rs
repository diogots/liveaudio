//! Hard-real-time L/R split DSP primitives for LiveAudio.
//!
//! Guarantees:
//! - ZERO heap allocations, ZERO locks, ZERO syscalls during audio processing.
//! - Strict L/R channel isolation (RN-01 / RNF-05): L (Click) and R (VS) never cross-mix.
//! - Click-free half-cosine fades for Play, Stop, Mute, and Panic Stop (RN-03).
//! - PA safety limiter at -1.0 dBFS applied exclusively to R (VS) (RF-18).

use crate::audio::{TestToneChannel, TransportState};
use std::f32::consts::{PI, TAU};

/// -1.0 dBFS linear ceiling (10^(-1/20)) for the R (VS) PA safety limiter.
pub const VS_LIMITER_CEILING: f32 = 0.891_250_9;
/// -0.5 dBFS linear threshold for UI clip LED warning.
pub const CLIP_WARNING_THRESHOLD: f32 = 0.944_060_9;
/// Soundcheck test tone amplitude (-12 dBFS).
const TEST_TONE_AMPLITUDE: f32 = 0.251_188_64;
const TEST_TONE_FREQ_HZ: f32 = 1000.0;

/// Flush subnormal floats to zero to avoid x86 denormal CPU stalls.
#[inline(always)]
fn flush_denormal(x: f32) -> f32 {
    if x.abs() < 1.0e-20 {
        0.0
    } else {
        x
    }
}

/// One-pole exponential smoother to prevent zipper noise on gain/mute transitions.
#[derive(Debug, Clone)]
pub struct OnePoleSmoother {
    current: f32,
    target: f32,
    coeff: f32,
}

impl OnePoleSmoother {
    pub fn new(initial: f32, time_ms: f32, sample_rate: f32) -> Self {
        let tau_samples = (time_ms * 0.001 * sample_rate).max(1.0);
        let coeff = 1.0 - (-1.0 / tau_samples).exp();
        Self {
            current: initial,
            target: initial,
            coeff,
        }
    }

    #[inline]
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        self.current = flush_denormal(self.current + self.coeff * (self.target - self.current));
        self.current
    }

    #[inline]
    pub fn current(&self) -> f32 {
        self.current
    }
}

/// Half-cosine ramp generator for click-free transport start/stop/panic transitions.
#[derive(Debug, Clone)]
pub struct CosineRamp {
    start_val: f32,
    end_val: f32,
    current_val: f32,
    step: u32,
    total_steps: u32,
    active: bool,
}

impl CosineRamp {
    pub fn new(initial: f32) -> Self {
        Self {
            start_val: initial,
            end_val: initial,
            current_val: initial,
            step: 0,
            total_steps: 0,
            active: false,
        }
    }

    pub fn start_ramp(&mut self, target: f32, duration_ms: f32, sample_rate: f32) {
        self.start_val = self.current_val;
        self.end_val = target;
        self.step = 0;
        self.total_steps = ((duration_ms * 0.001 * sample_rate).round() as u32).max(1);
        self.active = true;
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        if !self.active {
            return self.current_val;
        }
        self.step += 1;
        if self.step >= self.total_steps {
            self.current_val = self.end_val;
            self.active = false;
            return self.current_val;
        }
        let t = self.step as f32 / self.total_steps as f32;
        let eased = 0.5 * (1.0 - (PI * t).cos());
        self.current_val = self.start_val + (self.end_val - self.start_val) * eased;
        self.current_val
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active
    }
}

/// Zero-latency fast-attack / smooth-release PA safety limiter for the R (VS) channel (RF-18).
/// Never touches the L (Click) bus.
#[derive(Debug, Clone)]
pub struct ChannelSafetyLimiter {
    ceiling: f32,
    gain: f32,
    release_coeff: f32,
}

impl ChannelSafetyLimiter {
    pub fn new(ceiling: f32, release_ms: f32, sample_rate: f32) -> Self {
        let release_samples = (release_ms * 0.001 * sample_rate).max(1.0);
        let release_coeff = 1.0 - (-1.0 / release_samples).exp();
        Self {
            ceiling,
            gain: 1.0,
            release_coeff,
        }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let abs_x = x.abs();
        let desired_gain = if abs_x > self.ceiling {
            self.ceiling / abs_x
        } else {
            1.0
        };

        if desired_gain < self.gain {
            // Instantaneous attack guarantees ceiling is never breached.
            self.gain = desired_gain;
        } else {
            // Smooth exponential recovery avoids pumping artifacts.
            self.gain = flush_denormal(self.gain + self.release_coeff * (desired_gain - self.gain));
        }

        (x * self.gain).clamp(-self.ceiling, self.ceiling)
    }

    pub fn reset(&mut self) {
        self.gain = 1.0;
    }
}

/// Isolated 1 kHz soundcheck test-tone oscillator (RF-13).
#[derive(Debug, Clone)]
pub struct TestToneOsc {
    phase: f32,
    phase_inc: f32,
    channel: TestToneChannel,
    env: OnePoleSmoother,
}

impl TestToneOsc {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            phase: 0.0,
            phase_inc: TAU * TEST_TONE_FREQ_HZ / sample_rate.max(1.0),
            channel: TestToneChannel::Off,
            env: OnePoleSmoother::new(0.0, 8.0, sample_rate),
        }
    }

    pub fn set_channel(&mut self, channel: TestToneChannel) {
        if channel == TestToneChannel::Off {
            self.env.set_target(0.0);
        } else {
            self.channel = channel;
            self.env.set_target(TEST_TONE_AMPLITUDE);
        }
    }

    /// Generate strictly isolated stereo test sample: (L, 0.0) or (0.0, R).
    #[inline]
    pub fn next_frame(&mut self) -> (f32, f32) {
        let amp = self.env.next();
        if amp <= 1.0e-6 {
            if self.env.current() == 0.0 {
                self.channel = TestToneChannel::Off;
            }
            return (0.0, 0.0);
        }
        let s = self.phase.sin() * amp;
        self.phase += self.phase_inc;
        if self.phase >= TAU {
            self.phase -= TAU;
        }
        match self.channel {
            TestToneChannel::LeftClick => (s, 0.0),
            TestToneChannel::RightVs => (0.0, s),
            TestToneChannel::Off => (0.0, 0.0),
        }
    }
}

/// Core real-time L/R split mixer processor (zero allocations).
pub struct SplitLrProcessor {
    sample_rate: f32,
    transport_state: TransportState,
    transport_ramp: CosineRamp,
    gain_l_target: f32,
    gain_r_target: f32,
    track_trim_l: f32,
    track_trim_r: f32,
    mute_l: bool,
    mute_r: bool,
    gain_l_smooth: OnePoleSmoother,
    gain_r_smooth: OnePoleSmoother,
    limiter_r: ChannelSafetyLimiter,
    test_tone: TestToneOsc,
    rewind_after_fade: bool,
}

impl SplitLrProcessor {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000) as f32;
        Self {
            sample_rate: sr,
            transport_state: TransportState::Stopped,
            transport_ramp: CosineRamp::new(0.0),
            gain_l_target: 1.0,
            gain_r_target: 1.0,
            track_trim_l: 1.0,
            track_trim_r: 1.0,
            mute_l: false,
            mute_r: false,
            gain_l_smooth: OnePoleSmoother::new(1.0, 10.0, sr),
            gain_r_smooth: OnePoleSmoother::new(1.0, 10.0, sr),
            limiter_r: ChannelSafetyLimiter::new(VS_LIMITER_CEILING, 60.0, sr),
            test_tone: TestToneOsc::new(sr),
            rewind_after_fade: false,
        }
    }

    pub fn transport_state(&self) -> TransportState {
        self.transport_state
    }

    pub fn start_play(&mut self) {
        // Safety (RF-13): silence any active test tone immediately before show audio starts.
        self.test_tone.set_channel(TestToneChannel::Off);
        self.rewind_after_fade = false;
        self.transport_state = TransportState::Playing;
        self.transport_ramp.start_ramp(1.0, 10.0, self.sample_rate);
    }

    /// Apply a short 6 ms cosine fade-in from silence after a live seek to avoid pops.
    pub fn trigger_seek_micro_fade(&mut self) {
        if self.transport_state == TransportState::Playing {
            self.transport_ramp = CosineRamp::new(0.0);
            self.transport_ramp.start_ramp(1.0, 6.0, self.sample_rate);
        }
    }

    pub fn trigger_stop(&mut self) {
        if self.transport_state == TransportState::Stopped {
            return;
        }
        self.rewind_after_fade = true;
        self.transport_state = TransportState::FadingOut;
        self.transport_ramp.start_ramp(0.0, 15.0, self.sample_rate);
    }

    pub fn trigger_panic_stop(&mut self) {
        self.test_tone.set_channel(TestToneChannel::Off);
        if self.transport_state == TransportState::Stopped {
            return;
        }
        self.rewind_after_fade = true;
        self.transport_state = TransportState::FadingOut;
        self.transport_ramp.start_ramp(0.0, 350.0, self.sample_rate);
    }

    pub fn set_gain_l(&mut self, gain: f32) {
        self.gain_l_target = gain.clamp(0.0, 2.0);
        self.refresh_gain_targets();
    }

    pub fn set_gain_r(&mut self, gain: f32) {
        self.gain_r_target = gain.clamp(0.0, 2.0);
        self.refresh_gain_targets();
    }

    pub fn set_track_trim_l(&mut self, trim: f32) {
        self.track_trim_l = trim.clamp(0.0, 2.0);
        self.refresh_gain_targets();
    }

    pub fn set_track_trim_r(&mut self, trim: f32) {
        self.track_trim_r = trim.clamp(0.0, 2.0);
        self.refresh_gain_targets();
    }

    pub fn set_mute_l(&mut self, muted: bool) {
        self.mute_l = muted;
        self.refresh_gain_targets();
    }

    pub fn set_mute_r(&mut self, muted: bool) {
        self.mute_r = muted;
        self.refresh_gain_targets();
    }

    pub fn set_test_tone(&mut self, channel: TestToneChannel) {
        // RF-13: test tone is only permitted when transport is Stopped.
        if self.transport_state != TransportState::Stopped && channel != TestToneChannel::Off {
            self.test_tone.set_channel(TestToneChannel::Off);
        } else {
            self.test_tone.set_channel(channel);
        }
    }

    fn refresh_gain_targets(&mut self) {
        let gl = if self.mute_l {
            0.0
        } else {
            self.gain_l_target * self.track_trim_l
        };
        let gr = if self.mute_r {
            0.0
        } else {
            self.gain_r_target * self.track_trim_r
        };
        self.gain_l_smooth.set_target(gl);
        self.gain_r_smooth.set_target(gr);
    }

    /// Process a single stereo sample pair strictly preserving L/R isolation.
    /// Returns `(out_l, out_r, fade_out_just_completed)`.
    #[inline]
    pub fn process_frame(&mut self, in_l: f32, in_r: f32) -> (f32, f32, bool) {
        let mut fade_completed = false;
        let gl = self.gain_l_smooth.next();
        let gr = self.gain_r_smooth.next();

        if self.transport_state == TransportState::Stopped {
            let (tl, tr) = self.test_tone.next_frame();
            // Even in soundcheck test mode, respect channel isolation and R safety limiter.
            let out_l = flush_denormal(tl * gl).clamp(-1.0, 1.0);
            let out_r = self.limiter_r.process(flush_denormal(tr * gr));
            return (out_l, out_r, false);
        }

        let env = self.transport_ramp.next();
        if self.transport_state == TransportState::FadingOut && !self.transport_ramp.is_active() {
            self.transport_state = TransportState::Stopped;
            self.limiter_r.reset();
            fade_completed = self.rewind_after_fade;
            self.rewind_after_fade = false;
        }

        // Strict L/R isolation (RN-01):
        // L (Click/Guide) is NEVER mixed with R and NEVER compressed by the VS PA limiter.
        let out_l = flush_denormal(in_l * gl * env).clamp(-1.0, 1.0);
        // R (VS Mono) goes through the PA safety limiter at -1.0 dBFS (RF-18).
        let out_r = self.limiter_r.process(flush_denormal(in_r * gr * env));

        (out_l, out_r, fade_completed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strict_lr_isolation() {
        let sr = 48_000u32;
        let mut proc = SplitLrProcessor::new(sr);
        proc.start_play();

        // Feed 1 kHz sine ONLY on L (Click); R must remain identically 0.0.
        let mut max_r = 0.0f32;
        let mut max_l = 0.0f32;
        for i in 0..4800 {
            let s = (TAU * 1000.0 * i as f32 / sr as f32).sin() * 0.8;
            let (ol, or, _) = proc.process_frame(s, 0.0);
            max_l = max_l.max(ol.abs());
            max_r = max_r.max(or.abs());
        }
        assert!(max_l > 0.75, "L signal should pass cleanly");
        assert_eq!(max_r, 0.0, "R channel must have zero crosstalk from L");

        // Feed 1 kHz sine ONLY on R (VS); L must remain identically 0.0.
        let mut max_l2 = 0.0f32;
        let mut max_r2 = 0.0f32;
        for i in 0..4800 {
            let s = (TAU * 1000.0 * i as f32 / sr as f32).sin() * 0.8;
            let (ol, or, _) = proc.process_frame(0.0, s);
            max_l2 = max_l2.max(ol.abs());
            max_r2 = max_r2.max(or.abs());
        }
        assert_eq!(max_l2, 0.0, "L channel must have zero crosstalk from R");
        assert!(max_r2 > 0.75, "R signal should pass cleanly");

        // Verify per-cue L trim scales only L while keeping R identically 0.0.
        proc.set_track_trim_l(0.5);
        for _ in 0..4800 {
            let _ = proc.process_frame(0.0, 0.0);
        }
        let mut trimmed_l = 0.0f32;
        let mut trimmed_r = 0.0f32;
        for i in 0..4800 {
            let s = (TAU * 1000.0 * i as f32 / sr as f32).sin() * 0.8;
            let (ol, or, _) = proc.process_frame(s, 0.0);
            trimmed_l = trimmed_l.max(ol.abs());
            trimmed_r = trimmed_r.max(or.abs());
        }
        assert!(
            (trimmed_l - 0.4).abs() < 0.03,
            "Expected L trimmed to ~0.4, got {trimmed_l}"
        );
        assert_eq!(trimmed_r, 0.0, "R channel must remain strictly 0.0 under L trim");
    }

    #[test]
    fn test_click_free_play_stop_and_panic_ramps() {
        let sr = 48_000u32;
        let mut proc = SplitLrProcessor::new(sr);
        proc.start_play();

        // Constant DC input reveals any step discontinuity immediately.
        let mut prev_l = 0.0f32;
        let mut max_delta = 0.0f32;
        for _ in 0..1000 {
            let (ol, _, _) = proc.process_frame(0.8, 0.8);
            max_delta = max_delta.max((ol - prev_l).abs());
            prev_l = ol;
        }
        assert!(
            max_delta < 0.01,
            "Play fade-in had abrupt jump: max_delta={max_delta}"
        );

        // Trigger Panic Stop (350 ms cosine fade-out).
        proc.trigger_panic_stop();
        let mut panic_max_delta = 0.0f32;
        let mut completed = false;
        for _ in 0..20_000 {
            let (ol, _, done) = proc.process_frame(0.8, 0.8);
            panic_max_delta = panic_max_delta.max((ol - prev_l).abs());
            prev_l = ol;
            if done {
                completed = true;
                break;
            }
        }
        assert!(completed, "Panic Stop must complete cleanly within 350 ms");
        assert!(
            panic_max_delta < 0.005,
            "Panic fade-out must be click-free: max_delta={panic_max_delta}"
        );
        assert_eq!(proc.transport_state(), TransportState::Stopped);
        assert!(prev_l.abs() < 1e-6, "Output must end at exact silence");
    }

    #[test]
    fn test_limiter_only_affects_right_vs() {
        let sr = 48_000u32;
        let mut proc = SplitLrProcessor::new(sr);
        proc.set_gain_l(1.0);
        proc.set_gain_r(2.0); // Push R to +6 dB over full scale
        proc.start_play();

        let mut peak_l = 0.0f32;
        let mut peak_r = 0.0f32;
        for _ in 0..4800 {
            let (ol, or, _) = proc.process_frame(0.95, 0.95);
            peak_l = peak_l.max(ol.abs());
            peak_r = peak_r.max(or.abs());
        }

        // L (Click) is NOT limited to -1.0 dBFS (remains ~0.95).
        assert!(peak_l > 0.94, "Click (L) should not be compressed by VS limiter");
        // R (VS) MUST stay <= -1.0 dBFS ceiling.
        assert!(
            peak_r <= VS_LIMITER_CEILING + 1e-5,
            "VS (R) exceeded -1.0 dBFS limiter ceiling: {peak_r}"
        );
    }

    #[test]
    fn test_soundcheck_tones_isolated_and_blocked_when_playing() {
        let sr = 48_000u32;
        let mut proc = SplitLrProcessor::new(sr);

        // Test Left (Click) while Stopped.
        proc.set_test_tone(TestToneChannel::LeftClick);
        let mut max_l = 0.0f32;
        let mut max_r = 0.0f32;
        for _ in 0..2400 {
            let (ol, or, _) = proc.process_frame(0.0, 0.0);
            max_l = max_l.max(ol.abs());
            max_r = max_r.max(or.abs());
        }
        assert!(max_l > 0.2, "Left test tone must emit on L");
        assert_eq!(max_r, 0.0, "Left test tone must never emit on R");

        // Test Right (VS) while Stopped.
        proc.set_test_tone(TestToneChannel::Off);
        for _ in 0..4800 {
            let _ = proc.process_frame(0.0, 0.0);
        }
        proc.set_test_tone(TestToneChannel::RightVs);
        max_l = 0.0;
        max_r = 0.0;
        for _ in 0..2400 {
            let (ol, or, _) = proc.process_frame(0.0, 0.0);
            max_l = max_l.max(ol.abs());
            max_r = max_r.max(or.abs());
        }
        assert_eq!(max_l, 0.0, "Right test tone must never emit on L");
        assert!(max_r > 0.2, "Right test tone must emit on R");

        // Starting Play must automatically disable test tone (RF-13).
        proc.start_play();
        for _ in 0..4800 {
            let _ = proc.process_frame(0.0, 0.0);
        }
        proc.set_test_tone(TestToneChannel::LeftClick);
        let (ol, or, _) = proc.process_frame(0.0, 0.0);
        assert_eq!(ol, 0.0);
        assert_eq!(or, 0.0);
    }

    #[test]
    fn test_soak_rt_budget_and_numerical_stability() {
        use std::time::Instant;

        let sr = 48_000usize;
        let block_size = 256usize;
        // Full 30-minute soak (86.4M frames) in --release; 1-minute fast check in debug builds.
        let soak_seconds = if cfg!(debug_assertions) { 60 } else { 30 * 60 };
        let total_blocks = (sr * soak_seconds) / block_size;
        let block_budget_us = (block_size as f64 / sr as f64) * 1_000_000.0; // 5333.3 us

        let mut proc = SplitLrProcessor::new(sr as u32);
        proc.start_play();

        let mut phase_l = 0.0f32;
        let mut phase_r = 0.0f32;
        let inc_l = TAU * 1000.0 / sr as f32;
        let inc_r = TAU * 440.0 / sr as f32;

        let start = Instant::now();
        let mut max_r = 0.0f32;

        for blk in 0..total_blocks {
            // Periodically exercise live gain changes, seeks, mutes, and restarts.
            match blk % 4096 {
                1000 => proc.set_gain_r(1.5), // Push R into PA safety limiter
                1500 => proc.trigger_seek_micro_fade(),
                2000 => proc.set_mute_l(true),
                2100 => proc.set_mute_l(false),
                2500 => proc.set_gain_r(1.0),
                _ => {}
            }

            for _ in 0..block_size {
                let in_l = phase_l.sin() * 0.9;
                let in_r = phase_r.sin() * 0.95;
                phase_l += inc_l;
                if phase_l >= TAU {
                    phase_l -= TAU;
                }
                phase_r += inc_r;
                if phase_r >= TAU {
                    phase_r -= TAU;
                }

                let (ol, or, _) = proc.process_frame(in_l, in_r);
                assert!(ol.is_finite() && or.is_finite(), "Non-finite output in soak test");
                max_r = max_r.max(or.abs());
            }
        }

        let elapsed_us = start.elapsed().as_secs_f64() * 1_000_000.0;
        let avg_block_us = elapsed_us / total_blocks as f64;
        let avg_load_pct = (avg_block_us / block_budget_us) * 100.0;

        assert!(
            max_r <= VS_LIMITER_CEILING + 1e-5,
            "VS (R) exceeded -1.0 dBFS ceiling during soak: {max_r}"
        );
        // Verify Release DSP stays way below 30% of the 5.33 ms hardware period (typically < 1%).
        if !cfg!(debug_assertions) {
            assert!(
                avg_load_pct < 10.0,
                "Release DSP soak CPU load too high: {avg_load_pct:.2}% ({avg_block_us:.1} us/block)"
            );
        }
    }
}
