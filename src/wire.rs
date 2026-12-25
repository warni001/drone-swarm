//! Wire codec: fixed 34-byte, big-endian frames.
//!
//! ```text
//! off len field
//!   0   1 ver_type   high nibble = version (1), low nibble = type (0 STATE, 1 HEARTBEAT, 2 SNAPSHOT)
//!   1   1 flags      bit0 snapshot_resync, bits1-2 block marker (0 none,1 begin,2 mid,3 end), bits3-7 reserved = 0
//!   2   2 invader_id
//!   4   4 epoch      random boot nonce
//!   8   4 seq        STATE/SNAPSHOT: monotonic state seq. HEARTBEAT: its own, decoupled counter
//!  12   4 timestamp  sender logical tick
//!  16   2 position   STATE: delta (int16, saturating). SNAPSHOT: absolute position (int16, saturating)
//!  18   2 velocity   int16
//!  20   2 origin_id  pre-shared origin table index, 0 = global anchor
//!  22  12 auth tag   simulated MAC (NOT cryptography) keyed by the origin's pre-shared key
//! ```
//!
//! There is deliberately **no bearer_id**, **no block_id** and **no fragmentation** on
//! the wire (v0). A block is delimited by BEGIN/MID/END markers on consecutive seqs.

use crate::rng::{fmix32, Rng};

pub const FRAME_LEN: usize = 34;
pub const HEADER_LEN: usize = 22;
pub const TAG_LEN: usize = 12;
pub const VERSION: u8 = 1;
/// Size of the pre-shared origin table (origin 0 = global anchor).
pub const ORIGINS: usize = 4;

const FLAG_RESYNC: u8 = 0b0000_0001;
const MARKER_SHIFT: u8 = 1;
const MARKER_MASK: u8 = 0b0000_0110;
const FLAGS_RESERVED: u8 = 0b1111_1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameType {
    State = 0,
    Heartbeat = 1,
    Snapshot = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    None = 0,
    Begin = 1,
    Mid = 2,
    End = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    BadLength,
    BadVersion,
    BadType,
    BadFlags,
    UnknownOrigin,
    BadTag,
}

/// Everything that makes two frames "the same content" for equivocation purposes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Payload {
    pub ftype: FrameType,
    pub resync: bool,
    pub marker: Marker,
    pub ts: u32,
    pub pos: i16,
    pub vel: i16,
    pub origin: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub ftype: FrameType,
    pub resync: bool,
    pub marker: Marker,
    pub invader: u16,
    pub epoch: u32,
    pub seq: u32,
    pub ts: u32,
    pub pos: i16,
    pub vel: i16,
    pub origin: u16,
}

