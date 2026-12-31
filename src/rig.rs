//! Rig control abstraction. Production uses Hamlib's `rigctld` TCP protocol;
//! tests substitute an in-memory mock.

use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Hamlib operating mode relevant to FT8/FT4 operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RigMode {
    #[default]
    None,
    Usb,
    Lsb,
    /// WSJT-X "Data/Pkt" on the upper sideband (Hamlib `PKTUSB`).
    DataUpper,
    /// WSJT-X "Data/Pkt" on the lower sideband (Hamlib `PKTLSB`).
    DataLower,
}

impl RigMode {
    pub fn as_hamlib_token(self) -> &'static str {
        match self {
            RigMode::None => "NONE",
            RigMode::Usb => "USB",
            RigMode::Lsb => "LSB",
            RigMode::DataUpper => "PKTUSB",
            RigMode::DataLower => "PKTLSB",
        }
    }

    pub fn from_hamlib_token(token: &str) -> Option<Self> {
        match token.trim().to_ascii_uppercase().as_str() {
            "NONE" => Some(RigMode::None),
            "USB" => Some(RigMode::Usb),
            "LSB" => Some(RigMode::Lsb),
            "PKTUSB" | "USB-D" | "DATA-U" => Some(RigMode::DataUpper),
            "PKTLSB" | "LSB-D" | "DATA-L" => Some(RigMode::DataLower),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RigError {
    Io(String),
    ConnectionLost,
    CommandRejected { command: String, code: i32 },
    UnexpectedReply(String),
    ModeNotSupported(String),
}

impl fmt::Display for RigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RigError::Io(message) => write!(f, "rigctld i/o error: {message}"),
            RigError::ConnectionLost => write!(f, "rigctld connection closed"),
            RigError::CommandRejected { command, code } => {
                write!(f, "rigctld rejected {command}: RPRT {code}")
            }
            RigError::UnexpectedReply(reply) => write!(f, "unexpected rigctld reply: {reply}"),
            RigError::ModeNotSupported(mode) => write!(f, "unsupported rig mode: {mode}"),
        }
    }
}

impl std::error::Error for RigError {}

/// Blocking rig operations used by the engine's rig worker thread.
pub trait RigControl: Send {
    fn set_frequency_hz(&mut self, frequency_hz: u64) -> Result<(), RigError>;
    fn frequency_hz(&mut self) -> Result<u64, RigError>;
    fn set_mode(&mut self, mode: RigMode) -> Result<(), RigError>;
    fn mode(&mut self) -> Result<RigMode, RigError>;
    fn set_ptt(&mut self, transmit: bool) -> Result<(), RigError>;
}

/// In-memory rig used by unit tests and by the TUI's dry-run mode.
#[derive(Debug, Default)]
pub struct MockRig {
    pub frequency_hz: u64,
    pub mode: RigMode,
    pub ptt: bool,
    pub fail_next: bool,
    pub calls: Vec<String>,
}

impl MockRig {
    pub fn new(frequency_hz: u64, mode: RigMode) -> Self {
        Self {
            frequency_hz,
            mode,
            ptt: false,
            fail_next: false,
            calls: Vec::new(),
        }
    }

    fn record(&mut self, call: String) -> Result<(), RigError> {
        self.calls.push(call.clone());
        if self.fail_next {
            self.fail_next = false;
            return Err(RigError::CommandRejected {
                command: call,
                code: -1,
            });
        }
        Ok(())
    }
}

impl RigControl for MockRig {
    fn set_frequency_hz(&mut self, frequency_hz: u64) -> Result<(), RigError> {
        self.record(format!("set_freq {frequency_hz}"))?;
        self.frequency_hz = frequency_hz;
        Ok(())
    }

    fn frequency_hz(&mut self) -> Result<u64, RigError> {
        self.record("get_freq".into())?;
        Ok(self.frequency_hz)
    }

    fn set_mode(&mut self, mode: RigMode) -> Result<(), RigError> {
        self.record(format!("set_mode {}", mode.as_hamlib_token()))?;
        self.mode = mode;
        Ok(())
    }

    fn mode(&mut self) -> Result<RigMode, RigError> {
        self.record("get_mode".into())?;
        Ok(self.mode)
    }

