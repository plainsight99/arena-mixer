//! Art-Net DMX over UDP port 6454. Incoming ArtDmx for one universe goes to the interface as the
//! `dmx-input` event (changed channels only); `artnet_send` sends ArtDmx frames to the configured
//! target. ArtPoll is answered so lighting desks can see the app. Both directions start off.

use serde::Deserialize;
use socket2::{Domain, Protocol, Socket, Type};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

pub const ARTNET_PORT: u16 = 6454;
const ID: &[u8; 8] = b"Art-Net\0";
const OP_POLL: u16 = 0x2000;
const OP_POLL_REPLY: u16 = 0x2100;
const OP_DMX: u16 = 0x5000;
const PROT_VER: u16 = 14;
const POLL_REPLY_LEN: usize = 239;
const SHORT_NAME: &str = "Arena Mixer";
const LONG_NAME: &str = "Arena Mixer video mixer";

/// One universe of DMX to send. `universe` is the 15-bit port address (net<<8 | subnet<<4 | universe).
#[derive(Clone, Debug, Deserialize)]
pub struct DmxFrame {
    pub universe: u16,
    pub data: Vec<u8>,
}

/// A decoded ArtDmx packet.
#[derive(Debug, PartialEq)]
struct ArtDmx<'a> {
    sequence: u8,
    physical: u8,
    universe: u16,
    data: &'a [u8],
}

/// The OpCode of an Art-Net packet, or None if it isn't one.
fn opcode(packet: &[u8]) -> Option<u16> {
    (packet.len() >= 10 && &packet[..8] == ID).then(|| u16::from_le_bytes([packet[8], packet[9]]))
}

/// Build an ArtDmx packet. Data is cut at 512 bytes and padded to an even length of at least 2,
/// as the protocol asks.
fn encode_dmx(sequence: u8, physical: u8, universe: u16, data: &[u8]) -> Vec<u8> {
    let data = &data[..data.len().min(512)];
    let len = (data.len() + 1).max(2) & !1;
    let mut p = Vec::with_capacity(18 + len);
    p.extend_from_slice(ID);
    p.extend_from_slice(&OP_DMX.to_le_bytes());
    p.extend_from_slice(&PROT_VER.to_be_bytes());
    p.push(sequence);
    p.push(physical);
    p.push(universe as u8); // SubUni
    p.push((universe >> 8) as u8 & 0x7f); // Net
    p.extend_from_slice(&(len as u16).to_be_bytes());
    p.extend_from_slice(data);
    p.resize(18 + len, 0);
    p
}

fn decode_dmx(packet: &[u8]) -> Option<ArtDmx<'_>> {
    if opcode(packet)? != OP_DMX || packet.len() < 18 {
        return None;
    }
    let len = (u16::from_be_bytes([packet[16], packet[17]]) as usize).min(512);
    Some(ArtDmx {
        sequence: packet[12],
        physical: packet[13],
        universe: u16::from_le_bytes([packet[14], packet[15] & 0x7f]),
        data: packet.get(18..18 + len)?,
    })
}

/// A minimal ArtPollReply: one DMX port that takes data from the network on `universe`.
fn encode_poll_reply(ip: Ipv4Addr, universe: u16) -> Vec<u8> {
    let mut p = vec![0u8; POLL_REPLY_LEN];
    p[..8].copy_from_slice(ID);
    p[8..10].copy_from_slice(&OP_POLL_REPLY.to_le_bytes());
    p[10..14].copy_from_slice(&ip.octets());
    p[14..16].copy_from_slice(&ARTNET_PORT.to_le_bytes());
    p[18] = (universe >> 8) as u8 & 0x7f; // NetSwitch
    p[19] = (universe >> 4) as u8 & 0x0f; // SubSwitch
    p[20] = 0x00; // Oem hi: OemUnknown 0x00ff
    p[21] = 0xff;
    p[24] = 0xf0; // ESTA manufacturer 0x7ff0 (prototyping), low byte first
    p[25] = 0x7f;
    p[26..26 + SHORT_NAME.len()].copy_from_slice(SHORT_NAME.as_bytes());
    p[44..44 + LONG_NAME.len()].copy_from_slice(LONG_NAME.as_bytes());
    let report = b"#0001 [0000] Arena Mixer ready";
    p[108..108 + report.len()].copy_from_slice(report);
    p[173] = 1; // NumPorts lo
    p[174] = 0x80; // PortTypes[0]: DMX512, can output data from the network
    p[182] = 0x80; // GoodOutput[0]: data is being transmitted
    p[190] = universe as u8 & 0x0f; // SwOut[0]
    p[200] = 0x00; // Style: StNode
    p[207..211].copy_from_slice(&ip.octets()); // BindIp
    p[211] = 1; // BindIndex
    p[212] = 0x08; // Status2: 15-bit port addresses
    p
}

