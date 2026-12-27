//! Messages of the datastream stream protocol, version 1. No I/O.
//!
//! Each datagram has one message. All fields are little-endian. A datagram
//! from the network can have any content, so each read checks the length.

/// The UDP port of a device, if the user gives no other port.
pub const DEFAULT_PORT: u16 = 2012;
/// The longest datagram that a device sends, in bytes.
pub const MAX_DATAGRAM: usize = 1472;
/// The highest decimation of a SUBSCRIBE request.
pub const MAX_DECIMATION: u16 = 0x7FFF;

const MAGIC: [u8; 4] = *b"DSST";
const VERSION: u8 = 1;
const REPLY: u8 = 0x80;
const HEADER: usize = 8;
/// Bit 15 of a decimation field in a reply or a data packet: the mode is MEAN.
const MEAN_BIT: u16 = 0x8000;

/// How a device makes one frame from N frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The first frame of each group of N.
    #[default]
    Pick,
    /// The mean of each group of N. U32 channels give the last sample.
    Mean,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Subscribe {
    pub source: u8,
    pub mode: Mode,
    /// N, from 1 to [`MAX_DECIMATION`].
    pub decimation: u16,
    /// Bit c selects channel c.
    pub mask: u32,
    /// 0 selects the default of the device.
    pub lease_ms: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Describe,
    Subscribe,
    Renew,
    Unsubscribe,
    Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// The list of all sources.
    Sources,
    /// One source with its channels.
    Describe(u8),
    Subscribe(Subscribe),
    Renew,
    Unsubscribe,
    Status,
}

impl Request {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Sources | Self::Describe(_) => Kind::Describe,
            Self::Subscribe(_) => Kind::Subscribe,
            Self::Renew => Kind::Renew,
            Self::Unsubscribe => Kind::Unsubscribe,
            Self::Status => Kind::Status,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER + 12);
        out.extend(MAGIC);
        out.push(VERSION);
        out.push(match self.kind() {
            Kind::Describe => 1,
            Kind::Subscribe => 2,
            Kind::Renew => 3,
            Kind::Unsubscribe => 4,
            Kind::Status => 5,
        });
        out.extend([0, 0]);
        match self {
            Self::Sources => out.push(0),
            Self::Describe(source) => out.push(*source),
            Self::Subscribe(s) => {
                out.push(s.source);
                out.push(match s.mode {
                    Mode::Pick => 0,
                    Mode::Mean => 1,
                });
                out.extend(s.decimation.to_le_bytes());
                out.extend(s.mask.to_le_bytes());
                out.extend(s.lease_ms.to_le_bytes());
                out.extend([0, 0]);
            }
            Self::Renew | Self::Unsubscribe | Self::Status => {}
        }
        out
    }
}

