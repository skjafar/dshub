//! The rules of datastream library 0.5.1.0, with the Python emulator. The
//! spec `datastream-0-5-1` gives the finding (F) of each test.
//! `docs/specs/scripts/library_rules.sh` runs all of them in an isolated
//! network.
use dshub_core::{
    model::{default_profiles, Preferences, Space},
    session::{control_interface_name, Action, OutcomeStatus, Session},
    types::Ports,
};
use std::{
    io::{Read, Write},
    net::{TcpListener, UdpSocket},
    process::{Child, Command, Stdio},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

const TCP: &str = "127.0.0.1:22009";
const UDP: &str = "127.0.0.1:22011";

/// The emulator. One test at a time has the ports.
struct Device(Child, #[allow(dead_code)] MutexGuard<'static, ()>);
impl Device {
    fn start(options: &[&str]) -> Self {
        Self::on(UDP, options)
    }
    /// `udp` is the address of the UDP port.
    fn on(udp: &str, options: &[&str]) -> Self {
        static PORTS: Mutex<()> = Mutex::new(());
        let guard = PORTS.lock().unwrap_or_else(|e| e.into_inner());
        let emulator = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../emulator/dshub_emulator.py"
        );
        let child = Command::new("python3")
            .args(["-u", emulator, "--library", "0.5"])
            .args(options)
            .stdout(Stdio::null())
            .spawn()
            .expect("Python emulator");
        let device = Device(child, guard);
        let end = Instant::now() + Duration::from_secs(5);
        while request_to(udp, [6, 2, 0]).is_none() {
            assert!(Instant::now() < end, "the emulator does not reply");
            std::thread::sleep(Duration::from_millis(50));
        }
        // The emulator opens its TCP port after its UDP port.
        std::thread::sleep(Duration::from_millis(300));
        device
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// One request from a different UDP client: the status and the value.
fn request(packet: [i32; 3]) -> Option<(i16, i32)> {
    request_to(UDP, packet)
}
fn request_to(device: &str, [kind, address, value]: [i32; 3]) -> Option<(i16, i32)> {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.connect(device).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let mut packet = [0u8; 8];
    packet[..2].copy_from_slice(&(kind as u16).to_le_bytes());
    packet[2..4].copy_from_slice(&(address as u16).to_le_bytes());
    packet[4..].copy_from_slice(&value.to_le_bytes());
    socket.send(&packet).ok()?;
    let mut reply = [0u8; 8];
    socket.recv(&mut reply).ok()?;
    Some((
        i16::from_le_bytes([reply[0], reply[1]]),
        i32::from_le_bytes(reply[4..].try_into().unwrap()),
    ))
}

/// The value of CONTROL_INTERFACE in the device.
fn owner() -> i32 {
    request([6, 2, 0]).expect("a reply").1
}

/// A session, and what it showed since the start.
struct Client {
    session: Session,
    connected: usize,
    held: bool,
    up: bool,
}
impl Client {
    fn new() -> Self {
        Client {
            session: Session::new(),
            connected: 0,
            held: false,
            up: false,
        }
    }
    fn connect(address: &str, udp: bool) -> Self {
        let mut client = Self::new();
        client.session.connect_to(address, udp);
        client.until(5., |c| c.session.connected());
        client
    }
    fn step(&mut self) {
        self.session
            .drain(&default_profiles()[1], &Preferences::default());
        let up = self.session.connected();
        self.connected += usize::from(up && !self.up);
        self.up = up;
        self.held |= self.session.controlled();
        std::thread::sleep(Duration::from_millis(5));
    }
    fn run(&mut self, seconds: f64) {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        while Instant::now() < end {
            self.step();
        }
    }
    fn until(&mut self, seconds: f64, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        while !done(self) {
            assert!(Instant::now() < end, "no result: {}", self.text());
            self.step();
        }
    }
    fn take_control(&mut self) {
        self.session.send(Action::Control);
        self.until(3., |c| c.session.controlled());
        // The heartbeat confirms the owner.
        self.run(1.2);
        assert!(self.session.controlled(), "{}", self.text());
    }
    /// How many times a message with this text came.
    fn messages(&self, part: &str) -> usize {
        let toasts = self.session.toasts.iter();
        let found = toasts.filter(|t| t.text.contains(part));
        found.map(|t| t.count).sum()
    }
    /// All log lines and messages.
    fn text(&self) -> String {
        let logs = self.session.logs.iter().map(|l| l.message.clone());
        let toasts = self.session.toasts.iter().map(|t| t.text.clone());
        logs.chain(toasts).collect::<Vec<_>>().join("\n")
    }
}

/// F1. The scan does not use the loopback interface.
#[test]
#[ignore = "sends a broadcast: run it only in an isolated network"]
fn the_scan_finds_a_device_on_the_new_port() {
    let _device = Device::start(&[]);
    let mut client = Client::new();
    client.session.scan();
    client.run(5.5);
    let devices = client.session.devices.iter();
    let ports: Vec<_> = devices.map(|d| (d.tcp_port, d.udp_port)).collect();
    assert_eq!(ports, [(22009, 22011)]);
}

/// F11. The firewall drops a reply from an address that got no request. The
/// reply to a broadcast is such a reply.
#[test]
#[ignore = "changes the firewall: run it only in an isolated network"]
fn a_scan_of_each_address_finds_a_device_behind_a_firewall() {
    if std::env::var_os("DSHUB_ISOLATED_NETWORK").is_none() {
        return;
    }
    let rules = "table inet t { chain i { type filter hook input priority 0; policy drop; \
                 ct state established,related accept; udp dport 22011 accept; }; }";
    let done = Command::new("nft").arg(rules).status().unwrap();
    assert!(done.success());
    let _device = Device::start(&[]);
    let mut client = Client::new();
    client.session.scan();
    client.run(5.5);
    assert!(
        client.session.devices.is_empty(),
        "the firewall has no effect"
    );
    let networks = client.session.unanswered.clone().unwrap();
    assert_eq!(networks.len(), 1, "{networks:?}");
    assert_eq!(networks[0].to_string(), "d0 10.9.0.0/24");
    let start = Instant::now();
    client.session.scan_network(networks[0].clone());
    assert!(client.session.unanswered.is_none());
    client.until(8., |c| !c.session.scanning);
    assert!(start.elapsed() > Duration::from_secs(3));
    let found = client.session.devices.iter();
    let found: Vec<_> = found.map(|d| (d.ip_address.as_str(), d.udp_port)).collect();
    assert_eq!(found, [("10.9.0.1", 22011)]);
}

/// F2
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn an_address_with_no_port_uses_the_new_ports() {
    let _device = Device::start(&["--local"]);
    for udp in [false, true] {
        Client::connect("127.0.0.1", udp);
    }
}

/// T1 to T3 with a device that has its own ports.
#[test]
#[ignore = "sends a broadcast: run it only in an isolated network"]
fn the_user_can_change_the_default_ports() {
    let _device = Device::on(
        "127.0.0.1:23011",
        &["--tcp-port", "23009", "--udp-port", "23011"],
    );
    let mut client = Client::new();
    client.session.scan();
    client.run(5.5);
    assert!(client.session.devices.is_empty());
    client.session.ports = Ports {
        tcp: 23009,
        udp: 23011,
        ..Ports::default()
    };
    client.session.scan();
    client.run(5.5);
    assert_eq!(client.session.devices.len(), 1);
    // The next start of DSHub: the scan did not find the device yet.
    let device = client.session.devices[0].clone();
    for ports in [client.session.ports, Ports::default()] {
        for udp in [false, true] {
            client.session.ports = ports;
            let stored = client.session.stored_address(&device, udp);
            let mut next = Client::new();
            next.session.ports = ports;
            next.session.connect_to(&stored, udp);
            next.until(5., |c| c.session.connected());
            next.session.send(Action::Disconnect);
            next.run(0.3);
        }
    }
}

/// T2, R5
#[test]
fn a_failed_connection_on_the_default_port_gives_a_hint() {
    // A TCP port of this computer with no listener refuses at once. A UDP
    // device that does not reply needs the full time.
    let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let start = Instant::now();
    for udp in [false, true] {
        for default in [true, false] {
            let mut client = Client::new();
            if default {
                client.session.ports = Ports {
                    tcp: port,
                    udp: port,
                    ..Ports::default()
                };
            }
            client.session.connect_to(&format!("127.0.0.1:{port}"), udp);
            client.until(5., |c| !c.session.toasts.is_empty());
            let text = client.text();
            let hint = text.contains(&format!("default port {port}"));
            assert_eq!(hint, default, "{text}");
        }
    }
    assert!(start.elapsed() < Duration::from_secs(10));
}

/// F3
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn a_refused_take_control_never_shows_as_held() {
    let _device = Device::start(&["--local", "--refuse-control"]);
    let mut client = Client::connect(TCP, false);
    client.session.send(Action::Control);
    client.run(1.5);
    assert!(!client.held, "{}", client.text());
}

/// F4
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn a_release_by_another_interface_is_not_a_take() {
    let _device = Device::start(&["--local"]);
    let mut client = Client::connect(TCP, false);
    client.take_control();
    assert_eq!(request([5, 0, 0]), Some((5, 0)));
    client.run(1.5);
    assert!(!client.session.controlled());
    let text = client.text();
    assert!(!text.contains("taken by no interface"), "{text}");
}

/// F4, T9
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn a_disconnect_releases_control() {
    let _device = Device::start(&["--local"]);
    for (address, udp) in [(TCP, false), (UDP, true)] {
        let mut client = Client::connect(address, udp);
        client.take_control();
        client.session.send(Action::Disconnect);
        client.run(0.5);
        assert_eq!(owner(), 0, "{address}");
    }
}

/// F5, T10
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn a_second_tcp_client_never_shows_as_connected() {
    let _device = Device::start(&["--local"]);
    let mut first = Client::connect(TCP, false);
    let mut second = Client::new();
    second.session.connect_to(TCP, false);
    let end = Instant::now() + Duration::from_secs(30);
    while Instant::now() < end {
        first.step();
        second.step();
    }
    assert_eq!(first.connected, 1);
    assert!(first.session.connected());
    assert_eq!(second.connected, 0, "{}", second.text());
    assert_eq!(second.messages("another client"), 1, "{}", second.text());
    // The attempt stopped, and the port is not the problem.
    assert!(!second.session.busy && second.session.connection.is_none());
    assert_eq!(second.messages("default port"), 0, "{}", second.text());
}

/// F6, T12
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn a_refused_value_shows_its_reason() {
    let _device = Device::start(&["--local"]);
    let mut client = Client::connect(TCP, false);
    client.take_control();
    client.session.send(Action::Write(Space::Register, 14, -1));
    client.run(0.5);
    let text = client.text();
    assert!(text.contains("status=-10 (VALUE_ERROR)"), "{text}");
    let outcome = &client.session.writes[&(Space::Register, 14)];
    assert_eq!(outcome.status, OutcomeStatus::Refused);
    assert_eq!(
        outcome.label(),
        "Refused: the device does not permit this value"
    );
}

/// A device that keeps its old connection for some time, closes each new one,
/// and then takes a client again.
#[test]
fn a_reconnect_continues_with_longer_delays() {
    const CLOSED: usize = 3;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let device = std::thread::spawn(move || {
        let mut times = vec![];
        for n in 0..CLOSED + 2 {
            let (mut client, _) = listener.accept().unwrap();
            times.push(Instant::now());
            if (1..=CLOSED).contains(&n) {
                continue;
            }
            let mut packet = [0u8; 8];
            let mut replies = 0;
            while client.read_exact(&mut packet).is_ok() {
                client
                    .write_all(&[1, 0, packet[2], packet[3], 0, 0, 0, 0])
                    .unwrap();
                replies += 1;
                if n == 0 && replies == 3 {
                    break;
                }
            }
        }
        times
    });
    let mut client = Client::connect(&address, false);
    client.until(5., |c| !c.session.connected());
    client.until(20., |c| c.session.connected());
    assert_eq!(client.connected, 2, "{}", client.text());
    assert_eq!(client.messages("another client"), 1, "{}", client.text());
    assert_eq!(client.messages("Take Control again"), 1);
    client.session.close();
    let times = device.join().unwrap();
    // The first interval contains the time of the good connection.
    let waits: Vec<_> = times.windows(2).skip(1).map(|t| t[1] - t[0]).collect();
    assert!(waits.windows(2).all(|w| w[1] > w[0]), "{waits:?}");
}

/// R14: a port that takes the connection and never replies.
#[test]
fn a_tcp_device_with_no_reply_never_shows_as_connected() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = Client::new();
    let address = listener.local_addr().unwrap().to_string();
    client.session.connect_to(&address, false);
    client.run(0.5);
    client.until(5., |c| !c.session.busy);
    assert_eq!(client.connected, 0, "{}", client.text());
    assert_eq!(client.messages("No reply"), 1, "{}", client.text());
}

/// T11
#[test]
#[ignore = "launches the Python emulator, and stops the network for 30 s"]
fn dshub_connects_again_after_30_s_without_a_network() {
    without_a_network(30.);
}
#[test]
#[ignore = "launches the Python emulator, and stops the network for 90 s"]
fn dshub_connects_again_after_90_s_without_a_network() {
    without_a_network(90.);
}
fn without_a_network(seconds: f64) {
    // `library_rules.sh` sets it. The network of the computer must not stop.
    assert!(
        std::env::var_os("DSHUB_ISOLATED_NETWORK").is_some(),
        "use docs/specs/scripts/library_rules.sh"
    );
    let network = |state: &str| {
        let ip = Command::new("ip")
            .args(["link", "set", "lo", state])
            .status();
        assert!(ip.unwrap().success());
    };
    let _device = Device::start(&["--local"]);
    let mut client = Client::connect(TCP, false);
    client.take_control();
    network("down");
    client.run(seconds);
    assert!(!client.session.connected());
    network("up");
    // At most 12 s between two attempts, and 4 s for one attempt.
    client.until(30., |c| c.session.connected());
    client.run(1.2);
    assert!(client.session.connected() && !client.session.controlled());
    assert_eq!(client.connected, 2, "{}", client.text());
    assert_eq!(client.messages("Take Control again"), 1);
    client.take_control();
}

/// F7
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn a_second_udp_client_holds_control_only_after_its_own_take() {
    let _device = Device::start(&["--local"]);
    let mut first = Client::connect(UDP, true);
    first.take_control();
    let mut second = Client::connect(UDP, true);
    second.run(1.5);
    assert!(!second.held);
}

/// F10
#[test]
fn the_control_panel_has_a_name() {
    assert_eq!(control_interface_name(103), "the control panel");
}

/// The options of a device with the rules before library 0.5, on the new ports.
const OLD: [&str; 7] = [
    "--local",
    "--library",
    "0.3",
    "--tcp-port",
    "22009",
    "--udp-port",
    "22011",
];

/// T5
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn control_can_be_taken_and_released_again() {
    let _device = Device::start(&["--local"]);
    for (address, udp, own) in [(TCP, false, 1), (UDP, true, 2)] {
        let mut client = Client::connect(address, udp);
        for value in [10, 20] {
            client.take_control();
            assert_eq!(owner(), own);
            client
                .session
                .send(Action::Write(Space::Register, 14, value));
            client.run(0.3);
            assert_eq!(request([1, 14, 0]), Some((1, value)));

            client.session.release_control();
            assert!(client.session.confirm.is_none(), "it asks only for others");
            // A write is not possible from the click on, not from the reply on.
            client.session.send(Action::Write(Space::Register, 14, 99));
            client.until(1., |c| c.text().contains("Control released"));
            assert!(!client.session.controlled());
            assert_eq!(owner(), 0);
            client.session.send(Action::Write(Space::Register, 14, 99));
            client.run(1.2);
            assert_eq!(request([1, 14, 0]), Some((1, value)));
            let text = client.text();
            assert!(!text.contains("Control was"), "{text}");
            client.session.toasts.clear();
            client.session.logs.clear();
        }
        client.session.send(Action::Disconnect);
        client.run(0.3);
    }
}

/// T7
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn a_release_on_an_old_library_tells_the_user() {
    let _device = Device::start(&OLD);
    let mut client = Client::connect(TCP, false);
    client.take_control();
    client.session.release_control();
    client.until(1., |c| c.text().contains("old datastream library"));
    assert!(!client.session.controlled());
    assert!(!client.text().contains("Control released"));
}

/// T8
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn another_interface_takes_control_and_dshub_can_release_it() {
    let _device = Device::start(&["--local"]);
    let mut client = Client::connect(TCP, false);
    client.take_control();
    assert_eq!(request([5, 0, 2]), Some((5, 0)));
    client.until(2., |c| !c.session.controlled());
    let text = client.text();
    assert!(
        text.contains("Control was taken by a UDP datastream client"),
        "{text}"
    );

    // The user changes nothing: the owner stays.
    client.session.release_control();
    let (question, release) = client.session.confirm.take().expect("a question");
    assert!(question.contains("a UDP datastream client"), "{question}");
    client.run(0.2);
    assert_eq!(owner(), 2);
    client.session.send(release);
    client.until(1., |c| {
        c.text()
            .contains("Control of a UDP datastream client released")
    });
    assert_eq!(owner(), 0);

    // The owner changes during the question. DSHub has Control in the device,
    // and the release for the old owner must not end it.
    assert_eq!(request([5, 0, 2]), Some((5, 0)));
    client.until(2., |c| c.session.control_owner() == 2);
    client.session.release_control();
    let (_, release) = client.session.confirm.take().expect("a question");
    client.take_control();
    client.session.send(release);
    client.until(1., |c| c.text().contains("the owner changed"));
    assert_eq!(owner(), 1);

    // The end of a session that has no Control releases nothing.
    assert_eq!(request([5, 0, 2]), Some((5, 0)));
    client.run(1.2);
    client.session.close();
    assert_eq!(owner(), 2);
}

/// T8: the owner changed after the last regular reading.
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn the_end_does_not_release_a_new_owner() {
    let _device = Device::start(&["--local"]);
    let mut client = Client::connect(TCP, false);
    client.take_control();
    assert_eq!(request([5, 0, 2]), Some((5, 0)));
    client.session.close();
    assert_eq!(owner(), 2);
}

/// T9
#[test]
#[ignore = "launches the Python emulator and binds TCP 22009 / UDP 22011"]
fn the_end_waits_a_short_time_for_the_release() {
    let device = Device::start(&["--local"]);
    let signal = |name: &str| {
        let pid = device.0.id().to_string();
        let kill = Command::new("kill").args([name, &pid]).status();
        assert!(kill.unwrap().success());
    };
    for (address, udp) in [(TCP, false), (UDP, true)] {
        // A device that replies, also while polls fill the queue.
        let mut client = Client::connect(address, udp);
        client.take_control();
        let wanted = (0..15).map(|a| (Space::Register, a, format!("R{a}"), 50));
        client.session.send(Action::Subscriptions(wanted.collect()));
        client.run(0.5);
        let start = Instant::now();
        client.session.close();
        let time = start.elapsed();
        assert_eq!(owner(), 0, "{address}");
        assert!(time < Duration::from_millis(100), "{address}: {time:?}");
        drop(client);

        // A device that does not reply.
        let mut client = Client::connect(address, udp);
        client.take_control();
        signal("-STOP");
        std::thread::sleep(Duration::from_millis(100));
        let start = Instant::now();
        client.session.close();
        let time = start.elapsed();
        signal("-CONT");
        assert!(time < Duration::from_millis(150), "{address}: {time:?}");
        drop(client);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(owner(), 0, "the late release of {address}");
    }
}
