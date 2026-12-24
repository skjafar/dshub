//! Measures the time of a frame that draws many line points in egui_plot, and
//! the delay of a UDP receiver on Tokio at the same time.
//!
//! Usage: plot_frame_bench SIGNAL METHOD SECONDS [STREAM_PORT BUFFER_BYTES]
//!   SIGNAL       noise | smooth: 16 traces of 900 columns
//!                idle: no plots (the time of an empty frame)
//!   METHOD       lines: egui_plot lines, 4 points in each column
//!                half: egui_plot lines, only the lowest and highest point
//!                sharp: as lines, with no soft edges in the full window
//!                columns: one mesh for each trace. Each column is a bar from
//!                its lowest to its highest sample, joined to the column
//!                before it, with soft top and bottom edges
//!
//! BENCH_SHOT=FILE.ppm saves a picture of the window.
//!
//!   STREAM_PORT  the port of a running `stream_board`; the receiver
//!                subscribes to all channels
//!
//! The frame time is layout + tessellation + paint. The paint time has the
//! work of the GPU, because glFinish runs before and after it. The buffer
//! swap is not in the frame time. A frame starts each 40 ms, with new data.
use eframe::{egui, egui_glow};
use egui_glow::glow::HasContext as _;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const COLUMNS: usize = 900;
const PLOTS: [usize; 4] = [8, 3, 4, 1];

