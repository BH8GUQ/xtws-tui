//! Rig worker thread and PTT-keyed transmission.
//!
//! Create one [`RigHandle`] at startup; it keeps a `rigctld` connection alive in a
//! background thread, reconnects automatically and re-applies the desired
//! frequency/mode after every reconnect. Commands block until the worker replies.

use crate::audio::AudioIo;
use crate::config::RadioConfig;
use crate::rig::{RigControl, RigError, RigMode, RigctldClient};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// Time between keying PTT and starting the TX audio.
pub const PTT_LEAD_TIME: Duration = Duration::from_millis(60);
/// Time between the end of TX audio and releasing PTT.
pub const PTT_TAIL_TIME: Duration = Duration::from_millis(60);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(2);
const WORKER_TICK: Duration = Duration::from_millis(250);
const TX_PLAY_TIMEOUT: Duration = Duration::from_secs(20);

/// WSJT-X "Rig mode" strings mapped to Hamlib modes.
pub fn rig_mode_from_setting(setting: &str) -> RigMode {
    match setting {
        "USB" => RigMode::Usb,
        "LSB" => RigMode::Lsb,
        "Data/Pkt" | "Data-Pkt" | "PKTUSB" => RigMode::DataUpper,
        _ => RigMode::None,
    }
}

enum RigRequestKind {
    SetFrequency(u64),
    Frequency,
    SetMode(RigMode),
    Mode,
    SetPtt(bool),
}

enum RigReply {
    Unit,
    Frequency(u64),
    Mode(RigMode),
}

struct RigRequest {
    kind: RigRequestKind,
    reply: mpsc::SyncSender<Result<RigReply, RigError>>,
}

/// Cloneable command handle to the rig worker thread.
#[derive(Clone)]
pub struct RigHandle {
    sender: mpsc::Sender<RigRequest>,
    endpoint: String,
}

impl RigHandle {
    /// Starts the worker thread and begins connecting in the background.
    pub fn spawn(radio: &RadioConfig, initial_frequency_hz: u64, initial_mode: RigMode) -> Self {
        let (sender, receiver) = mpsc::channel();
        let worker_radio = radio.clone();
        thread::spawn(move || {
            run_worker(worker_radio, initial_frequency_hz, initial_mode, receiver);
        });
        Self {
            sender,
            endpoint: format!("{}:{}", radio.network_host, radio.network_port),
        }
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn set_frequency_hz(&self, frequency_hz: u64) -> Result<(), RigError> {
        self.request(RigRequestKind::SetFrequency(frequency_hz))
            .map(|_| ())
    }

    pub fn frequency_hz(&self) -> Result<u64, RigError> {
        match self.request(RigRequestKind::Frequency)? {
            RigReply::Frequency(hz) => Ok(hz),
            _ => Err(RigError::UnexpectedReply("expected frequency".into())),
        }
    }

    pub fn set_mode(&self, mode: RigMode) -> Result<(), RigError> {
        self.request(RigRequestKind::SetMode(mode)).map(|_| ())
    }

    pub fn mode(&self) -> Result<RigMode, RigError> {
        match self.request(RigRequestKind::Mode)? {
            RigReply::Mode(mode) => Ok(mode),
            _ => Err(RigError::UnexpectedReply("expected mode".into())),
        }
    }

    pub fn set_ptt(&self, transmit: bool) -> Result<(), RigError> {
        self.request(RigRequestKind::SetPtt(transmit)).map(|_| ())
    }

    fn request(&self, kind: RigRequestKind) -> Result<RigReply, RigError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.sender
            .send(RigRequest {
                kind,
                reply: reply_tx,
            })
            .map_err(|_| RigError::ConnectionLost)?;
        reply_rx
            .recv_timeout(COMMAND_TIMEOUT)
            .map_err(|_| RigError::Io("rig worker timed out".into()))?
    }
}

struct DesiredState {
    frequency_hz: u64,
    mode: RigMode,
}

