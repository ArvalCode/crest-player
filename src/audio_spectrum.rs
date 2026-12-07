use std::io::{self, Read, Write};
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

pub const SPECTRUM_BANDS: usize = 48;
const SAMPLE_RATE: f32 = 44_100.0;
const WINDOW_SAMPLES: usize = 2_048;
const CHANNELS: usize = 2;
const BYTES_PER_SAMPLE: usize = 2;
const PCM_BUFFER_BYTES: usize = WINDOW_SAMPLES * CHANNELS * BYTES_PER_SAMPLE;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpectrumFrame {
    pub bands: [u8; SPECTRUM_BANDS],
    pub peaks: [u8; SPECTRUM_BANDS],
}

impl Default for SpectrumFrame {
    fn default() -> Self {
        Self {
            bands: [0; SPECTRUM_BANDS],
            peaks: [0; SPECTRUM_BANDS],
        }
    }
}

pub struct AudioPipeline {
    decoder: Option<Child>,
    pump: Option<JoinHandle<()>>,
    levels: Arc<Mutex<SpectrumFrame>>,
    enabled: Arc<AtomicBool>,
}

impl AudioPipeline {
    pub fn from_processes(mut decoder: Child, mut output: Child) -> io::Result<(Child, Self)> {
        let Some(decoder_stdout) = decoder.stdout.take() else {
            let _ = decoder.kill();
            let _ = decoder.wait();
            let _ = output.kill();
            let _ = output.wait();
            return Err(io::Error::other(
                "FFmpeg audio decoder did not provide a PCM output pipe",
            ));
        };
        let Some(output_stdin) = output.stdin.take() else {
            let _ = decoder.kill();
            let _ = decoder.wait();
            let _ = output.kill();
            let _ = output.wait();
            return Err(io::Error::other("FFplay did not provide a PCM input pipe"));
        };
        let levels = Arc::new(Mutex::new(SpectrumFrame::default()));
        let enabled = Arc::new(AtomicBool::new(false));
        let worker_levels = Arc::clone(&levels);
        let worker_enabled = Arc::clone(&enabled);
        let pump = std::thread::spawn(move || {
            pump_pcm(decoder_stdout, output_stdin, worker_levels, worker_enabled);
        });
        Ok((
            output,
            Self {
                decoder: Some(decoder),
                pump: Some(pump),
                levels,
                enabled,
            },
        ))
    }

    pub fn levels(&self) -> Option<SpectrumFrame> {
        self.enabled
            .load(Ordering::Relaxed)
            .then(|| self.levels.lock().map(|frame| *frame).unwrap_or_default())
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn decoder_id(&self) -> Option<u32> {
        self.decoder.as_ref().map(Child::id)
    }

    pub fn stop(&mut self) {
        if let Some(mut decoder) = self.decoder.take() {
            let _ = decoder.kill();
            let _ = decoder.wait();
        }
        if let Some(pump) = self.pump.take() {
            let _ = pump.join();
        }
    }
}

impl Drop for AudioPipeline {
    fn drop(&mut self) {
        self.stop();
    }
}

fn pump_pcm<R: Read, W: Write>(
    mut pcm: R,
    mut output: W,
    levels: Arc<Mutex<SpectrumFrame>>,
    enabled: Arc<AtomicBool>,
) {
    let mut buffer = [0_u8; PCM_BUFFER_BYTES];
    let mut analyzer = SpectrumAnalyzer::new();
    let mut was_enabled = false;
    loop {
        let mut bytes_read = 0;
        while bytes_read < buffer.len() {
            match pcm.read(&mut buffer[bytes_read..]) {
                Ok(0) => break,
                Ok(length) => bytes_read += length,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            }
        }
        if bytes_read == 0 {
            break;
        }
        let complete_frames = bytes_read - bytes_read % (CHANNELS * BYTES_PER_SAMPLE);
        let analyze = enabled.load(Ordering::Relaxed);
        if output.write_all(&buffer[..bytes_read]).is_err() {
            break;
        }
        if analyze && complete_frames > 0 {
            let samples = mono_samples(&buffer[..complete_frames]);
            let updated = analyzer.update(&samples);
            if let Ok(mut current) = levels.lock() {
                *current = updated;
            }
        } else if was_enabled && !analyze {
            analyzer.reset();
            if let Ok(mut current) = levels.lock() {
                *current = SpectrumFrame::default();
            }
        }
        was_enabled = analyze;
        if bytes_read < buffer.len() {
            break;
        }
    }
}

fn mono_samples(pcm: &[u8]) -> Vec<f32> {
    pcm.chunks_exact(CHANNELS * BYTES_PER_SAMPLE)
        .map(|frame| {
            let left = i16::from_le_bytes([frame[0], frame[1]]) as f32;
            let right = i16::from_le_bytes([frame[2], frame[3]]) as f32;
            (left + right) * (0.5 / i16::MAX as f32)
        })
        .collect()
}

struct SpectrumAnalyzer {
    smoothed: [f32; SPECTRUM_BANDS],
    peaks: [u8; SPECTRUM_BANDS],
    peak_holds: [u8; SPECTRUM_BANDS],
}

impl SpectrumAnalyzer {
    fn new() -> Self {
        Self {
            smoothed: [0.0; SPECTRUM_BANDS],
            peaks: [0; SPECTRUM_BANDS],
            peak_holds: [0; SPECTRUM_BANDS],
        }
    }

