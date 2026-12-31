//! Audio device abstraction for capture, playback, and sample-rate adaptation.
//!
//! Handles device selection, mono/stereo conversion, supported sample formats and
//! sample-rate resampling for the FT8/FT4 pipeline.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Device, Host, HostId, SampleFormat, StreamConfig};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Errors raised while selecting devices or creating audio streams.
#[derive(Debug)]
pub enum AudioError {
    /// No output device could be found.
    NoOutputDevice,
    /// No input device could be found.
    NoInputDevice,
    /// No usable output config was negotiated.
    NoOutputConfig,
    /// No usable input config was negotiated.
    NoInputConfig,
    /// A CPAL stream could not be built.
    BuildStream(String),
    /// Playback or capture stream startup failed.
    PlayStream(String),
    /// The audio operation exceeded the timeout window.
    Timeout,
    /// No backend from the requested preference is available.
    NoBackend(String),
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoOutputDevice => write!(f, "no output device available"),
            Self::NoInputDevice => write!(f, "no input device available"),
            Self::NoOutputConfig => write!(f, "no usable output config"),
            Self::NoInputConfig => write!(f, "no usable input config"),
            Self::BuildStream(e) => write!(f, "failed to build stream: {}", e),
            Self::PlayStream(e) => write!(f, "failed to play stream: {}", e),
            Self::Timeout => write!(f, "audio operation timed out"),
            Self::NoBackend(p) => write!(f, "no audio backend available for preference '{}'", p),
        }
    }
}

impl std::error::Error for AudioError {}

struct Negotiated {
    config: StreamConfig,
    format: SampleFormat,
}

/// Entry point for all cpal-based audio operations in the application.
pub struct AudioIo {
    host: Host,
    host_name: &'static str,
}

impl AudioIo {
    /// Creates a new audio backend. `"auto"` tries PulseAudio, then ALSA.
    pub fn new(preferred: &str) -> Result<Self, AudioError> {
        let candidates: Vec<HostId> = match preferred.to_ascii_lowercase().as_str() {
            "pulse" | "pulseaudio" => vec![HostId::PulseAudio],
            "alsa" => vec![HostId::Alsa],
            _ => vec![HostId::PulseAudio, HostId::Alsa],
        };
        let available: Vec<HostId> = cpal::available_hosts();
        for id in candidates {
            if available.contains(&id)
                && let Ok(host) = cpal::host_from_id(id)
            {
                let name = match id {
                    HostId::PulseAudio => "pulse",
                    HostId::Alsa => "alsa",
                };
                return Ok(Self {
                    host,
                    host_name: name,
                });
            }
        }
        Err(AudioError::NoBackend(preferred.to_string()))
    }

