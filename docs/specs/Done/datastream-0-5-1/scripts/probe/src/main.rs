use dshub_core::{model::*, session::{Action, Session}, communicator::status_name};
use std::time::{Duration, Instant};
struct S { s: Session, seen: usize, ups: usize, was: bool }
impl S {
    fn new() -> Self { S { s: Session::new(), seen: 0, ups: 0, was: false } }
    fn run(&mut self, name: &str, seconds: f64) {
        let (p, prefs) = (&default_profiles()[1], Preferences::default());
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        let mut held = false;
        while Instant::now() < end {
            self.s.drain(p, &prefs);
            let up = self.s.connected();
            if up && !self.was { self.ups += 1 }
            self.was = up;
            if self.s.controlled() != held { held = !held; println!("  {name}: DSHub shows Control held = {held}"); }
            std::thread::sleep(Duration::from_millis(5));
        }
        for l in self.s.logs.iter().skip(self.seen) { println!("  {name}: log: {}", l.message); }
        self.seen = self.s.logs.len();
        for t in self.s.toasts.drain(..) { println!("  {name}: toast: {}", t.text); }
    }
}
fn main() {
    let test = std::env::args().nth(1).unwrap();
    let mut a = S::new();
    match test.as_str() {
        "scan" => { a.s.send(Action::Scan); a.run("scan", 5.6); println!("  devices found: {}", a.s.devices.len()); a.s.connect_to("10.9.0.1", false); a.run("connect, no port", 5.); }
        "refused" => { a.s.connect_to("10.9.0.1:22009", false); a.run("a", 0.5); a.s.send(Action::Control); a.run("a", 2.5); }
        "tcp" => {
            a.s.connect_to("10.9.0.1:22009", false); a.run("a", 0.5); a.s.send(Action::Control); a.run("a", 1.5);
            a.s.write_unchecked(999); a.run("a, value refused", 1.);
            let mut b = S::new(); b.s.connect_to("10.9.0.1:22009", false); b.run("b, second client", 10.); println!("  b: 'connected' {} times in 10 s", b.ups);
            b.s.send(Action::Disconnect); b.run("b", 0.3);
            // Another interface releases the control.
            let u = std::net::UdpSocket::bind("0.0.0.0:0").unwrap(); u.send_to(&[5,0,0,0,0,0,0,0], "10.9.0.1:22011").unwrap(); a.run("a, released by UDP", 1.5);
        }
        "udp" => {
            a.s.connect_to("10.9.0.1:22011", true); a.run("a", 0.5); a.s.send(Action::Control); a.run("a", 1.5);
            let mut b = S::new(); b.s.connect_to("10.9.0.1:22011", true); b.run("b, never took Control", 1.5);
            a.s.send(Action::Disconnect); a.run("a leaves", 0.5); b.run("b, after a left", 1.5);
        }
        _ => println!("{}", status_name(-10)),
    }
}
trait W { fn write_unchecked(&mut self, v: i32); }
impl W for Session { fn write_unchecked(&mut self, v: i32) { self.send(Action::Write(Space::Register, 10, v)); } }
