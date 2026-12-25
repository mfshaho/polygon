//! UAC1 playback function, four channels at 48 kHz with 16-bit samples.
//! The first pair is never routed to a physical speaker.
use std::{
    io::{self, Error, Read, Write},
    net::TcpStream,
    sync::{Arc, Mutex},
    time::Duration,
};
pub(crate) fn configuration(hid: &[u8; 41]) -> Vec<u8> {
    let mut c = vec![
        9, 2, 0, 0, 3, 1, 0, 0x80, 50,
        // Audio control. USB streaming terminal 1 feeds speaker terminal 2.
        9, 4, 0, 0, 0, 1, 1, 0, 0, 9, 36, 1, 0, 1, 30, 0, 1, 1, 12, 36, 2, 1, 1, 1, 0, 4, 0x33, 0,
        0, 0, 9, 36, 3, 2, 1, 3, 0, 1, 0,
        // Audio streaming, alternate 0 idle, alternate 1 PCM.
        9, 4, 1, 0, 0, 1, 2, 0, 0, 9, 4, 1, 1, 1, 1, 2, 0, 0, 7, 36, 1, 1, 1, 1, 0, 11, 36, 2, 1, 4,
        2, 16, 1, 0x80, 0xbb, 0, 9, 5, 1, 9, 0x80, 1, 4, 0, 0, 7, 37, 1, 0, 0, 0, 0,
    ];
    let index = c.len();
    c.extend_from_slice(&hid[9..]);
    c[index + 2] = 2;
    let size = c.len() as u16;
    c[2..4].copy_from_slice(&size.to_le_bytes());
    c
}
pub(crate) type Reply = Arc<Mutex<TcpStream>>;
pub(crate) fn send(s: &Reply, data: &[u8]) -> io::Result<()> {
    s.lock()
        .map_err(|_| Error::other("Transport closed"))?
        .write_all(data)
}
const MAX: usize = 128;
pub struct Block {
    pcm: [u8; 12288],
    bytes: usize,
    descriptors: [u8; 48 + 16 * MAX],
    used: usize,
    writer: Reply,
}
impl Block {
    pub fn frames(&self) -> usize {
        self.bytes / 8
    }
    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.frames() as f64 / 48000.)
    }
    pub fn samples(&self) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.pcm[..self.bytes].as_chunks::<8>().0.iter().map(decode)
    }
    pub fn complete(self) -> io::Result<()> {
        send(&self.writer, &self.descriptors[..self.used])
    }
    pub(crate) fn receive(
        sock: &mut impl Read,
        writer: &Reply,
        h: &[u8; 48],
        n: usize,
        count: usize,
    ) -> io::Result<Self> {
        if !(1..=MAX).contains(&count) || n > 12288 || !n.is_multiple_of(8) {
            return Err(Error::other("Unsupported audio transfer size"));
        }
        let mut b = Self {
            pcm: [0; 12288],
            bytes: n,
            descriptors: [0; 48 + 16 * MAX],
            used: 48 + 16 * count,
            writer: writer.clone(),
        };
        sock.read_exact(&mut b.pcm[..n])?;
        let r = &mut b.descriptors[..b.used];
        sock.read_exact(&mut r[48..])?;
        r[3] = 3;
        r[4..8].copy_from_slice(&h[4..8]);
        r[24..36].copy_from_slice(&h[24..36]);
        let mut total = 0;
        for d in r[48..].as_chunks_mut::<16>().0 {
            let offset = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) as usize;
            let len = u32::from_be_bytes([d[4], d[5], d[6], d[7]]) as usize;
            if offset != total || len > 384 || !len.is_multiple_of(8) || total + len > n {
                return Err(Error::other("Malformed isochronous packet"));
            }
            total += len;
            d.copy_within(4..8, 8);
            d[12..].fill(0);
        }
        if total != n {
            return Err(Error::other("Incomplete audio packets"));
        }
        Ok(b)
    }
}
fn decode(frame: &[u8; 8]) -> [f32; 4] {
    let scale = 1.0 / 32768.;
    [
        0.,
        0.,
        i16::from_le_bytes([frame[4], frame[5]]) as f32 * scale,
        i16::from_le_bytes([frame[6], frame[7]]) as f32 * scale,
    ]
}
#[test]
fn pcm_rear_only() {
    assert_eq!(
        decode(&[255, 127, 255, 127, 0, 64, 0, 192]),
        [0., 0., 0.5, -0.5]
    );
}