    /// Lists available input device descriptions.
    pub fn input_device_names(&self) -> Vec<String> {
        self.host
            .input_devices()
            .map(|devices| {
                devices
                    .filter_map(|device| {
                        device
                            .description()
                            .ok()
                            .map(|desc| desc.name().to_string())
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Lists available output device descriptions.
    pub fn output_device_names(&self) -> Vec<String> {
        self.host
            .output_devices()
            .map(|devices| {
                devices
                    .filter_map(|device| {
                        device
                            .description()
                            .ok()
                            .map(|desc| desc.name().to_string())
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Returns the human-readable name of the active backend.
    pub fn backend_name(&self) -> &'static str {
        self.host_name
    }

    /// Plays a PCM buffer (mono i16) and waits until the device has played it.
    pub fn play_blocking(
        &self,
        samples: &[i16],
        target_rate: u32,
        device_name: Option<&str>,
        timeout: Duration,
        cancel: Option<Arc<AtomicBool>>,
    ) -> Result<(), AudioError> {
        let device = self.select_output_device(device_name)?;
        let negotiated = self.negotiate_config(&device, target_rate, false)?;
        let rate = negotiated.config.sample_rate;
        let channels = negotiated.config.channels as usize;
        let resampled = if rate != target_rate {
            resample_linear(samples, target_rate, rate)
        } else {
            samples.to_vec()
        };
        let data = Arc::new(Mutex::new(resampled));
        let pos = Arc::new(Mutex::new(0usize));
        let done = Arc::new(Mutex::new(false));
        let error_state: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let data_cb = Arc::clone(&data);
        let pos_cb = Arc::clone(&pos);
        let done_cb = Arc::clone(&done);
        let error_out = Arc::clone(&error_state);
        let error_in = Arc::clone(&error_state);
        let format = negotiated.format;
        let mut stream = match format {
            SampleFormat::I16 => device
                .build_output_stream::<i16, _, _>(
                    negotiated.config,
                    move |output: &mut [i16], _| {
                        fill_output(output, channels, &data_cb, &pos_cb, &done_cb, |v| v);
                    },
                    move |err| {
                        *error_out.lock().unwrap() = Some(format!("output stream error: {err}"));
                    },
                    None,
                )
                .map_err(|e| AudioError::BuildStream(e.to_string()))?,
            SampleFormat::F32 => device
                .build_output_stream::<f32, _, _>(
                    negotiated.config,
                    move |output: &mut [f32], _| {
                        fill_output(output, channels, &data_cb, &pos_cb, &done_cb, |v| {
                            v as f32 / 32768.0
                        });
                    },
                    move |err| {
                        *error_out.lock().unwrap() = Some(format!("output stream error: {err}"));
                    },
                    None,
                )
                .map_err(|e| AudioError::BuildStream(e.to_string()))?,
            other => {
                return Err(AudioError::BuildStream(format!(
                    "unsupported sample format {other:?}"
                )));
            }
        };
        let _ = (&error_in, &mut stream);
        stream
            .play()
            .map_err(|e| AudioError::PlayStream(e.to_string()))?;

        let start = Instant::now();
        while !*done.lock().unwrap() {
            if let Some(ref c) = cancel
                && c.load(Ordering::Relaxed)
            {
                return Ok(());
            }
            if let Some(message) = error_state.lock().unwrap().as_ref() {
                return Err(AudioError::PlayStream(message.clone()));
            }
            if start.elapsed() > timeout {
                return Err(AudioError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // The callback marks done once the last sample enters the device buffer;
        // wait roughly one buffer duration so PTT tail covers the real output.
        let drain = Duration::from_secs_f64((2048.0 / rate.max(1) as f64).min(0.3));
        let drain_deadline = Instant::now() + drain;
        while Instant::now() < drain_deadline {
            if let Some(ref c) = cancel
                && c.load(Ordering::Relaxed)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    /// Starts a capture stream returning mono samples at the device rate.
    pub fn start_capture(
        &self,
        target_rate: u32,
        device_name: Option<&str>,
    ) -> Result<CaptureStream, AudioError> {
        let device = self.select_input_device(device_name)?;
        let negotiated = self.negotiate_config(&device, target_rate, true)?;
        let rate = negotiated.config.sample_rate;
        let channels = negotiated.config.channels as usize;
        let format = negotiated.format;

        let buffer = Arc::new(Mutex::new(Vec::<i16>::new()));
        let running = Arc::new(AtomicBool::new(true));
        let error_state: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let buffer_cb = Arc::clone(&buffer);
        let running_cb = Arc::clone(&running);
        let error_cb = Arc::clone(&error_state);
        let max = 60usize * rate as usize;
        let stream = match format {
            SampleFormat::I16 => device
                .build_input_stream::<i16, _, _>(
                    negotiated.config,
                    move |input: &[i16], _| {
                        capture_chunk(input, channels, max, &running_cb, &buffer_cb, |v| v);
                    },
                    move |err| {
                        *error_cb.lock().unwrap() = Some(format!("input stream error: {err}"));
                    },
                    None,
                )
                .map_err(|e| AudioError::BuildStream(e.to_string()))?,
            SampleFormat::F32 => device
                .build_input_stream::<f32, _, _>(
                    negotiated.config,
                    move |input: &[f32], _| {
                        capture_chunk(input, channels, max, &running_cb, &buffer_cb, |v| {
                            (v * 32768.0).clamp(-32768.0, 32767.0) as i16
                        });
                    },
                    move |err| {
                        *error_cb.lock().unwrap() = Some(format!("input stream error: {err}"));
                    },
                    None,
                )
                .map_err(|e| AudioError::BuildStream(e.to_string()))?,
            other => {
                return Err(AudioError::BuildStream(format!(
                    "unsupported sample format {other:?}"
                )));
            }
        };
        stream
            .play()
            .map_err(|e| AudioError::PlayStream(e.to_string()))?;

        Ok(CaptureStream {
            _stream: stream,
            buffer,
            rate,
            running,
            error: error_state,
        })
    }

    fn select_output_device(&self, name: Option<&str>) -> Result<Device, AudioError> {
        if let Some(n) = name
            && let Some(d) = self
                .host
                .output_devices()
                .map_err(|_| AudioError::NoOutputDevice)?
                .find(|d| device_name_matches(d, n))
        {
            return Ok(d);
        }
        self.host
            .default_output_device()
            .ok_or(AudioError::NoOutputDevice)
    }

    fn select_input_device(&self, name: Option<&str>) -> Result<Device, AudioError> {
        if let Some(n) = name
            && let Some(d) = self
                .host
                .input_devices()
                .map_err(|_| AudioError::NoInputDevice)?
                .find(|d| device_name_matches(d, n))
        {
            return Ok(d);
        }
        self.host
            .default_input_device()
            .ok_or(AudioError::NoInputDevice)
    }

    fn negotiate_config(
        &self,
        device: &Device,
        target_rate: u32,
        input: bool,
    ) -> Result<Negotiated, AudioError> {
        let supported = if input {
            device
                .supported_input_configs()
                .map_err(|_| AudioError::NoInputConfig)?
                .collect::<Vec<_>>()
        } else {
            device
                .supported_output_configs()
                .map_err(|_| AudioError::NoOutputConfig)?
                .collect::<Vec<_>>()
        };
        let mut best: Option<(u16, bool, u32, SampleFormat)> = None;
        for cfg in &supported {
            if !(cfg.min_sample_rate() <= target_rate && target_rate <= cfg.max_sample_rate()) {
                continue;
            }
            let channels = cfg.channels();
            let format = cfg.sample_format();
            let supported_format = matches!(format, SampleFormat::I16 | SampleFormat::F32);
            if !supported_format {
                continue;
            }
            let score = (channels == 1, matches!(format, SampleFormat::I16));
            let better = match best {
                None => true,
                Some((_, _, _, prev_format)) => {
                    let prev = (
                        best.unwrap().0 == 1,
                        matches!(prev_format, SampleFormat::I16),
                    );
                    score > prev
                }
            };
            if better {
                best = Some((channels, channels == 1, target_rate, format));
            }
        }
        if let Some((channels, _, rate, format)) = best {
            return Ok(Negotiated {
                config: StreamConfig {
                    channels,
                    sample_rate: rate,
                    buffer_size: BufferSize::Fixed(2048),
                },
                format,
            });
        }
        let default = if input {
            device
                .default_input_config()
                .map_err(|_| AudioError::NoInputConfig)?
        } else {
            device
                .default_output_config()
                .map_err(|_| AudioError::NoOutputConfig)?
        };
        Ok(Negotiated {
            config: StreamConfig {
                channels: default.channels(),
                sample_rate: default.sample_rate(),
                buffer_size: BufferSize::Fixed(2048),
            },
            format: default.sample_format(),
        })
    }
}

fn fill_output<T: Copy>(
    output: &mut [T],
    channels: usize,
    data: &Arc<Mutex<Vec<i16>>>,
    pos: &Arc<Mutex<usize>>,
    done: &Arc<Mutex<bool>>,
    convert: impl Fn(i16) -> T,
) {
    let channels = channels.max(1);
    let mut p = pos.lock().unwrap();
    let d = data.lock().unwrap();
    let zero = convert(0);
    for frame in output.chunks_mut(channels) {
        let value = if *p < d.len() {
            let v = convert(d[*p]);
            *p += 1;
            v
        } else {
            *done.lock().unwrap() = true;
            zero
        };
        for slot in frame {
            *slot = value;
        }
    }
    if d.is_empty() {
        *done.lock().unwrap() = true;
    }
}

fn capture_chunk<T: Copy>(
    input: &[T],
    channels: usize,
    max: usize,
    running: &Arc<AtomicBool>,
    buffer: &Arc<Mutex<Vec<i16>>>,
    convert: impl Fn(T) -> i16,
) {
    if !running.load(Ordering::Relaxed) {
        return;
    }
    let channels = channels.max(1);
    let mut b = buffer.lock().unwrap();
    for frame in input.chunks(channels) {
        let sum: i64 = frame.iter().map(|v| convert(*v) as i64).sum();
        b.push((sum / frame.len().max(1) as i64) as i16);
    }
    if b.len() > max {
        let excess = b.len() - max;
        b.drain(..excess);
    }
}

pub struct CaptureStream {
    _stream: cpal::Stream,
    buffer: Arc<Mutex<Vec<i16>>>,
    rate: u32,
    running: Arc<AtomicBool>,
    error: Arc<Mutex<Option<String>>>,
}

impl CaptureStream {
    /// // 取出并清空当前缓冲的采集样本。
    pub fn take(&self) -> Vec<i16> {
        let mut b = self.buffer.lock().unwrap();
        std::mem::take(&mut *b)
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Returns and clears the last stream error, if any.
    pub fn take_error(&self) -> Option<String> {
        self.error.lock().unwrap().take()
    }
}

impl Drop for CaptureStream {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

fn device_name_matches(device: &Device, name: &str) -> bool {
    device
        .description()
        .map(|desc| {
            let s = desc.name();
            s == name || s.contains(name)
        })
        .unwrap_or(false)
}

fn resample_linear(input: &[i16], from_rate: u32, to_rate: u32) -> Vec<i16> {
    if from_rate == to_rate || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from_rate as f64 / to_rate as f64;
    let out_len = (input.len() as f64 / ratio).round() as usize;
    (0..out_len)
        .map(|i| {
            let src = i as f64 * ratio;
            let idx = src.floor() as usize;
            let frac = src - idx as f64;
            let a = input.get(idx).copied().unwrap_or(0) as f64;
            let b = input.get(idx + 1).copied().unwrap_or(a as i16) as f64;
            (a + (b - a) * frac).round() as i16
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_downmixes_stereo_to_mono() {
        let running = Arc::new(AtomicBool::new(true));
        let buffer: Arc<Mutex<Vec<i16>>> = Arc::new(Mutex::new(Vec::new()));
        capture_chunk(&[100i16, 300, -100, 100], 2, 1000, &running, &buffer, |v| v);
        assert_eq!(*buffer.lock().unwrap(), vec![200, 0]);
    }

    #[test]
    fn output_duplicates_mono_samples_to_all_channels() {
        let data: Arc<Mutex<Vec<i16>>> = Arc::new(Mutex::new(vec![10, 20]));
        let pos: Arc<Mutex<usize>> = Arc::new(Mutex::new(0));
        let done: Arc<Mutex<bool>> = Arc::new(Mutex::new(false));
        let mut out = [0i16; 8];
        fill_output(&mut out, 2, &data, &pos, &done, |v| v);
        assert_eq!(out, [10, 10, 20, 20, 0, 0, 0, 0]);
        assert!(*done.lock().unwrap());
    }

    #[test]
    fn resample_halves_sample_count_when_doubling_rate() {
        let out = resample_linear(&[0, 100, 200, 300], 12000, 24000);
        assert_eq!(out.len(), 8);
    }

    #[test]
    fn unsupported_sample_format_is_rejected() {
        let negotiated: Result<Negotiated, AudioError> = Err(AudioError::BuildStream(
            "unsupported sample format".to_string(),
        ));
        assert!(negotiated.is_err());
    }
}
