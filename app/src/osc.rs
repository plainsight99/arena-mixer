//! OSC over UDP. Incoming messages go to the interface as the `osc-message` event; `osc_send`
//! sends messages to the configured target. Both directions start switched off.

use rosc::{OscMessage, OscPacket, OscType};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

/// One OSC message, as sent by the interface and as carried by the `osc-message` event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OscOut {
    pub address: String,
    #[serde(default)]
    pub args: Vec<Value>,
}

/// JSON value to OSC argument. Whole numbers become Int (Long when too big for 32 bits), other
/// numbers Float. Null, arrays and objects have no OSC form here.
fn json_to_osc(v: &Value) -> Option<OscType> {
    match v {
        Value::Bool(b) => Some(OscType::Bool(*b)),
        Value::String(s) => Some(OscType::String(s.clone())),
        Value::Number(n) => Some(match n.as_i64() {
            Some(i) => i32::try_from(i).map(OscType::Int).unwrap_or(OscType::Long(i)),
            None => OscType::Float(n.as_f64()? as f32),
        }),
        _ => None,
    }
}

/// OSC argument to JSON value. Types other than numbers, strings and booleans are skipped.
fn osc_to_json(a: &OscType) -> Option<Value> {
    match a {
        OscType::Int(i) => Some(Value::from(*i)),
        OscType::Long(i) => Some(Value::from(*i)),
        OscType::Float(f) => serde_json::Number::from_f64(*f as f64).map(Value::Number),
        OscType::Double(f) => serde_json::Number::from_f64(*f).map(Value::Number),
        OscType::String(s) => Some(Value::String(s.clone())),
        OscType::Bool(b) => Some(Value::Bool(*b)),
        _ => None,
    }
}

fn encode(address: &str, args: &[Value]) -> Result<Vec<u8>, String> {
    let msg = OscMessage { addr: address.to_string(), args: args.iter().filter_map(json_to_osc).collect() };
    rosc::encoder::encode(&OscPacket::Message(msg)).map_err(|e| e.to_string())
}

/// Hand every message in a packet to the sink, opening bundles.
fn deliver(packet: OscPacket, sink: &impl Fn(String, Vec<Value>)) {
    match packet {
        OscPacket::Message(m) => sink(m.addr, m.args.iter().filter_map(osc_to_json).collect()),
        OscPacket::Bundle(b) => b.content.into_iter().for_each(|p| deliver(p, sink)),
    }
}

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

/// Listen on `0.0.0.0:port` (0 picks a free port) and call `sink(address, args)` per message.
pub fn start_listener<F>(port: u16, sink: F) -> Result<Listener, String>
where
    F: Fn(String, Vec<Value>) + Send + 'static,
{
    let socket = UdpSocket::bind(("0.0.0.0", port)).map_err(|e| format!("OSC port {port}: {e}"))?;
    socket.set_read_timeout(Some(Duration::from_millis(50))).map_err(|e| e.to_string())?;
    let port = socket.local_addr().map_err(|e| e.to_string())?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::spawn(move || {
        let mut buf = [0u8; 65536];
        while !flag.load(Ordering::Relaxed) {
            // A timeout just loops round to look at the stop flag again.
            let Ok((n, _)) = socket.recv_from(&mut buf) else { continue };
            if let Ok((_, packet)) = rosc::decoder::decode_udp(&buf[..n]) {
                deliver(packet, &sink);
            }
        }
    });
    Ok(Listener { stop, thread: Some(thread), port })
}

/// Where messages are sent.
pub struct Output {
    socket: UdpSocket,
    target: SocketAddr,
}

impl Output {
    pub fn new(host: &str, port: u16) -> Result<Self, String> {
        let host = if host.trim().is_empty() { "127.0.0.1" } else { host.trim() };
        let target = (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("OSC target {host}:{port}: {e}"))?
            .find(SocketAddr::is_ipv4)
            .ok_or_else(|| format!("OSC target {host}: no IPv4 address"))?;
        Ok(Output { socket: UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?, target })
    }