/// Saturating conversion to int16 (the "position delta int16 saturating" rule).
pub fn sat_i16(v: i32) -> i16 {
    v.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

impl Frame {
    pub fn payload(&self) -> Payload {
        Payload {
            ftype: self.ftype,
            resync: self.resync,
            marker: self.marker,
            ts: self.ts,
            pos: self.pos,
            vel: self.vel,
            origin: self.origin,
        }
    }
}

/// Pre-shared origin table: one simulated-MAC key per origin id.
#[derive(Clone, Debug)]
pub struct KeyTable {
    keys: [[u32; 3]; ORIGINS],
}

fn mac(key: &[u32; 3], data: &[u8]) -> [u8; TAG_LEN] {
    let mut out = [0u8; TAG_LEN];
    for lane in 0..3usize {
        let mut h = 0x811C_9DC5u32 ^ key[lane].rotate_left(lane as u32 * 11 + 3);
        for &b in data {
            h ^= b as u32;
            h = h.wrapping_mul(0x0100_0193);
        }
        h = fmix32(h ^ key[(lane + 1) % 3] ^ (lane as u32).wrapping_mul(0x9E37_79B9));
        out[lane * 4..lane * 4 + 4].copy_from_slice(&h.to_be_bytes());
    }
    out
}

impl KeyTable {
    pub fn new(seed: u32) -> Self {
        let mut keys = [[0u32; 3]; ORIGINS];
        for (o, k) in keys.iter_mut().enumerate() {
            let mut r = Rng::derive(seed, 0xA11C, o as u32);
            *k = [r.next_u32(), r.next_u32(), r.next_u32()];
        }
        KeyTable { keys }
    }

    pub fn contains(&self, origin: u16) -> bool {
        (origin as usize) < ORIGINS
    }

    /// Serialise + authenticate. An out-of-table origin is sealed with key 0 (and will
    /// fail `decode` with `UnknownOrigin`), which lets tests build invalid frames.
    pub fn encode(&self, f: &Frame) -> [u8; FRAME_LEN] {
        let mut b = [0u8; FRAME_LEN];
        b[0] = (VERSION << 4) | (f.ftype as u8);
        b[1] = (if f.resync { FLAG_RESYNC } else { 0 }) | ((f.marker as u8) << MARKER_SHIFT);
        b[2..4].copy_from_slice(&f.invader.to_be_bytes());
        b[4..8].copy_from_slice(&f.epoch.to_be_bytes());
        b[8..12].copy_from_slice(&f.seq.to_be_bytes());
        b[12..16].copy_from_slice(&f.ts.to_be_bytes());
        b[16..18].copy_from_slice(&f.pos.to_be_bytes());
        b[18..20].copy_from_slice(&f.vel.to_be_bytes());
        b[20..22].copy_from_slice(&f.origin.to_be_bytes());
        let ki = if self.contains(f.origin) { f.origin as usize } else { 0 };
        let tag = mac(&self.keys[ki], &b[..HEADER_LEN]);
        b[HEADER_LEN..].copy_from_slice(&tag);
        b
    }

    pub fn decode(&self, b: &[u8]) -> Result<Frame, WireError> {
        if b.len() != FRAME_LEN {
            return Err(WireError::BadLength);
        }
        if b[0] >> 4 != VERSION {
            return Err(WireError::BadVersion);
        }
        let ftype = match b[0] & 0x0F {
            0 => FrameType::State,
            1 => FrameType::Heartbeat,
            2 => FrameType::Snapshot,
            _ => return Err(WireError::BadType),
        };
        let flags = b[1];
        if flags & FLAGS_RESERVED != 0 {
            return Err(WireError::BadFlags);
        }
        let resync = flags & FLAG_RESYNC != 0;
        let marker = match (flags & MARKER_MASK) >> MARKER_SHIFT {
            0 => Marker::None,
            1 => Marker::Begin,
            2 => Marker::Mid,
            _ => Marker::End,
        };
        // semantic flag rules: resync only on SNAPSHOT, block markers only on STATE
        if (resync && ftype != FrameType::Snapshot) || (marker != Marker::None && ftype != FrameType::State) {
            return Err(WireError::BadFlags);
        }
        let origin = u16::from_be_bytes([b[20], b[21]]);
        if !self.contains(origin) {
            return Err(WireError::UnknownOrigin);
        }
        let tag = mac(&self.keys[origin as usize], &b[..HEADER_LEN]);
        if tag[..] != b[HEADER_LEN..] {
            return Err(WireError::BadTag);
        }
        Ok(Frame {
            ftype,
            resync,
            marker,
            invader: u16::from_be_bytes([b[2], b[3]]),
            epoch: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
            seq: u32::from_be_bytes([b[8], b[9], b[10], b[11]]),
            ts: u32::from_be_bytes([b[12], b[13], b[14], b[15]]),
            pos: i16::from_be_bytes([b[16], b[17]]),
            vel: i16::from_be_bytes([b[18], b[19]]),
            origin,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Frame {
        Frame {
            ftype: FrameType::State,
            resync: false,
            marker: Marker::Mid,
            invader: 7,
            epoch: 0xDEAD_BEEF,
            seq: 12345,
            ts: 99,
            pos: -123,
            vel: 45,
            origin: 2,
        }
    }

    #[test]
    fn frame_is_34_bytes_big_endian() {
        let k = KeyTable::new(1);
        let b = k.encode(&sample());
        assert_eq!(b.len(), 34);
        assert_eq!(b[0], 0x10);
        assert_eq!(&b[2..4], &[0, 7]);
        assert_eq!(&b[4..8], &[0xDE, 0xAD, 0xBE, 0xEF]);
        assert_eq!(&b[8..12], &12345u32.to_be_bytes());
        assert_eq!(&b[16..18], &(-123i16).to_be_bytes());
    }

    #[test]
    fn roundtrip() {
        let k = KeyTable::new(5);
        let f = sample();
        assert_eq!(k.decode(&k.encode(&f)), Ok(f));
    }

    #[test]
    fn saturation() {
        assert_eq!(sat_i16(40_000), i16::MAX);
        assert_eq!(sat_i16(-40_000), i16::MIN);
        assert_eq!(sat_i16(-5), -5);
    }

    #[test]
    fn rejects_garbage() {
        let k = KeyTable::new(5);
        let b = k.encode(&sample());
        assert_eq!(k.decode(&b[..33]), Err(WireError::BadLength));
        let mut c = b;
        c[8] ^= 1;
        assert_eq!(k.decode(&c), Err(WireError::BadTag));
        let mut c = b;
        c[0] = 0x20 | (c[0] & 0x0F);
        assert_eq!(k.decode(&c), Err(WireError::BadVersion));
        let mut c = b;
        c[1] |= 0x80;
        assert_eq!(k.decode(&c), Err(WireError::BadFlags));
    }
}