/// Copy new values into `last` and return the channels that changed.
fn diff(last: &mut [u8; 512], data: &[u8]) -> Vec<(u16, u8)> {
    let mut changes = Vec::new();
    for (ch, (old, new)) in last.iter_mut().zip(data).enumerate() {
        if old != new {
            *old = *new;
            changes.push((ch as u16, *new));
        }
    }
    changes
}

/// The address this machine uses to reach `peer`, for the ArtPollReply.
fn local_ip_towards(peer: SocketAddr) -> Ipv4Addr {
    let ip = UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect(peer).and_then(|_| s.local_addr()))
        .map(|a| a.ip());
    match ip {
        Ok(IpAddr::V4(v4)) => v4,
        _ => Ipv4Addr::UNSPECIFIED,
    }
}

/// Source port of our own output socket, so the listener can ignore what the app itself sends
/// (broadcast output comes straight back in). 0 = no output socket.
static OUT_PORT: AtomicU16 = AtomicU16::new(0);

/// A running listener thread. Dropping it stops the thread and frees the port.
pub struct Listener {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    #[cfg_attr(not(test), allow(dead_code))]
    port: u16,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Listen on `0.0.0.0:port` (0 picks a free port; Art-Net itself is 6454) and call
/// `sink(universe, changes)` whenever channels of `universe` change. Answers ArtPoll.
pub fn start_listener<F>(port: u16, universe: u16, sink: F) -> Result<Listener, String>
where
    F: Fn(u16, Vec<(u16, u8)>) + Send + 'static,
{
    let universe = universe & 0x7fff;
    let err = |e: std::io::Error| format!("Art-Net port {port}: {e}");
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).map_err(err)?;
    // Shared with other Art-Net software on this machine.
    socket.set_reuse_address(true).map_err(err)?;
    #[cfg(unix)]
    socket.set_reuse_port(true).map_err(err)?;
    socket.set_broadcast(true).map_err(err)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into()).map_err(err)?;
    let socket: UdpSocket = socket.into();
    socket.set_read_timeout(Some(Duration::from_millis(50))).map_err(err)?;
    let port = socket.local_addr().map_err(err)?.port();

    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::spawn(move || {
        let mut buf = [0u8; 1024];
        let mut last = [0u8; 512];
        while !flag.load(Ordering::Relaxed) {
            // A timeout just loops round to look at the stop flag again.
            let Ok((n, from)) = socket.recv_from(&mut buf) else { continue };
            let packet = &buf[..n];
            match opcode(packet) {
                Some(OP_POLL) => {
                    let _ = socket.send_to(&encode_poll_reply(local_ip_towards(from), universe), from);
                }
                Some(OP_DMX) => {
                    let ours = OUT_PORT.load(Ordering::Relaxed);
                    if ours != 0 && from.port() == ours {
                        continue;
                    }
                    let Some(dmx) = decode_dmx(packet) else { continue };
                    if dmx.universe != universe {
                        continue;
                    }
                    let changes = diff(&mut last, dmx.data);
                    if !changes.is_empty() {
                        sink(universe, changes);
                    }
                }
                _ => {}
            }
        }
    });
    Ok(Listener { stop, thread: Some(thread), port })
}

/// The sending side: a broadcast-capable socket, where to send, and a sequence counter per universe.
pub struct Output {
    socket: UdpSocket,
    target: SocketAddr,
    sequences: HashMap<u16, u8>,
}

impl Output {
    pub fn new(host: &str, port: u16) -> Result<Self, String> {
        let host = if host.trim().is_empty() { "255.255.255.255" } else { host.trim() };
        let target = (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("Art-Net target {host}: {e}"))?
            .find(SocketAddr::is_ipv4)
            .ok_or_else(|| format!("Art-Net target {host}: no IPv4 address"))?;
        let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
        socket.set_broadcast(true).map_err(|e| e.to_string())?;
        OUT_PORT.store(socket.local_addr().map_err(|e| e.to_string())?.port(), Ordering::Relaxed);
        Ok(Self { socket, target, sequences: HashMap::new() })
    }