    fn update(&mut self, samples: &[f32]) -> SpectrumFrame {
        let mut output = SpectrumFrame::default();
        for index in 0..SPECTRUM_BANDS {
            let ratio = index as f32 / (SPECTRUM_BANDS - 1) as f32;
            let frequency = 55.0 * (10_000.0_f32 / 55.0).powf(ratio);
            let omega = std::f32::consts::TAU * frequency / SAMPLE_RATE;
            let coefficient = 2.0 * omega.cos();
            let mut previous = 0.0;
            let mut before_previous = 0.0;
            for sample in samples {
                let current = *sample + coefficient * previous - before_previous;
                before_previous = previous;
                previous = current;
            }
            let power = (previous * previous + before_previous * before_previous
                - coefficient * previous * before_previous)
                .max(0.0);
            let amplitude = power.sqrt() * 2.0 / samples.len().max(1) as f32;
            let decibels = 20.0 * amplitude.max(1e-8).log10();
            let target = ((decibels + 72.0) / 54.0).clamp(0.0, 1.0);
            let smoothing = if target > self.smoothed[index] {
                0.55
            } else {
                0.18
            };
            self.smoothed[index] += (target - self.smoothed[index]) * smoothing;
            let level = (self.smoothed[index] * 255.0) as u8;
            output.bands[index] = level;
            if level >= self.peaks[index] {
                self.peaks[index] = level;
                self.peak_holds[index] = 7;
            } else if self.peak_holds[index] > 0 {
                self.peak_holds[index] -= 1;
            } else {
                self.peaks[index] = self.peaks[index].saturating_sub(16).max(level);
            }
            output.peaks[index] = self.peaks[index];
        }
        output
    }

    fn reset(&mut self) {
        self.smoothed = [0.0; SPECTRUM_BANDS];
        self.peaks = [0; SPECTRUM_BANDS];
        self.peak_holds = [0; SPECTRUM_BANDS];
    }
}

#[cfg(test)]
mod tests {
    use super::{SPECTRUM_BANDS, SpectrumAnalyzer, SpectrumFrame, mono_samples, pump_pcm};
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    #[test]
    fn pcm_stereo_is_downmixed_for_analysis() {
        let pcm = [0x00, 0x40, 0x00, 0xC0, 0x00, 0x20, 0x00, 0x20];
        let samples = mono_samples(&pcm);
        assert_eq!(samples[0], 0.0);
        assert!((samples[1] - 0.25).abs() < 0.0001);
    }

    #[test]
    fn spectrum_detects_a_tone_near_its_frequency_band() {
        let samples = (0..2048)
            .map(|sample| (std::f32::consts::TAU * 440.0 * sample as f32 / 44_100.0).sin() * 0.8)
            .collect::<Vec<_>>();
        let mut analyzer = SpectrumAnalyzer::new();
        let levels = analyzer.update(&samples);

        assert_eq!(levels.bands.len(), SPECTRUM_BANDS);
        let peak = levels.bands.iter().copied().max().unwrap();
        assert!(peak > 100);
        assert!(levels.bands[22] > levels.bands[0]);
        assert!(levels.peaks[22] >= levels.bands[22]);
    }

    #[test]
    fn spectrum_peak_markers_hold_then_decay() {
        let tone = (0..2048)
            .map(|sample| (std::f32::consts::TAU * 440.0 * sample as f32 / 44_100.0).sin() * 0.8)
            .collect::<Vec<_>>();
        let silence = vec![0.0; tone.len()];
        let mut analyzer = SpectrumAnalyzer::new();
        let active = analyzer.update(&tone);
        let peak_band = active
            .bands
            .iter()
            .enumerate()
            .max_by_key(|(_, level)| *level)
            .map(|(index, _)| index)
            .unwrap();
        let held_peak = active.peaks[peak_band];

        let mut after_silence = active;
        for _ in 0..12 {
            after_silence = analyzer.update(&silence);
        }

        assert!(after_silence.peaks[peak_band] < held_peak);
    }

    #[test]
    fn pcm_pump_forwards_a_short_final_window_unchanged() {
        let pcm = vec![0x34, 0x12, 0x78, 0x56, 0xBC, 0x9A, 0xF0, 0xDE];
        let mut output = Vec::new();
        pump_pcm(
            pcm.as_slice(),
            &mut output,
            Arc::new(Mutex::new(SpectrumFrame::default())),
            Arc::new(AtomicBool::new(true)),
        );

        assert_eq!(output, pcm);
    }
}