struct Noise(u64);
impl Noise {
    /// The next value, 0 to 1.
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A mesh of one trace: for each column of four points, a bar from the lowest
/// to the highest sample. It starts at the last sample of the column before,
/// so that the trace has no holes. The top and the bottom edge are soft.
fn columns(points: &[[f64; 2]], to: &egui_plot::PlotTransform, colour: egui::Color32) -> egui::Mesh {
    const HALF: f32 = 0.75; // half of the line width, in points
    const SOFT: f32 = 0.5; // half of the soft edge, in points
    let mut mesh = egui::Mesh::default();
    mesh.reserve_vertices(points.len() * 2);
    mesh.reserve_triangles(points.len() / 4 * 6);
    let clear = egui::Color32::TRANSPARENT;
    let mut before = points[0][1];
    for group in points.chunks_exact(4) {
        let low = group.iter().map(|p| p[1]).fold(before, f64::min);
        let high = group.iter().map(|p| p[1]).fold(before, f64::max);
        before = group[3][1];
        let x = group[0][0];
        let a = to.position_from_point(&egui_plot::PlotPoint::new(x, high));
        let b = to.position_from_point(&egui_plot::PlotPoint::new(x + 1., low));
        let first = mesh.vertices.len() as u32;
        for (y, colour) in [
            (a.y - HALF - SOFT, clear),
            (a.y - HALF + SOFT, colour),
            (b.y + HALF - SOFT, colour),
            (b.y + HALF + SOFT, clear),
        ] {
            mesh.colored_vertex(egui::pos2(a.x, y), colour);
            mesh.colored_vertex(egui::pos2(b.x, y), colour);
        }
        for row in [0, 2, 4] {
            let k = first + row;
            mesh.add_triangle(k, k + 1, k + 2);
            mesh.add_triangle(k + 1, k + 3, k + 2);
        }
    }
    mesh
}

/// The first, lowest, highest and last sample of each column.
fn line(signal: &str, channel: usize, noise: &mut Noise) -> Vec<[f64; 2]> {
    let mut points = Vec::with_capacity(COLUMNS * 2 * 4);
    for column in 0..COLUMNS * 2 {
        let middle = (column as f64 * 0.02 + channel as f64).sin();
        let size = if signal == "noise" { 1. } else { 0.01 };
        for k in 0..4 {
            let y = match k {
                1 => middle - size * (0.5 + 0.5 * noise.next()),
                2 => middle + size * (0.5 + 0.5 * noise.next()),
                _ => middle + size * (noise.next() - 0.5),
            };
            points.push([column as f64 + k as f64 * 0.25, y]);
        }
    }
    points
}

#[derive(Default)]
struct Times {
    layout: Vec<f64>,
    total: Vec<f64>,
}

struct Bench {
    signal: String,
    method: String,
    shot: Option<String>,
    lines: Vec<Vec<[f64; 2]>>,
    frame: usize,
    started: Instant,
    seconds: f64,
    paint: Arc<Mutex<(Option<Instant>, Vec<f64>)>>,
    times: Times,
    size: egui::Vec2,
}

fn ms(t: Duration) -> f64 {
    t.as_secs_f64() * 1000.
}

/// "median / 95th percentile / highest" in ms.
fn summary(values: &[f64]) -> String {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v.get(((v.len() as f64 - 1.) * q).round() as usize).copied().unwrap_or(f64::NAN);
    format!("{:6.2} / {:6.2} / {:6.2}", at(0.5), at(0.95), at(1.))
}

impl Bench {
    /// A paint callback that waits for the GPU, then records the time.
    fn mark(&self, ui: &egui::Ui, first: bool) {
        let paint = self.paint.clone();
        ui.painter().add(egui::PaintCallback {
            rect: ui.max_rect(),
            callback: Arc::new(egui_glow::CallbackFn::new(move |_, painter| {
                // SAFETY: egui_glow calls this with its context current.
                unsafe { painter.gl().finish() };
                let mut paint = paint.lock().unwrap();
                if first {
                    paint.0 = Some(Instant::now());
                } else if let Some(start) = paint.0.take() {
                    paint.1.push(ms(start.elapsed()));
                }
            })),
        });
    }
}

impl eframe::App for Bench {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let start = Instant::now();
        // The first frames also make the font texture and the buffers.
        let warm = self.frame > 20;
        if let (true, Some(t)) = (self.frame > 21, frame.info().cpu_usage) {
            self.times.total.push(f64::from(t) * 1000.);
        }
        if self.frame == 21 {
            self.paint.lock().unwrap().1.clear();
        }
        if self.method == "sharp" {
            ui.ctx().tessellation_options_mut(|o| o.feathering = false);
        }
        self.mark(ui, true);
        if self.frame == 60 {
            if let Some(path) = self.shot.take() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Screenshot(
                    egui::ScreenshotCallback::new(move |image| {
                        let mut data = format!("P6 {} {} 255\n", image.width(), image.height()).into_bytes();
                        data.extend(image.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b()]));
                        std::fs::write(&path, data).expect("the picture");
                    }),
                ));
            }
        }
        self.size = ui.max_rect().size();
        // 10 s in 900 columns: 40 ms are 3.6 columns.
        let shift = (self.frame as f64 * 3.6) as usize % COLUMNS;
        if self.signal != "idle" {
            let mut lines = self.lines.iter().enumerate();
            for (p, count) in PLOTS.into_iter().enumerate() {
                let mut meshes = vec![];
                let shown = egui_plot::Plot::new(("plot", p))
                    .width(COLUMNS as f32)
                    .height(190.)
                    .show_axes(false)
                    .include_y(-2.)
                    .include_y(2.)
                    .show(ui, |plot| {
                        for (i, line) in lines.by_ref().take(count) {
                            let part = &line[shift * 4..(shift + COLUMNS) * 4];
                            let colour = egui::ecolor::Hsva::new(i as f32 / 16., 0.7, 0.9, 1.);
                            if self.method == "columns" {
                                plot.set_plot_bounds_x(shift as f64..=(shift + COLUMNS) as f64);
                                meshes.push((part, colour));
                                continue;
                            }
                            let part = if self.method == "half" {
                                part.chunks_exact(4).flat_map(|c| [c[1], c[2]]).collect()
                            } else {
                                part.to_vec()
                            };
                            plot.line(
                                egui_plot::Line::new(format!("line {i}"), part)
                                    .color(colour)
                                    .allow_band(false),
                            );
                        }
                    });
                let painter = ui.painter().with_clip_rect(shown.response.rect);
                for (part, colour) in meshes {
                    painter.add(columns(part, &shown.transform, colour.into()));
                }
            }
        }
        self.mark(ui, false);
        if warm {
            self.times.layout.push(ms(start.elapsed()));
        }
        self.frame += 1;
        if self.started.elapsed().as_secs_f64() > self.seconds {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ui.ctx().request_repaint_after(Duration::from_millis(40));
    }
    fn on_exit(&mut self, _gl: Option<&egui_glow::glow::Context>) {
        println!(
            "{} {}: {} frames in {:.1} s, window {} x {}",
            self.signal, self.method, self.frame, self.started.elapsed().as_secs_f64(), self.size.x, self.size.y
        );
        println!("  (ms)           median /    95 % / highest");
        println!("  layout         {}", summary(&self.times.layout));
        println!("  paint with GPU {}", summary(&self.paint.lock().unwrap().1));
        println!("  full frame     {}", summary(&self.times.total));
    }
}

