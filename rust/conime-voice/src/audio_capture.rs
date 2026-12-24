//! Microphone capture backends and 16 kHz mono f32 resampling.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::Sample;

use crate::audio_frontend::VOICE_SAMPLE_RATE;

/// Linear streaming resampler. Keeps enough history to interpolate across
/// callback chunk boundaries without clicks.
pub struct LinearResampler {
    input_rate: f64,
    output_rate: f64,
    buffer: Vec<f32>,
    position: f64,
}

impl LinearResampler {
    pub fn new(input_rate: u32, output_rate: u32) -> Self {
        Self {
            input_rate: input_rate.max(1) as f64,
            output_rate: output_rate.max(1) as f64,
            buffer: Vec::new(),
            position: 0.0,
        }
    }

    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() {
            return Vec::new();
        }
        if (self.input_rate - self.output_rate).abs() < f64::EPSILON {
            return input.to_vec();
        }
        self.buffer.extend_from_slice(input);
        let len = self.buffer.len();
        let step = self.input_rate / self.output_rate;
        let mut out = Vec::with_capacity(((len as f64) / step).ceil() as usize + 1);
        // Linear interpolation needs the next source sample; keep the last
        // sample pending until the following callback supplies its neighbour.
        while self.position + 1.0 < len as f64 {
            let index = self.position.floor() as usize;
            let fraction = (self.position - index as f64) as f32;
            let left = self.buffer[index];
            let right = self.buffer[index + 1];
            out.push(left + (right - left) * fraction);
            self.position += step;
        }
        let drop_count = (self.position.floor() as usize).min(len);
        if drop_count > 0 {
            self.buffer.drain(..drop_count);
            self.position -= drop_count as f64;
        }
        out
    }
}

fn downmix_into<T>(data: &[T], channels: usize, out: &mut Vec<f32>)
where
    T: cpal::Sample,
    f32: cpal::FromSample<T>,
{
    out.clear();
    if channels <= 1 {
        out.extend(data.iter().map(|sample| f32::from_sample(*sample)));
        return;
    }
    for frame in data.chunks(channels) {
        let mut sum = 0.0f32;
        for sample in frame {
            sum += f32::from_sample(*sample);
        }
        out.push(sum / frame.len() as f32);
    }
}

pub trait AudioCapture {
    fn start(&mut self, sink: Sender<Vec<f32>>) -> bool;
    fn stop(&mut self);
    fn is_running(&self) -> bool;
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    input_rate: u32,
    sink: Sender<Vec<f32>>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    let mut resampler = LinearResampler::new(input_rate, VOICE_SAMPLE_RATE as u32);
    let mut mono = Vec::new();
    device.build_input_stream::<T, _, _>(
        config,
        move |data: &[T], _info: &cpal::InputCallbackInfo| {
            downmix_into(data, channels, &mut mono);
            let converted = resampler.process(&mono);
            if !converted.is_empty() {
                let _ = sink.send(converted);
            }
        },
        |_error| {},
        None,
    )
}

pub struct CpalCapture {
    stream: Option<cpal::Stream>,
}

impl CpalCapture {
    pub fn new() -> Self {
        Self { stream: None }
    }
}

impl Default for CpalCapture {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioCapture for CpalCapture {
    fn start(&mut self, sink: Sender<Vec<f32>>) -> bool {
        self.stop();
        let host = cpal::default_host();
        let Some(device) = host.default_input_device() else {
            return false;
        };
        let Ok(supported) = device.default_input_config() else {
            return false;
        };
        let sample_format = supported.sample_format();
        let config: cpal::StreamConfig = supported.config();
        let channels = config.channels.max(1) as usize;
        let input_rate = config.sample_rate.0;
        let stream = match sample_format {
            cpal::SampleFormat::I8 => {
                build_stream::<i8>(&device, &config, channels, input_rate, sink)
            }
            cpal::SampleFormat::U8 => {
                build_stream::<u8>(&device, &config, channels, input_rate, sink)
            }
            cpal::SampleFormat::I16 => {
                build_stream::<i16>(&device, &config, channels, input_rate, sink)
            }
            cpal::SampleFormat::U16 => {
                build_stream::<u16>(&device, &config, channels, input_rate, sink)
            }
            cpal::SampleFormat::I32 => {
                build_stream::<i32>(&device, &config, channels, input_rate, sink)
            }
            cpal::SampleFormat::U32 => {
                build_stream::<u32>(&device, &config, channels, input_rate, sink)
            }
            cpal::SampleFormat::I64 => {
                build_stream::<i64>(&device, &config, channels, input_rate, sink)
            }
            cpal::SampleFormat::U64 => {
                build_stream::<u64>(&device, &config, channels, input_rate, sink)
            }
            cpal::SampleFormat::F32 => {
                build_stream::<f32>(&device, &config, channels, input_rate, sink)
            }
            cpal::SampleFormat::F64 => {
                build_stream::<f64>(&device, &config, channels, input_rate, sink)
            }
            _ => return false,
        };
        let Ok(stream) = stream else {
            return false;
        };
        if stream.play().is_err() {
            return false;
        }
        self.stream = Some(stream);
        true
    }

