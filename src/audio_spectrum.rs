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
const ATTACK_SMOOTHING: f32 = 0.9;
const RELEASE_SMOOTHING: f32 = 0.55;
const DISPLAY_FLOOR_DB: f32 = -45.0;
const DISPLAY_RANGE_DB: f32 = 60.0;
const CONTRAST_CURVE: f32 = 1.15;

pub struct AudioPipeline {
    decoder: Option<Child>,
    pump: Option<JoinHandle<()>>,
    levels: Arc<Mutex<[u8; SPECTRUM_BANDS]>>,
    enabled: Arc<AtomicBool>,
}

impl AudioPipeline {
    pub fn from_reader<R>(pcm: R) -> Self
    where
        R: Read + Send + 'static,
    {
        let levels = Arc::new(Mutex::new([0; SPECTRUM_BANDS]));
        let enabled = Arc::new(AtomicBool::new(false));
        let worker_levels = Arc::clone(&levels);
        let worker_enabled = Arc::clone(&enabled);
        let pump = std::thread::spawn(move || {
            pump_pcm(pcm, io::sink(), worker_levels, worker_enabled);
        });
        Self {
            decoder: None,
            pump: Some(pump),
            levels,
            enabled,
        }
    }

    pub fn from_processes(mut decoder: Child, mut output: Child) -> io::Result<(Child, Self)> {
        let Some(decoder_stdout) = decoder.stdout.take() else {
            let _ = decoder.kill();
            let _ = decoder.wait();
            let _ = output.kill();
            let _ = output.wait();
            return Err(io::Error::other("FFmpeg did not provide a PCM output pipe"));
        };
        let Some(output_stdin) = output.stdin.take() else {
            let _ = decoder.kill();
            let _ = decoder.wait();
            let _ = output.kill();
            let _ = output.wait();
            return Err(io::Error::other("FFplay did not provide a PCM input pipe"));
        };

        let levels = Arc::new(Mutex::new([0; SPECTRUM_BANDS]));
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

    pub fn levels(&self) -> Option<[u8; SPECTRUM_BANDS]> {
        self.enabled.load(Ordering::Relaxed).then(|| {
            self.levels
                .lock()
                .map(|levels| *levels)
                .unwrap_or([0; SPECTRUM_BANDS])
        })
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
    levels: Arc<Mutex<[u8; SPECTRUM_BANDS]>>,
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
        let complete_bytes = bytes_read - bytes_read % (CHANNELS * BYTES_PER_SAMPLE);
        let analyze = enabled.load(Ordering::Relaxed);
        if analyze && complete_bytes > 0 {
            let samples = mono_samples(&buffer[..complete_bytes]);
            if let Ok(mut current) = levels.lock() {
                *current = analyzer.update(&samples);
            }
        } else if was_enabled && !analyze {
            analyzer.reset();
            if let Ok(mut current) = levels.lock() {
                *current = [0; SPECTRUM_BANDS];
            }
        }
        was_enabled = analyze;
        if output.write_all(&buffer[..bytes_read]).is_err() || bytes_read < buffer.len() {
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
}

impl SpectrumAnalyzer {
    fn new() -> Self {
        Self {
            smoothed: [0.0; SPECTRUM_BANDS],
        }
    }

    fn update(&mut self, samples: &[f32]) -> [u8; SPECTRUM_BANDS] {
        let mut output = [0; SPECTRUM_BANDS];
        for (index, level) in output.iter_mut().enumerate() {
            let ratio = index as f32 / (SPECTRUM_BANDS - 1) as f32;
            let frequency = 55.0 * (10_000.0_f32 / 55.0).powf(ratio);
            let coefficient = (std::f32::consts::TAU * frequency / SAMPLE_RATE).cos() * 2.0;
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
            let normalized = ((decibels - DISPLAY_FLOOR_DB) / DISPLAY_RANGE_DB).clamp(0.0, 1.0);
            let target = normalized.powf(CONTRAST_CURVE);
            let smoothing = if target > self.smoothed[index] {
                ATTACK_SMOOTHING
            } else {
                RELEASE_SMOOTHING
            };
            self.smoothed[index] += (target - self.smoothed[index]) * smoothing;
            *level = (self.smoothed[index] * 255.0) as u8;
        }
        output
    }

    fn reset(&mut self) {
        self.smoothed = [0.0; SPECTRUM_BANDS];
    }
}

#[cfg(test)]
mod tests {
    use super::{SAMPLE_RATE, SPECTRUM_BANDS, SpectrumAnalyzer, mono_samples, pump_pcm};
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    #[test]
    fn spectrum_detects_a_tone_near_its_frequency_band() {
        let samples = (0..2_048)
            .map(|sample| (std::f32::consts::TAU * 440.0 * sample as f32 / SAMPLE_RATE).sin() * 0.8)
            .collect::<Vec<_>>();
        let mut analyzer = SpectrumAnalyzer::new();
        let levels = analyzer.update(&samples);
        assert!(levels.iter().copied().max().unwrap() > 100);
        assert!(levels[11] > levels[0]);
    }

    #[test]
    fn spectrum_attack_and_release_respond_within_one_window() {
        let tone = (0..2_048)
            .map(|sample| (std::f32::consts::TAU * 440.0 * sample as f32 / SAMPLE_RATE).sin() * 0.8)
            .collect::<Vec<_>>();
        let silence = vec![0.0; 2_048];
        let mut analyzer = SpectrumAnalyzer::new();

        let active = analyzer.update(&tone);
        let peak = active.iter().copied().max().unwrap();
        let released = analyzer.update(&silence);
        let released_peak = released.iter().copied().max().unwrap();

        assert!(peak > 100);
        assert!(released_peak < peak / 2);
    }

    #[test]
    fn louder_audio_produces_a_more_distinct_spectrum_level() {
        let tone = |amplitude: f32| {
            (0..2_048)
                .map(|sample| {
                    (std::f32::consts::TAU * 440.0 * sample as f32 / SAMPLE_RATE).sin() * amplitude
                })
                .collect::<Vec<_>>()
        };
        let mut loud_analyzer = SpectrumAnalyzer::new();
        let mut quiet_analyzer = SpectrumAnalyzer::new();
        let loud = loud_analyzer.update(&tone(0.8));
        let quiet = quiet_analyzer.update(&tone(0.08));

        let loud_peak = loud.iter().copied().max().unwrap();
        let quiet_peak = quiet.iter().copied().max().unwrap();
        assert!(
            loud_peak > quiet_peak.saturating_add(70),
            "loud peak {loud_peak}, quiet peak {quiet_peak}"
        );
    }

    #[test]
    fn stereo_pcm_is_downmixed_and_forwarded_unchanged() {
        let pcm = [0x00, 0x40, 0x00, 0xC0, 0x00, 0x20, 0x00, 0x20];
        let samples = mono_samples(&pcm);
        assert_eq!(samples[0], 0.0);
        assert!((samples[1] - 0.25).abs() < 0.0001);

        let mut output = Vec::new();
        pump_pcm(
            pcm.as_slice(),
            &mut output,
            Arc::new(Mutex::new([0; SPECTRUM_BANDS])),
            Arc::new(AtomicBool::new(true)),
        );
        assert_eq!(output, pcm);
    }
}