/// Receives the stream until the process ends, and keeps the results.
#[derive(Default)]
struct Received {
    packets: u64,
    lost: u64,
    buffer: usize,
    /// The time between two packets, in ms.
    waits: Vec<f64>,
}

async fn receive(port: u16, buffer: usize, out: Arc<Mutex<Received>>) -> std::io::Result<()> {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, None)?;
    socket.set_recv_buffer_size(buffer)?;
    socket.set_nonblocking(true)?;
    out.lock().unwrap().buffer = socket.recv_buffer_size()?;
    let socket = tokio::net::UdpSocket::from_std(socket.into())?;
    socket.connect(("127.0.0.1", port)).await?;
    // SUBSCRIBE: source 1, PICK, N = 1, 16 channels, lease 60 s.
    let mut request = b"DSST\x01\x02\0\0\x01\0\x01\0".to_vec();
    request.extend(0xFFFFu32.to_le_bytes());
    request.extend(60_000u16.to_le_bytes());
    request.extend([0, 0]);
    socket.send(&request).await?;
    let mut packet = [0; 2048];
    let mut expected = None;
    let mut last = Instant::now();
    loop {
        let size = socket.recv(&mut packet).await?;
        if size < 36 || packet[5] != 16 {
            continue;
        }
        let sequence = u32::from_le_bytes(packet[20..24].try_into().unwrap());
        let now = Instant::now();
        let mut out = out.lock().unwrap();
        if let Some(expected) = expected {
            out.lost += u64::from(sequence.wrapping_sub(expected));
            out.waits.push(ms(now - last));
        }
        out.packets += 1;
        expected = Some(sequence.wrapping_add(1));
        last = now;
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [signal, method, seconds, stream @ ..] = args.as_slice() else {
        eprintln!("usage: plot_frame_bench noise|smooth|idle lines|half|sharp|columns SECONDS [STREAM_PORT BUFFER_BYTES]");
        std::process::exit(2);
    };
    let runtime = tokio::runtime::Runtime::new().expect("the Tokio runtime");
    let received = Arc::new(Mutex::new(Received::default()));
    if let [port, buffer] = stream {
        let (port, buffer) = (port.parse().expect("a port"), buffer.parse().expect("a size"));
        let received = received.clone();
        runtime.spawn(async move {
            if let Err(e) = receive(port, buffer, received).await {
                eprintln!("receiver: {e}");
            }
        });
    }
    let mut noise = Noise(7);
    let bench = Bench {
        lines: (0..16).map(|c| line(signal, c, &mut noise)).collect(),
        signal: signal.clone(),
        method: method.clone(),
        shot: std::env::var("BENCH_SHOT").ok(),
        frame: 0,
        started: Instant::now(),
        seconds: seconds.parse().expect("a number of seconds"),
        paint: Default::default(),
        times: Times::default(),
        size: egui::Vec2::ZERO,
    };
    eframe::run_native(
        "Plot frame bench",
        eframe::NativeOptions {
            // The same rule as in DSHub.
            glow_options: egui_glow::GlowConfiguration {
                vsync: !(cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()),
                ..Default::default()
            },
            viewport: egui::ViewportBuilder::default().with_inner_size([930., 820.]),
            persist_window: false,
            ..Default::default()
        },
        Box::new(move |_| Ok(Box::new(bench))),
    )?;
    let received = received.lock().unwrap();
    if received.packets > 0 {
        println!(
            "  receiver: {} packets, {} lost, buffer {} bytes; time between packets (ms) {}",
            received.packets, received.lost, received.buffer, summary(&received.waits)
        );
    }
    Ok(())
}