    pub fn send(&self, messages: &[OscOut]) -> Result<(), String> {
        for m in messages {
            self.socket.send_to(&encode(&m.address, &m.args)?, self.target).map_err(|e| format!("OSC to {}: {e}", self.target))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosc::OscBundle;
    use serde_json::json;
    use std::sync::mpsc;

    #[test]
    fn json_to_osc_types() {
        assert_eq!(json_to_osc(&json!(3)), Some(OscType::Int(3)));
        assert_eq!(json_to_osc(&json!(-1)), Some(OscType::Int(-1)));
        assert_eq!(json_to_osc(&json!(5_000_000_000i64)), Some(OscType::Long(5_000_000_000)));
        assert_eq!(json_to_osc(&json!(0.5)), Some(OscType::Float(0.5)));
        assert_eq!(json_to_osc(&json!("hi")), Some(OscType::String("hi".into())));
        assert_eq!(json_to_osc(&json!(true)), Some(OscType::Bool(true)));
        assert_eq!(json_to_osc(&json!(null)), None);
        assert_eq!(json_to_osc(&json!([1])), None);
    }

    #[test]
    fn osc_to_json_types() {
        assert_eq!(osc_to_json(&OscType::Int(7)), Some(json!(7)));
        assert_eq!(osc_to_json(&OscType::Long(9)), Some(json!(9)));
        assert_eq!(osc_to_json(&OscType::Float(0.25)), Some(json!(0.25)));
        assert_eq!(osc_to_json(&OscType::Double(0.125)), Some(json!(0.125)));
        assert_eq!(osc_to_json(&OscType::String("a".into())), Some(json!("a")));
        assert_eq!(osc_to_json(&OscType::Bool(false)), Some(json!(false)));
        assert_eq!(osc_to_json(&OscType::Nil), None);
        assert_eq!(osc_to_json(&OscType::Float(f32::NAN)), None);
    }

    #[test]
    fn encode_decode_round_trip() {
        let args = vec![json!(1), json!(0.5), json!("clip"), json!(true), json!(null)];
        let bytes = encode("/composition/layers/1/clips/2/connect", &args).unwrap();
        let (_, packet) = rosc::decoder::decode_udp(&bytes).unwrap();
        let (tx, rx) = mpsc::channel();
        deliver(packet, &move |a, v| tx.send((a, v)).unwrap());
        let (address, back) = rx.recv().unwrap();
        assert_eq!(address, "/composition/layers/1/clips/2/connect");
        assert_eq!(back, vec![json!(1), json!(0.5), json!("clip"), json!(true)]); // null is dropped
    }

    fn recv(rx: &mpsc::Receiver<(String, Vec<Value>)>) -> (String, Vec<Value>) {
        rx.recv_timeout(Duration::from_secs(2)).expect("no OSC message arrived")
    }

    #[test]
    fn loopback_messages_and_bundles_arrive() {
        let (tx, rx) = mpsc::channel();
        let listener = start_listener(0, move |a, v| tx.send((a, v)).unwrap()).unwrap();
        let to = ("127.0.0.1", listener.port);
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();

        sender.send_to(&encode("/composition/master", &[json!(0.75)]).unwrap(), to).unwrap();
        assert_eq!(recv(&rx), ("/composition/master".to_string(), vec![json!(0.75)]));

        let msg = |addr: &str, v: i32| {
            OscPacket::Message(OscMessage { addr: addr.into(), args: vec![OscType::Int(v)] })
        };
        let inner = OscPacket::Bundle(OscBundle { timetag: (0, 1).into(), content: vec![msg("/b", 2)] });
        let bundle = OscPacket::Bundle(OscBundle { timetag: (0, 1).into(), content: vec![msg("/a", 1), inner] });
        sender.send_to(&rosc::encoder::encode(&bundle).unwrap(), to).unwrap();
        assert_eq!(recv(&rx), ("/a".to_string(), vec![json!(1)]));
        assert_eq!(recv(&rx), ("/b".to_string(), vec![json!(2)]));

        // Garbage is ignored and the listener keeps going.
        sender.send_to(b"not osc", to).unwrap();
        sender.send_to(&encode("/after", &[]).unwrap(), to).unwrap();
        assert_eq!(recv(&rx), ("/after".to_string(), vec![]));
    }

    #[test]
    fn same_port_can_be_bound_again_after_stop() {
        let first = start_listener(0, |_, _| {}).unwrap();
        let port = first.port;
        drop(first);
        let (tx, rx) = mpsc::channel();
        let _second = start_listener(port, move |a, v| tx.send((a, v)).unwrap()).unwrap();
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        sender.send_to(&encode("/again", &[json!(1)]).unwrap(), ("127.0.0.1", port)).unwrap();
        assert_eq!(recv(&rx), ("/again".to_string(), vec![json!(1)]));
    }
}