/// Why a device refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    BadSource,
    BadMask,
    /// Another host has the stream.
    Full,
    BadVersion,
    NotSubscribed,
    BadDecimation,
    BadRequest,
    Unknown(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceState {
    Running,
    Frozen,
    Stopped,
    Unknown(u8),
}

impl From<u8> for SourceState {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Running,
            1 => Self::Frozen,
            2 => Self::Stopped,
            other => Self::Unknown(other),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleType {
    I32,
    F32,
    U32,
}

impl SampleType {
    /// The type of the samples that the device sends in `mode`.
    pub fn sent(self, mode: Mode) -> Self {
        match (self, mode) {
            (Self::I32, Mode::Mean) => Self::F32,
            _ => self,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub id: u8,
    pub name: String,
    /// The number of channels, 1 to 32.
    pub channels: u8,
    pub descriptor_version: u8,
    pub state: SourceState,
    pub rate_hz: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub name: String,
    pub unit: String,
    pub kind: SampleType,
    /// Engineering value = raw × scale + offset.
    pub scale: f32,
    pub offset: f32,
}

/// One source with all its channels.
#[derive(Debug, Clone, PartialEq)]
pub struct Descriptor {
    pub source: Source,
    pub channels: Vec<Channel>,
}

/// What the device accepted in a SUBSCRIBE request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Subscription {
    pub lease_ms: u16,
    pub mask: u32,
    pub decimation: u16,
    pub mode: Mode,
    /// Frames in a full data packet.
    pub max_frames: u16,
}

/// The counters of one source. Each counter wraps at 32 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceStatus {
    pub id: u8,
    pub state: SourceState,
    pub frames_read: u32,
    pub frames_gap: u32,
    pub packets_sent: u32,
    pub packets_dropped_tx: u32,
}

/// A data packet. The payload stays in the buffer of the datagram.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Data<'a> {
    pub source: u8,
    pub descriptor_version: u8,
    pub descriptor_changed: bool,
    pub frozen: bool,
    pub mask: u32,
    pub decimation: u16,
    pub mode: Mode,
    /// At least 1.
    pub frames: u16,
    pub sequence: u32,
    /// The source index of the first frame. The index of the end of the packet
    /// is always in the range of u64.
    pub first_index: u64,
    pub gap_frames: u32,
    /// `frames` × channels × 4 bytes.
    payload: &'a [u8],
}

impl Data<'_> {
    pub fn channels(&self) -> usize {
        self.mask.count_ones() as usize
    }
    /// The source index after the last frame.
    pub fn end_index(&self) -> u64 {
        self.first_index + u64::from(self.frames) * u64::from(self.decimation)
    }
    /// The samples, frame by frame, as 4-byte words.
    pub fn words(&self) -> impl ExactSizeIterator<Item = u32> + '_ {
        let (words, _) = self.payload.as_chunks::<4>();
        words.iter().map(|b| u32::from_le_bytes(*b))
    }
}

/// A message from the device.
#[derive(Debug, Clone, PartialEq)]
pub enum Message<'a> {
    Sources(Vec<Source>),
    Descriptor(Descriptor),
    Subscribed(Subscription),
    Renewed {
        lease_ms: u16,
    },
    Unsubscribed,
    Status {
        subscribed: bool,
        sources: Vec<SourceStatus>,
    },
    /// The device refused a request of this kind. The kind is `None` for a
    /// request that DSHub does not know.
    Refused(Option<Kind>, Refusal),
    Data(Data<'a>),
}

/// Why a datagram is not a message of this protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadDatagram {
    /// It does not start with the header of this protocol.
    NotStream,
    Version(u8),
    Kind(u8),
    /// It is too short, or a data packet has a length that does not agree
    /// with its header.
    Length,
    /// A field has a value that the protocol does not permit.
    Value,
}

