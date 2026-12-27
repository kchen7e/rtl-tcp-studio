use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream},
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

const RTL_TCP_ADDRESS: &str = "127.0.0.1:1234";
const RTL_TCP_HEADER_BYTES: usize = 12;
const RTL_TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RTL_TCP_STARTUP_DELAY: Duration = Duration::from_secs(1);

/// Owns the `rtl_tcp` child process for one receiver worker.
pub struct RtlTcpProcess {
    child: Child,
}

impl RtlTcpProcess {
    pub fn start() -> io::Result<Self> {
        let _ = Command::new("killall")
            .args(["-9", "rtl_tcp"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        let child = Command::new("rtl_tcp")
            .args(["-a", "127.0.0.1", "-p", "1234"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        thread::sleep(RTL_TCP_STARTUP_DELAY);
        Ok(Self { child })
    }
}

impl Drop for RtlTcpProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Opens the rtl_tcp stream and consumes its 12-byte device header.
pub fn connect() -> Result<TcpStream, String> {
    let address: SocketAddr = RTL_TCP_ADDRESS
        .parse()
        .map_err(|error| format!("invalid rtl_tcp address: {error}"))?;
    let mut stream = TcpStream::connect_timeout(&address, RTL_TCP_CONNECT_TIMEOUT)
        .map_err(|error| format!("could not connect to rtl_tcp: {error}"))?;

    let mut header = [0_u8; RTL_TCP_HEADER_BYTES];
    stream
        .read_exact(&mut header)
        .map_err(|error| format!("could not read the rtl_tcp header: {error}"))?;
    Ok(stream)
}

pub fn send_command(stream: &mut TcpStream, command: u8, value: u32) -> io::Result<()> {
    let mut packet = [0_u8; 5];
    packet[0] = command;
    packet[1..].copy_from_slice(&value.to_be_bytes());
    stream.write_all(&packet)
}

pub fn set_sample_rate(stream: &mut TcpStream, sample_rate_hz: u32) -> Result<(), String> {
    send_command(stream, 0x02, sample_rate_hz)
        .map_err(|error| format!("could not set the sample rate: {error}"))
}

pub fn set_frequency(stream: &mut TcpStream, frequency_hz: u32) -> Result<(), String> {
    send_command(stream, 0x01, frequency_hz)
        .map_err(|error| format!("could not set the frequency: {error}"))
}

pub fn set_tuner_gain(stream: &mut TcpStream, gain_tenths_db: Option<u16>) -> Result<(), String> {
    if let Some(gain) = gain_tenths_db {
        send_command(stream, 0x03, 1)
            .map_err(|error| format!("could not select manual gain: {error}"))?;
        send_command(stream, 0x04, u32::from(gain))
            .map_err(|error| format!("could not set the tuner gain: {error}"))?;
    } else {
        send_command(stream, 0x03, 0)
            .map_err(|error| format!("could not select automatic gain: {error}"))?;
    }
    Ok(())
}