    fn set_ptt(&mut self, transmit: bool) -> Result<(), RigError> {
        self.record(format!("set_ptt {}", u8::from(transmit)))?;
        self.ptt = transmit;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_tokens_round_trip() {
        for mode in [
            RigMode::None,
            RigMode::Usb,
            RigMode::Lsb,
            RigMode::DataUpper,
            RigMode::DataLower,
        ] {
            let token = mode.as_hamlib_token();
            assert_eq!(RigMode::from_hamlib_token(token), Some(mode));
        }
        assert_eq!(
            RigMode::from_hamlib_token("pktusb"),
            Some(RigMode::DataUpper)
        );
        assert_eq!(RigMode::from_hamlib_token("SOMETHING_ELSE"), None);
    }

    #[test]
    fn mock_records_and_can_fail() {
        let mut rig = MockRig::new(14_074_000, RigMode::DataUpper);
        rig.set_ptt(true).unwrap();
        rig.set_frequency_hz(21_074_000).unwrap();
        assert!(rig.ptt);
        assert_eq!(rig.frequency_hz().unwrap(), 21_074_000);
        assert_eq!(
            rig.calls,
            vec!["set_ptt 1", "set_freq 21074000", "get_freq"]
        );

        rig.fail_next = true;
        assert!(matches!(
            rig.set_mode(RigMode::DataLower),
            Err(RigError::CommandRejected { .. })
        ));
    }
}

const RESPONSE_OK: &str = "RPRT 0";
const RESPONSE_PREFIX: &str = "RPRT ";
const MAX_REPLY_LINES: usize = 64;

pub struct RigctldClient {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    host: String,
    port: u16,
}

impl RigctldClient {
    pub fn connect(host: &str, port: u16, timeout: Duration) -> Result<Self, RigError> {
        let address = format!("{host}:{port}");
        let resolved = address
            .to_socket_addrs()
            .map_err(|error| RigError::Io(error.to_string()))?
            .next()
            .ok_or_else(|| RigError::Io(format!("cannot resolve {address}")))?;
        let stream = TcpStream::connect_timeout(&resolved, timeout)
            .map_err(|error| RigError::Io(error.to_string()))?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(|error| RigError::Io(error.to_string()))?;
        stream
            .set_write_timeout(Some(timeout))
            .map_err(|error| RigError::Io(error.to_string()))?;
        let writer = stream
            .try_clone()
            .map_err(|error| RigError::Io(error.to_string()))?;
        Ok(Self {
            reader: BufReader::new(stream),
            writer,
            host: host.into(),
            port,
        })
    }

    pub fn endpoint(&self) -> (&str, u16) {
        (&self.host, self.port)
    }

    fn send_command(&mut self, command: &str) -> Result<Vec<String>, RigError> {
        let line = format!("{command}\n");
        self.writer
            .write_all(line.as_bytes())
            .map_err(|error| RigError::Io(error.to_string()))?;
        self.writer
            .flush()
            .map_err(|error| RigError::Io(error.to_string()))?;
        read_extended_reply(&mut self.reader, command)
    }

    fn send_empty(&mut self, command: &str) -> Result<(), RigError> {
        self.send_command(command).map(|_| ())
    }
}

/// Reads one extended reply: zero or more value lines followed by `RPRT <code>`.
fn read_extended_reply(reader: &mut impl BufRead, command: &str) -> Result<Vec<String>, RigError> {
    let mut values = Vec::new();
    for _ in 0..MAX_REPLY_LINES {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|error| RigError::Io(error.to_string()))?;
        if read == 0 {
            return Err(RigError::ConnectionLost);
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == RESPONSE_OK {
            return Ok(values);
        }
        if let Some(code_text) = trimmed.strip_prefix(RESPONSE_PREFIX) {
            let code = code_text
                .trim()
                .parse::<i32>()
                .map_err(|_| RigError::UnexpectedReply(trimmed.to_string()))?;
            return Err(RigError::CommandRejected {
                command: command.into(),
                code,
            });
        }
        values.push(trimmed.to_string());
    }
    Err(RigError::UnexpectedReply(
        "reply did not end with RPRT".into(),
    ))
}

impl RigControl for RigctldClient {
    fn set_frequency_hz(&mut self, frequency_hz: u64) -> Result<(), RigError> {
        self.send_empty(&format!("\\set_freq {frequency_hz}"))
    }