/// Reads fields in sequence. Each read checks the length.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], BadDatagram> {
        let (head, rest) = self.0.split_first_chunk().ok_or(BadDatagram::Length)?;
        self.0 = rest;
        Ok(*head)
    }
    fn u8(&mut self) -> Result<u8, BadDatagram> {
        Ok(self.take::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16, BadDatagram> {
        Ok(u16::from_le_bytes(self.take()?))
    }
    fn u32(&mut self) -> Result<u32, BadDatagram> {
        Ok(u32::from_le_bytes(self.take()?))
    }
    fn u64(&mut self) -> Result<u64, BadDatagram> {
        Ok(u64::from_le_bytes(self.take()?))
    }
    /// A finite number: a scale or a rate that is not finite has no use.
    fn f32(&mut self) -> Result<f32, BadDatagram> {
        Some(f32::from_le_bytes(self.take()?))
            .filter(|v| v.is_finite())
            .ok_or(BadDatagram::Value)
    }
    /// A text field that stops at the first NUL.
    fn text<const N: usize>(&mut self) -> Result<String, BadDatagram> {
        let field = self.take::<N>()?;
        let end = field.iter().position(|b| *b == 0).unwrap_or(N);
        Ok(String::from_utf8_lossy(&field[..end])
            .chars()
            .filter(|c| !c.is_control())
            .collect())
    }

    fn source(&mut self) -> Result<Source, BadDatagram> {
        let id = self.u8()?;
        let channels = self.u8()?;
        let descriptor_version = self.u8()?;
        let state = self.u8()?.into();
        let rate_hz = self.f32()?;
        let name = self.text::<16>()?;
        if !(1..=32).contains(&channels) || rate_hz <= 0. {
            return Err(BadDatagram::Value);
        }
        Ok(Source {
            id,
            name,
            channels,
            descriptor_version,
            state,
            rate_hz,
        })
    }

    fn channel(&mut self) -> Result<Channel, BadDatagram> {
        let name = self.text::<12>()?;
        let unit = self.text::<8>()?;
        let kind = match self.u8()? {
            2 => SampleType::I32,
            3 => SampleType::F32,
            4 => SampleType::U32,
            _ => return Err(BadDatagram::Value),
        };
        self.take::<3>()?;
        Ok(Channel {
            name,
            unit,
            kind,
            scale: self.f32()?,
            offset: self.f32()?,
        })
    }

    fn status(&mut self) -> Result<SourceStatus, BadDatagram> {
        let id = self.u8()?;
        let state = self.u8()?.into();
        self.u16()?;
        Ok(SourceStatus {
            id,
            state,
            frames_read: self.u32()?,
            frames_gap: self.u32()?,
            packets_sent: self.u32()?,
            packets_dropped_tx: self.u32()?,
        })
    }

    /// N and the mode.
    fn decimation(&mut self) -> Result<(u16, Mode), BadDatagram> {
        let field = self.u16()?;
        let mode = if field & MEAN_BIT == 0 {
            Mode::Pick
        } else {
            Mode::Mean
        };
        match field & !MEAN_BIT {
            0 => Err(BadDatagram::Value),
            n => Ok((n, mode)),
        }
    }

    fn data(&mut self, flags: u16) -> Result<Data<'a>, BadDatagram> {
        let source = self.u8()?;
        let descriptor_version = self.u8()?;
        self.u16()?;
        let mask = self.u32()?;
        let (decimation, mode) = self.decimation()?;
        let frames = self.u16()?;
        let sequence = self.u32()?;
        let first_index = self.u64()?;
        let gap_frames = self.u32()?;
        if mask == 0 || frames == 0 {
            return Err(BadDatagram::Value);
        }
        if self.0.len() != usize::from(frames) * mask.count_ones() as usize * 4 {
            return Err(BadDatagram::Length);
        }
        first_index
            .checked_add(u64::from(frames) * u64::from(decimation))
            .ok_or(BadDatagram::Value)?;
        Ok(Data {
            source,
            descriptor_version,
            descriptor_changed: flags & 1 != 0,
            frozen: flags & 2 != 0,
            mask,
            decimation,
            mode,
            frames,
            sequence,
            first_index,
            gap_frames,
            payload: self.0,
        })
    }
}

/// Reads one datagram from the device.
pub fn decode(datagram: &[u8]) -> Result<Message<'_>, BadDatagram> {
    let mut r = Reader(datagram);
    if r.take::<4>() != Ok(MAGIC) {
        return Err(BadDatagram::NotStream);
    }
    let version = r.u8()?;
    if version != VERSION {
        return Err(BadDatagram::Version(version));
    }
    let kind = r.u8()?;
    let flags = r.u16()?;
    if kind == 16 {
        return Ok(Message::Data(r.data(flags)?));
    }
    if kind & REPLY == 0 {
        return Err(BadDatagram::Kind(kind));
    }
    let request = match kind & !REPLY {
        1 => Some(Kind::Describe),
        2 => Some(Kind::Subscribe),
        3 => Some(Kind::Renew),
        4 => Some(Kind::Unsubscribe),
        5 => Some(Kind::Status),
        _ => None,
    };
    let refusal = match r.u8()? {
        0 => None,
        1 => Some(Refusal::BadSource),
        2 => Some(Refusal::BadMask),
        3 => Some(Refusal::Full),
        4 => Some(Refusal::BadVersion),
        5 => Some(Refusal::NotSubscribed),
        6 => Some(Refusal::BadDecimation),
        7 => Some(Refusal::BadRequest),
        other => Some(Refusal::Unknown(other)),
    };
    if let Some(refusal) = refusal {
        return Ok(Message::Refused(request, refusal));
    }
    match request.ok_or(BadDatagram::Kind(kind))? {
        Kind::Describe => {
            let count = r.u8()?;
            r.u16()?;
            // The reply for one source has the count 0 and one entry.
            if count > 0 || r.0.is_empty() {
                return (0..count)
                    .map(|_| r.source())
                    .collect::<Result<_, _>>()
                    .map(Message::Sources);
            }
            let source = r.source()?;
            let channels = (0..source.channels)
                .map(|_| r.channel())
                .collect::<Result<_, _>>()?;
            Ok(Message::Descriptor(Descriptor { source, channels }))
        }
        Kind::Subscribe => {
            r.u8()?;
            let lease_ms = r.u16()?;
            let mask = r.u32()?;
            let (decimation, mode) = r.decimation()?;
            let max_frames = r.u16()?;
            if lease_ms == 0 || mask == 0 {
                return Err(BadDatagram::Value);
            }
            Ok(Message::Subscribed(Subscription {
                lease_ms,
                mask,
                decimation,
                mode,
                max_frames,
            }))
        }
        Kind::Renew => {
            r.u8()?;
            Ok(Message::Renewed { lease_ms: r.u16()? })
        }
        Kind::Unsubscribe => Ok(Message::Unsubscribed),
        Kind::Status => {
            let subscribed = r.u8()? != 0;
            let count = r.u8()?;
            r.u8()?;
            Ok(Message::Status {
                subscribed,
                sources: (0..count).map(|_| r.status()).collect::<Result<_, _>>()?,
            })
        }
    }
}