    fn stop(&mut self) {
        self.stream = None;
    }

    fn is_running(&self) -> bool {
        self.stream.is_some()
    }
}

struct SimState {
    running: bool,
    sink: Option<Sender<Vec<f32>>>,
}

/// Test / automation backend that accepts already-normalized 16 kHz mono
/// samples injected from a test thread.
#[derive(Clone)]
pub struct SimulatedAudio {
    inner: Arc<Mutex<SimState>>,
}

impl SimulatedAudio {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(SimState {
                running: false,
                sink: None,
            })),
        }
    }

    pub fn inject(&self, samples: &[f32]) -> bool {
        let sink = {
            let state = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if !state.running {
                return false;
            }
            state.sink.clone()
        };
        match sink {
            Some(sender) => sender.send(samples.to_vec()).is_ok(),
            None => false,
        }
    }

    pub fn inject_chunks(&self, samples: &[f32], chunk_size: usize) {
        let size = chunk_size.max(1);
        for chunk in samples.chunks(size) {
            if !self.inject(chunk) {
                break;
            }
        }
    }

    pub fn is_running(&self) -> bool {
        self.inner
            .lock()
            .map(|state| state.running)
            .unwrap_or(false)
    }
}

impl Default for SimulatedAudio {
    fn default() -> Self {
        Self::new()
    }
}

struct SimulatedCapture {
    audio: SimulatedAudio,
}

impl AudioCapture for SimulatedCapture {
    fn start(&mut self, sink: Sender<Vec<f32>>) -> bool {
        let mut state = self.audio.inner.lock().unwrap_or_else(|e| e.into_inner());
        state.sink = Some(sink);
        state.running = true;
        true
    }

    fn stop(&mut self) {
        let mut state = self.audio.inner.lock().unwrap_or_else(|e| e.into_inner());
        state.running = false;
        state.sink = None;
    }

    fn is_running(&self) -> bool {
        self.audio
            .inner
            .lock()
            .map(|state| state.running)
            .unwrap_or(false)
    }
}

#[derive(Clone)]
pub enum AudioBackend {
    Microphone,
    Simulated(SimulatedAudio),
}

impl AudioBackend {
    pub(crate) fn create_capture(&self) -> Box<dyn AudioCapture> {
        match self {
            AudioBackend::Microphone => Box::new(CpalCapture::new()),
            AudioBackend::Simulated(audio) => Box::new(SimulatedCapture {
                audio: audio.clone(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_48k_mono_to_16k() {
        let mut resampler = LinearResampler::new(48_000, 16_000);
        let input: Vec<f32> = (0..4_800).map(|i| i as f32).collect();
        let output = resampler.process(&input);
        assert_eq!(output.len(), 1_600);
        assert_eq!(output[0], 0.0);
        assert_eq!(output[1], 3.0);
        assert_eq!(output[1599], 4_797.0);
    }

    #[test]
    fn resamples_across_chunk_boundaries_continuously() {
        let samples: Vec<f32> = (0..4_410)
            .map(|i| {
                let t = i as f32 / 44_100.0;
                (2.0 * std::f32::consts::PI * 440.0 * t).sin()
            })
            .collect();
        let mut whole = LinearResampler::new(44_100, 16_000);
        let one_shot = whole.process(&samples);

        let mut split = LinearResampler::new(44_100, 16_000);
        let mut chunked = split.process(&samples[..1_200]);
        chunked.extend(split.process(&samples[1_200..3_333]));
        chunked.extend(split.process(&samples[3_333..]));
        assert_eq!(one_shot.len(), 1_600);
        assert_eq!(chunked.len(), one_shot.len());
        for (a, b) in one_shot.iter().zip(chunked.iter()) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn simulated_capture_round_trip() {
        let audio = SimulatedAudio::new();
        let mut backend = AudioBackend::Simulated(audio.clone()).create_capture();
        assert!(!audio.is_running());
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(backend.start(tx));
        assert!(audio.is_running());
        assert!(audio.inject(&[0.25, -0.5]));
        assert_eq!(rx.try_recv().unwrap(), vec![0.25, -0.5]);
        backend.stop();
        assert!(!audio.is_running());
        assert!(!audio.inject(&[0.1]));
    }
}