    pub fn send(&mut self, frames: &[DmxFrame]) -> Result<(), String> {
        for f in frames {
            let universe = f.universe & 0x7fff;
            // Sequence runs 1..=255; 0 would tell receivers to ignore ordering.
            let seq = self.sequences.entry(universe).or_insert(0);
            *seq = if *seq == 255 { 1 } else { *seq + 1 };
            self.socket
                .send_to(&encode_dmx(*seq, 0, universe, &f.data), self.target)
                .map_err(|e| format!("Art-Net send to {}: {e}", self.target))?;
        }
        Ok(())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        OUT_PORT.store(0, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn dmx_packet_layout() {
        let p = encode_dmx(7, 2, 0x1234, &[10, 20, 30]);
        assert_eq!(&p[..8], b"Art-Net\0");
        assert_eq!(&p[8..10], &[0x00, 0x50]); // OpCode 0x5000, low byte first
        assert_eq!(&p[10..12], &[0, 14]); // ProtVer
        assert_eq!(&p[12..16], &[7, 2, 0x34, 0x12]); // sequence, physical, SubUni, Net
        assert_eq!(&p[16..18], &[0, 4]); // length, high byte first, padded to even
        assert_eq!(&p[18..], &[10, 20, 30, 0]);
    }

    #[test]
    fn dmx_round_trip() {
        let data: Vec<u8> = (0..512).map(|i| (i % 256) as u8).collect();
        let p = encode_dmx(200, 1, 0x7fff, &data);
        assert_eq!(p.len(), 18 + 512);
        assert_eq!(&p[16..18], &[2, 0]);
        let d = decode_dmx(&p).unwrap();
        assert_eq!(d, ArtDmx { sequence: 200, physical: 1, universe: 0x7fff, data: &data });
    }

    #[test]
    fn dmx_encode_limits_length() {
        assert_eq!(decode_dmx(&encode_dmx(1, 0, 0, &[0u8; 600])).unwrap().data.len(), 512);
        assert_eq!(decode_dmx(&encode_dmx(1, 0, 0, &[])).unwrap().data, &[0, 0]);
    }

    #[test]
    fn decode_rejects_bad_packets() {
        let good = encode_dmx(1, 0, 3, &[1, 2]);
        assert!(decode_dmx(&good).is_some());
        assert!(decode_dmx(&good[..19]).is_none()); // shorter than its length field says
        assert!(decode_dmx(&good[..12]).is_none());
        let mut wrong_id = good.clone();
        wrong_id[0] = b'X';
        assert!(decode_dmx(&wrong_id).is_none());
        let mut poll = good.clone();
        poll[8..10].copy_from_slice(&OP_POLL.to_le_bytes());
        assert!(decode_dmx(&poll).is_none());
        assert_eq!(opcode(&poll), Some(OP_POLL));
    }

    #[test]
    fn change_detection() {
        let mut last = [0u8; 512];
        assert_eq!(diff(&mut last, &[0, 5, 0, 9]), vec![(1, 5), (3, 9)]);
        assert_eq!(diff(&mut last, &[0, 5, 0, 9]), vec![]);
        assert_eq!(diff(&mut last, &[1, 5]), vec![(0, 1)]); // a short packet leaves the rest alone
        assert_eq!(last[3], 9);
        assert_eq!(diff(&mut last, &[1, 5, 0, 0]), vec![(3, 0)]);
        let mut full = [0u8; 512];
        full[511] = 255;
        assert_eq!(diff(&mut last, &full), vec![(0, 0), (1, 0), (511, 255)]);
    }

    #[test]
    fn poll_reply_shape() {
        let p = encode_poll_reply(Ipv4Addr::new(192, 168, 1, 20), 0x0123);
        assert_eq!(p.len(), 239);
        assert_eq!(&p[..8], b"Art-Net\0");
        assert_eq!(&p[8..10], &[0x00, 0x21]); // OpCode 0x2100, low byte first
        assert_eq!(&p[10..14], &[192, 168, 1, 20]);
        assert_eq!(&p[14..16], &[0x36, 0x19]); // port 6454, low byte first
        assert_eq!((p[18], p[19], p[190]), (0x01, 0x02, 0x03)); // net, subnet, universe
        assert_eq!(&p[26..37], b"Arena Mixer");
        assert!(p[37..44].iter().all(|&b| b == 0)); // short name is null-terminated in 18 bytes
        assert!(p[44..108].starts_with(b"Arena Mixer"));
        assert_eq!(p[107], 0);
        assert_eq!((p[172], p[173]), (0, 1)); // one port
        assert_eq!(p[174], 0x80);
        assert_eq!(&p[207..211], &[192, 168, 1, 20]);
    }

    fn recv(rx: &mpsc::Receiver<(u16, Vec<(u16, u8)>)>) -> (u16, Vec<(u16, u8)>) {
        rx.recv_timeout(Duration::from_secs(2)).expect("no DMX arrived")
    }

    #[test]
    fn loopback_input_changes_and_poll_reply() {
        let (tx, rx) = mpsc::channel();
        let listener = start_listener(0, 5, move |u, c| tx.send((u, c)).unwrap()).unwrap();
        let to = ("127.0.0.1", listener.port);
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        sender.set_read_timeout(Some(Duration::from_secs(2))).unwrap();

        sender.send_to(&encode_dmx(1, 0, 5, &[0, 255, 0, 128]), to).unwrap();
        assert_eq!(recv(&rx), (5, vec![(1, 255), (3, 128)]));

        // Another universe and an unchanged frame are both ignored; the next change comes through.
        sender.send_to(&encode_dmx(1, 0, 6, &[9, 9, 9, 9]), to).unwrap();
        sender.send_to(&encode_dmx(2, 0, 5, &[0, 255, 0, 128]), to).unwrap();
        sender.send_to(&encode_dmx(3, 0, 5, &[0, 255, 7, 128]), to).unwrap();
        assert_eq!(recv(&rx), (5, vec![(2, 7)]));

        // ArtPoll gets an ArtPollReply back.
        let mut poll = Vec::from(*ID);
        poll.extend_from_slice(&OP_POLL.to_le_bytes());
        poll.extend_from_slice(&[0, 14, 0, 0]);
        sender.send_to(&poll, to).unwrap();
        let mut buf = [0u8; 512];
        let (n, _) = sender.recv_from(&mut buf).unwrap();
        assert_eq!(n, 239);
        assert_eq!(opcode(&buf[..n]), Some(OP_POLL_REPLY));
        assert_eq!(&buf[10..14], &[127, 0, 0, 1]);
        assert_eq!(&buf[26..37], b"Arena Mixer");
    }

    #[test]
    fn loopback_output_counts_sequence_per_universe() {
        let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
        receiver.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut out = Output::new("127.0.0.1", receiver.local_addr().unwrap().port()).unwrap();
        let frame = |universe, data: &[u8]| DmxFrame { universe, data: data.to_vec() };
        out.send(&[frame(1, &[1, 2]), frame(2, &[3, 4]), frame(1, &[5, 6])]).unwrap();

        let mut buf = [0u8; 600];
        let mut got = Vec::new();
        for _ in 0..3 {
            let (n, _) = receiver.recv_from(&mut buf).unwrap();
            let d = decode_dmx(&buf[..n]).unwrap();
            got.push((d.universe, d.sequence, d.data.to_vec()));
        }
        assert_eq!(got, vec![(1, 1, vec![1, 2]), (2, 1, vec![3, 4]), (1, 2, vec![5, 6])]);

        // The counter wraps from 255 to 1, never 0.
        out.sequences.insert(1, 255);
        out.send(&[frame(1, &[0, 0])]).unwrap();
        let (n, _) = receiver.recv_from(&mut buf).unwrap();
        assert_eq!(decode_dmx(&buf[..n]).unwrap().sequence, 1);
    }

    #[test]
    fn same_port_can_be_bound_again_after_stop() {
        let first = start_listener(0, 0, |_, _| {}).unwrap();
        let port = first.port;
        drop(first);
        let (tx, rx) = mpsc::channel();
        let _second = start_listener(port, 0, move |u, c| tx.send((u, c)).unwrap()).unwrap();
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        sender.send_to(&encode_dmx(1, 0, 0, &[42, 0]), ("127.0.0.1", port)).unwrap();
        assert_eq!(recv(&rx), (0, vec![(0, 42)]));
    }
}