/// Data packets for the tests of the other modules.
#[cfg(test)]
pub mod testing {
    pub fn packet(
        version: u8,
        mask: u32,
        decimation: u16,
        sequence: u32,
        first_index: u64,
        words: impl Iterator<Item = u32>,
    ) -> Vec<u8> {
        let payload: Vec<u8> = words.flat_map(u32::to_le_bytes).collect();
        let frames = payload.len() / 4 / mask.count_ones() as usize;
        let mut out = b"DSST\x01\x10\0\0\x01".to_vec();
        out.extend([version, 0, 0]);
        out.extend(mask.to_le_bytes());
        out.extend(decimation.to_le_bytes());
        out.extend((frames as u16).to_le_bytes());
        out.extend(sequence.to_le_bytes());
        out.extend(first_index.to_le_bytes());
        out.extend([0; 4]);
        out.extend(payload);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn vectors() -> Vec<Value> {
        serde_json::from_str(include_str!("../../../../../tests/stream-vectors.json")).unwrap()
    }
    fn bytes(hex: &Value) -> Vec<u8> {
        let hex = hex.as_str().unwrap();
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }
    fn refusal(name: &str) -> Option<Refusal> {
        Some(match name {
            "OK" => return None,
            "BAD_SOURCE" => Refusal::BadSource,
            "BAD_MASK" => Refusal::BadMask,
            "FULL" => Refusal::Full,
            "BAD_VERSION" => Refusal::BadVersion,
            "NOT_SUBSCRIBED" => Refusal::NotSubscribed,
            "BAD_DECIMATION" => Refusal::BadDecimation,
            "BAD_REQUEST" => Refusal::BadRequest,
            other => panic!("status {other}"),
        })
    }
    fn state(name: &Value) -> SourceState {
        match name.as_str().unwrap() {
            "RUNNING" => SourceState::Running,
            "FROZEN" => SourceState::Frozen,
            other => panic!("state {other}"),
        }
    }
    fn check_source(source: &Source, f: &Value) {
        assert_eq!(f["id"], source.id);
        assert_eq!(f["name"], source.name);
        assert_eq!(f["channels"], source.channels);
        assert_eq!(f["descriptor_version"], source.descriptor_version);
        assert_eq!(f["rate_hz"], f64::from(source.rate_hz));
        assert_eq!(state(&f["state"]), source.state);
    }
    fn check_data(d: &Data, f: &Value) {
        assert_eq!(f["source"], d.source);
        assert_eq!(f["descriptor_version"], d.descriptor_version);
        assert_eq!(
            f["flags"],
            u8::from(d.descriptor_changed) + 2 * u8::from(d.frozen)
        );
        assert_eq!(f["mask"], d.mask);
        assert_eq!(f["decimation"], d.decimation);
        assert_eq!(f["mode"], u8::from(d.mode == Mode::Mean));
        assert_eq!(f["frame_count"], d.frames);
        assert_eq!(f["sequence"], d.sequence);
        assert_eq!(f["first_index"], d.first_index);
        assert_eq!(f["gap_frames"], d.gap_frames);
        let words: Vec<u32> = d.words().collect();
        let n = d.channels();
        assert_eq!(words.len(), n * usize::from(d.frames));
        for (frame, name) in [
            (&words[..n], "first_frame"),
            (&words[words.len() - n..], "last_frame"),
        ] {
            for (c, word) in frame.iter().enumerate() {
                let value = match f["types"][c].as_str().unwrap() {
                    "I32" => f64::from(*word as i32),
                    "F32" => f64::from(f32::from_bits(*word)),
                    _ => f64::from(*word),
                };
                assert_eq!(f[name][c].as_f64().unwrap(), value, "channel {c}");
            }
        }
    }

    #[test]
    fn replies_and_data_agree_with_the_reference_client() {
        let mut checked = 0;
        for v in vectors() {
            let name = v["name"].as_str().unwrap();
            let f = &v["fields"];
            let datagram = bytes(if v["data"].is_null() {
                &v["reply"]
            } else {
                &v["data"]
            });
            match decode(&datagram).unwrap_or_else(|e| panic!("{name}: {e:?}")) {
                Message::Data(d) => check_data(&d, f),
                Message::Refused(_, r) => {
                    assert_eq!(refusal(f["status"].as_str().unwrap()), Some(r), "{name}")
                }
                Message::Sources(sources) => {
                    assert_eq!(f["sources"].as_array().unwrap().len(), sources.len());
                    check_source(&sources[0], &f["sources"][0]);
                }
                Message::Descriptor(d) => {
                    check_source(&d.source, f);
                    assert_eq!(f["channel"].as_array().unwrap().len(), d.channels.len());
                    for (c, f) in d.channels.iter().zip(f["channel"].as_array().unwrap()) {
                        assert_eq!(f["name"], c.name);
                        assert_eq!(f["unit"], c.unit);
                        assert_eq!(f["type"], format!("{:?}", c.kind));
                        assert_eq!(f["scale"], f64::from(c.scale));
                        assert_eq!(f["offset"], f64::from(c.offset));
                    }
                }
                Message::Subscribed(s) => {
                    assert_eq!(f["status"], "OK", "{name}");
                    assert_eq!(f["lease_ms"], s.lease_ms);
                    assert_eq!(f["mask"], s.mask);
                    assert_eq!(f["decimation"], s.decimation);
                    assert_eq!(f["mode"], u8::from(s.mode == Mode::Mean));
                    assert_eq!(f["max_frames"], s.max_frames);
                }
                Message::Status {
                    subscribed,
                    sources,
                } => {
                    assert_eq!(f["subscribed"], u8::from(subscribed));
                    assert_eq!(f["sources"].as_array().unwrap().len(), sources.len());
                    let (s, f) = (&sources[0], &f["sources"][0]);
                    assert_eq!(f["id"], s.id);
                    assert_eq!(state(&f["state"]), s.state);
                    assert_eq!(f["frames_read"], s.frames_read);
                    assert_eq!(f["frames_gap"], s.frames_gap);
                    assert_eq!(f["packets_sent"], s.packets_sent);
                    assert_eq!(f["packets_dropped_tx"], s.packets_dropped_tx);
                }
                Message::Renewed { lease_ms } => assert_eq!(lease_ms, 2000),
                Message::Unsubscribed => assert_eq!(f["status"], "OK"),
            }
            checked += 1;
        }
        assert_eq!(checked, 31);
    }

    #[test]
    fn requests_have_the_bytes_of_the_reference_client() {
        let subscribe = |mask, decimation, mode, lease_ms| {
            Request::Subscribe(Subscribe {
                source: 1,
                mode,
                decimation,
                mask,
                lease_ms,
            })
        };
        for (name, request) in [
            ("sim describe list", Request::Sources),
            ("sim describe source", Request::Describe(1)),
            ("sim status", Request::Status),
            ("sim renew", Request::Renew),
            ("sim unsubscribe", Request::Unsubscribe),
            ("sim subscribe", subscribe(0xFF, 1, Mode::Pick, 0)),
            (
                "sim subscribe mask pick",
                subscribe(5, 10, Mode::Pick, 1500),
            ),
            ("sim subscribe mean", subscribe(0xFF, 48, Mode::Mean, 0)),
        ] {
            let v = vectors().into_iter().find(|v| v["name"] == name).unwrap();
            assert_eq!(request.encode(), bytes(&v["request"]), "{name}");
        }
    }

    #[test]
    fn a_cut_or_long_datagram_is_an_error() {
        for v in vectors() {
            let data = !v["data"].is_null();
            let whole = bytes(if data { &v["data"] } else { &v["reply"] });
            let refused = matches!(decode(&whole), Ok(Message::Refused(..)));
            for length in 0..whole.len() {
                let cut = decode(&whole[..length]);
                // These replies are complete before their last byte.
                let complete = match &cut {
                    Ok(Message::Refused(..)) => refused && length > HEADER,
                    Ok(Message::Unsubscribed) => length > HEADER,
                    // The header of a DESCRIBE reply alone is an empty list.
                    Ok(Message::Sources(s)) => s.is_empty() && length == HEADER + 4,
                    _ => false,
                };
                assert!(cut.is_err() || complete, "{} at {length}", v["name"]);
            }
            let mut long = whole.clone();
            long.extend([0; 4]);
            if data {
                assert_eq!(decode(&long), Err(BadDatagram::Length));
            } else {
                assert!(decode(&long).is_ok(), "a later version can add fields");
            }
        }
    }

    #[test]
    fn random_datagrams_do_not_panic() {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let all: Vec<Vec<u8>> = vectors()
            .iter()
            .map(|v| {
                bytes(if v["data"].is_null() {
                    &v["reply"]
                } else {
                    &v["data"]
                })
            })
            .collect();
        for _ in 0..200_000 {
            // A correct message with some wrong bytes gets past the first checks.
            let mut d = all[random() as usize % all.len()].clone();
            for _ in 0..1 + random() % 8 {
                let at = random() as usize % d.len().min(64);
                d[at] = random() as u8;
            }
            if let Ok(Message::Data(p)) = decode(&d) {
                assert_eq!(p.words().len(), p.channels() * usize::from(p.frames));
                assert!(p.end_index() > p.first_index);
            }
            let noise: Vec<u8> = (0..random() % 100).map(|_| random() as u8).collect();
            assert!(decode(&noise).is_err());
        }
    }

    #[test]
    fn values_that_the_protocol_does_not_permit_are_errors() {
        let vector = |name: &str, field: &str| {
            let v = vectors().into_iter().find(|v| v["name"] == name).unwrap();
            bytes(&v[field])
        };
        let change = |mut d: Vec<u8>, at: usize, new: &[u8]| {
            d[at..at + new.len()].copy_from_slice(new);
            d
        };
        let data = vector("board data", "data");
        assert_eq!(
            decode(&change(data.clone(), 0, b"X")),
            Err(BadDatagram::NotStream)
        );
        assert_eq!(
            decode(&change(data.clone(), 4, &[2])),
            Err(BadDatagram::Version(2))
        );
        // Kind 1 is a request, not a message from a device.
        assert_eq!(
            decode(&change(data.clone(), 5, &[1])),
            Err(BadDatagram::Kind(1))
        );
        for (at, new) in [
            (12, &[0; 4][..]),    // no channel
            (16, &[0; 2][..]),    // decimation 0
            (24, &[0xFF; 8][..]), // the index of the last frame is above u64
        ] {
            assert_eq!(
                decode(&change(data.clone(), at, new)),
                Err(BadDatagram::Value),
                "offset {at}"
            );
        }
        let describe = vector("board describe source", "reply");
        for (at, new) in [
            (12 + 1, &[33][..]),                              // 33 channels
            (12 + 4, &0f32.to_le_bytes()[..]),                // rate 0
            (12 + 4, &f32::NAN.to_le_bytes()[..]),            // no rate
            (12 + 24 + 20, &[9][..]),                         // unknown sample type
            (12 + 24 + 24, &f32::INFINITY.to_le_bytes()[..]), // no scale
        ] {
            assert_eq!(
                decode(&change(describe.clone(), at, new)),
                Err(BadDatagram::Value),
                "offset {at}"
            );
        }
    }
}