fn run_worker(
    radio: RadioConfig,
    initial_frequency_hz: u64,
    initial_mode: RigMode,
    receiver: mpsc::Receiver<RigRequest>,
) {
    let mut desired = DesiredState {
        frequency_hz: initial_frequency_hz,
        mode: initial_mode,
    };
    let mut client: Option<RigctldClient> = None;
    let mut next_connect = Instant::now();
    let reconnect_delay = Duration::from_millis(radio.reconnect_delay_ms);

    loop {
        if client.is_none() && Instant::now() >= next_connect {
            client = connect_and_apply(&radio, &desired).ok();
            if client.is_none() {
                next_connect = Instant::now() + reconnect_delay;
            }
        }
        match receiver.recv_timeout(WORKER_TICK) {
            Ok(request) => {
                let reply = answer_request(&mut client, &mut desired, request.kind);
                let failed_hard =
                    matches!(reply, Err(RigError::Io(_)) | Err(RigError::ConnectionLost));
                if failed_hard {
                    client = None;
                    next_connect = Instant::now() + reconnect_delay;
                }
                let _ = request.reply.send(reply);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn connect_and_apply(
    radio: &RadioConfig,
    desired: &DesiredState,
) -> Result<RigctldClient, RigError> {
    let mut client =
        RigctldClient::connect(&radio.network_host, radio.network_port, COMMAND_TIMEOUT)?;
    client.set_frequency_hz(desired.frequency_hz)?;
    client.set_mode(desired.mode)?;
    Ok(client)
}

fn answer_request(
    client: &mut Option<RigctldClient>,
    desired: &mut DesiredState,
    kind: RigRequestKind,
) -> Result<RigReply, RigError> {
    match kind {
        RigRequestKind::SetFrequency(hz) => {
            desired.frequency_hz = hz;
            let connection = client.as_mut().ok_or(RigError::ConnectionLost)?;
            connection.set_frequency_hz(hz)?;
            Ok(RigReply::Unit)
        }
        RigRequestKind::Frequency => {
            let connection = client.as_mut().ok_or(RigError::ConnectionLost)?;
            Ok(RigReply::Frequency(connection.frequency_hz()?))
        }
        RigRequestKind::SetMode(mode) => {
            desired.mode = mode;
            let connection = client.as_mut().ok_or(RigError::ConnectionLost)?;
            connection.set_mode(mode)?;
            Ok(RigReply::Unit)
        }
        RigRequestKind::Mode => {
            let connection = client.as_mut().ok_or(RigError::ConnectionLost)?;
            Ok(RigReply::Mode(connection.mode()?))
        }
        RigRequestKind::SetPtt(transmit) => {
            let connection = client.as_mut().ok_or(RigError::ConnectionLost)?;
            connection.set_ptt(transmit)?;
            Ok(RigReply::Unit)
        }
    }
}

/// Plays TX audio while keying PTT through the rig worker when `ptt_method = "CAT"`.
/// PTT is always released after playback, including when audio playback fails.
pub fn transmit_with_ptt(
    rig: &RigHandle,
    audio_io: &AudioIo,
    samples: &[i16],
    sample_rate: u32,
    output_device: Option<&str>,
    ptt_method: &str,
    shutdown: &Arc<AtomicBool>,
) -> Result<(), String> {
    let use_cat = ptt_method == "CAT";
    if use_cat {
        rig.set_ptt(true).map_err(|error| error.to_string())?;
        thread::sleep(PTT_LEAD_TIME);
    }
    let playback = audio_io.play_blocking(
        samples,
        sample_rate,
        output_device,
        TX_PLAY_TIMEOUT,
        Some(Arc::clone(shutdown)),
    );
    if use_cat {
        thread::sleep(PTT_TAIL_TIME);
        if let Err(error) = rig.set_ptt(false) {
            return Err(format!("failed to release PTT: {error}"));
        }
    }
    playback.map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::MockRig;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[test]
    fn radio_mode_setting_maps_to_hamlib_mode() {
        assert_eq!(rig_mode_from_setting("Data/Pkt"), RigMode::DataUpper);
        assert_eq!(rig_mode_from_setting("USB"), RigMode::Usb);
        assert_eq!(rig_mode_from_setting("LSB"), RigMode::Lsb);
        assert_eq!(rig_mode_from_setting("None"), RigMode::None);
    }

    #[test]
    fn initial_state_applies_to_connected_rig() {
        let mut rig = MockRig::new(0, RigMode::None);
        rig.set_frequency_hz(21_074_000).unwrap();
        rig.set_mode(RigMode::DataUpper).unwrap();
        assert_eq!(rig.calls, vec!["set_freq 21074000", "set_mode PKTUSB"]);
    }

    #[test]
    fn worker_connects_and_commands_over_tcp() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut writer = stream.try_clone().unwrap();
            let mut reader = BufReader::new(stream);
            let mut seen = Vec::new();
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                seen.push(line.trim().to_string());
                writer.write_all(b"RPRT 0\n").unwrap();
                writer.flush().unwrap();
            }
            seen
        });

        let mut radio = RadioConfig::default();
        radio.network_host = "127.0.0.1".into();
        radio.network_port = port;
        radio.reconnect_delay_ms = 50;
        let rig = RigHandle::spawn(&radio, 14_074_000, RigMode::DataUpper);
        for _ in 0..40 {
            if rig.set_frequency_hz(21_074_000).is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        rig.set_ptt(true).unwrap();
        drop(rig);
        let seen = server.join().unwrap();
        assert!(seen.contains(&"\\set_freq 14074000".to_string()));
        assert!(seen.contains(&"\\set_freq 21074000".to_string()));
        assert!(
            seen.iter()
                .any(|command| command.starts_with("\\set_mode PKTUSB"))
        );
        assert!(seen.contains(&"\\set_ptt 1".to_string()));
    }
}