    fn frequency_hz(&mut self) -> Result<u64, RigError> {
        let values = self.send_command("\\get_freq")?;
        let first = values
            .first()
            .ok_or_else(|| RigError::UnexpectedReply("empty get_freq reply".into()))?;
        first
            .trim()
            .parse::<u64>()
            .map_err(|_| RigError::UnexpectedReply(first.clone()))
    }

    fn set_mode(&mut self, mode: RigMode) -> Result<(), RigError> {
        let passband = match mode {
            RigMode::DataUpper | RigMode::DataLower => 2400,
            _ => 0,
        };
        self.send_empty(&format!("\\set_mode {} {passband}", mode.as_hamlib_token()))
    }

    fn mode(&mut self) -> Result<RigMode, RigError> {
        let values = self.send_command("\\get_mode")?;
        let first = values
            .first()
            .ok_or_else(|| RigError::UnexpectedReply("empty get_mode reply".into()))?;
        RigMode::from_hamlib_token(first).ok_or_else(|| RigError::ModeNotSupported(first.clone()))
    }

    fn set_ptt(&mut self, transmit: bool) -> Result<(), RigError> {
        self.send_empty(&format!("\\set_ptt {}", u8::from(transmit)))
    }
}

#[cfg(test)]
mod rigctld_tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn serve_once(replies: &'static str) -> (String, u16, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut command = String::new();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            reader.read_line(&mut command).unwrap();
            stream.write_all(replies.as_bytes()).unwrap();
            stream.flush().unwrap();
            command
        });
        ("127.0.0.1".into(), port, handle)
    }

    #[test]
    fn parses_ok_and_error_frames() {
        let mut ok = BufReader::new(b"14074000\nRPRT 0\n".as_slice());
        let values = read_extended_reply(&mut ok, "\\get_freq").unwrap();
        assert_eq!(values, vec!["14074000"]);

        let mut refused = BufReader::new(b"RPRT -8\n".as_slice());
        assert_eq!(
            read_extended_reply(&mut refused, "\\get_mode"),
            Err(RigError::CommandRejected {
                command: "\\get_mode".into(),
                code: -8
            })
        );

        let mut closed = BufReader::new(b"".as_slice());
        assert_eq!(
            read_extended_reply(&mut closed, "\\get_freq"),
            Err(RigError::ConnectionLost)
        );
    }

    #[test]
    fn set_frequency_sends_extended_command() {
        let (host, port, server) = serve_once("RPRT 0\n");
        let mut client = RigctldClient::connect(&host, port, Duration::from_secs(2)).unwrap();
        client.set_frequency_hz(14_074_000).unwrap();
        assert_eq!(server.join().unwrap(), "\\set_freq 14074000\n");
    }

    #[test]
    fn get_frequency_reads_hz() {
        let (host, port, server) = serve_once("21074000\nRPRT 0\n");
        let mut client = RigctldClient::connect(&host, port, Duration::from_secs(2)).unwrap();
        assert_eq!(client.frequency_hz().unwrap(), 21_074_000);
        assert_eq!(server.join().unwrap(), "\\get_freq\n");
    }

    #[test]
    fn mode_set_and_error_propagation() {
        let (host, port, server) = serve_once("RPRT 0\n");
        let mut client = RigctldClient::connect(&host, port, Duration::from_secs(2)).unwrap();
        client.set_mode(RigMode::DataUpper).unwrap();
        assert_eq!(server.join().unwrap(), "\\set_mode PKTUSB 2400\n");

        let (host, port, server) = serve_once("RPRT -1\n");
        let mut client = RigctldClient::connect(&host, port, Duration::from_secs(2)).unwrap();
        let error = client.set_ptt(true).unwrap_err();
        assert_eq!(
            error,
            RigError::CommandRejected {
                command: "\\set_ptt 1".into(),
                code: -1
            }
        );
        assert_eq!(server.join().unwrap(), "\\set_ptt 1\n");
    }

    #[test]
    fn unknown_mode_is_reported() {
        let (host, port, server) = serve_once("WEIRD-MODE\n0\nRPRT 0\n");
        let mut client = RigctldClient::connect(&host, port, Duration::from_secs(2)).unwrap();
        assert_eq!(
            client.mode(),
            Err(RigError::ModeNotSupported("WEIRD-MODE".into()))
        );
        server.join().unwrap();
    }
}
