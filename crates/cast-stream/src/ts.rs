//! Minimal MPEG-TS muxer: one H.264 video and one AAC (ADTS) audio elementary stream.

const PACKET: usize = 188;
pub(crate) const PMT_PID: u16 = 0x1000;
pub(crate) const VIDEO_PID: u16 = 0x0100;
pub(crate) const AUDIO_PID: u16 = 0x0101;
const STREAM_H264: u8 = 0x1B;
const STREAM_AAC_ADTS: u8 = 0x0F;
/// Presentation offset ahead of the program clock, in 90 kHz ticks (700 ms).
pub(crate) const PTS_OFFSET: u64 = 63_000;

/// Header fields of one PES packet.
pub(crate) struct Pes {
    pub(crate) pid: u16,
    pub(crate) stream_id: u8,
    pub(crate) pts: u64,
    pub(crate) pcr: Option<u64>,
    pub(crate) random_access: bool,
}

#[derive(Default)]
pub(crate) struct Muxer {
    counters: [u8; 4],
}

impl Muxer {
    fn counter(&mut self, pid: u16) -> u8 {
        let slot = match pid {
            0 => 0,
            PMT_PID => 1,
            VIDEO_PID => 2,
            _ => 3,
        };
        let value = self.counters[slot];
        self.counters[slot] = (value + 1) & 0x0F;
        value
    }

    /// PAT and PMT, written at the start of every segment.
    pub(crate) fn tables(&mut self, out: &mut Vec<u8>) {
        let pat = section(
            0x00,
            1,
            &[0x00, 0x01, 0xE0 | (PMT_PID >> 8) as u8, PMT_PID as u8],
        );
        self.psi(0, &pat, out);
        let mut pmt = vec![0xE0 | (VIDEO_PID >> 8) as u8, VIDEO_PID as u8, 0xF0, 0x00];
        for (kind, pid) in [(STREAM_H264, VIDEO_PID), (STREAM_AAC_ADTS, AUDIO_PID)] {
            pmt.extend_from_slice(&[kind, 0xE0 | (pid >> 8) as u8, pid as u8, 0xF0, 0x00]);
        }
        let pmt = section(0x02, 1, &pmt);
        self.psi(PMT_PID, &pmt, out);
    }

    fn psi(&mut self, pid: u16, section: &[u8], out: &mut Vec<u8>) {
        let mut packet = [0xFFu8; PACKET];
        packet[0] = 0x47;
        packet[1] = 0x40 | (pid >> 8) as u8;
        packet[2] = pid as u8;
        packet[3] = 0x10 | self.counter(pid);
        packet[4] = 0x00; // pointer field
        packet[5..5 + section.len()].copy_from_slice(section);
        out.extend_from_slice(&packet);
    }

    /// One PES packet split into TS packets. `pcr` is written in the first packet when set.
    pub(crate) fn pes(&mut self, header: Pes, payload: &[u8], out: &mut Vec<u8>) {
        let Pes {
            pid,
            stream_id,
            pts,
            pcr,
            random_access,
        } = header;
        let mut pes = Vec::with_capacity(payload.len() + 14);
        pes.extend_from_slice(&[0x00, 0x00, 0x01, stream_id]);
        let length = payload.len() + 8;
        // Video PES may exceed 64 KiB: length 0 means unbounded.
        let field = if stream_id == 0xE0 || length > 0xFFFF {
            0
        } else {
            length
        };
        pes.extend_from_slice(&(field as u16).to_be_bytes());
        pes.extend_from_slice(&[0x80, 0x80, 0x05]);
        pes.extend_from_slice(&timestamp(0x20, pts));
        pes.extend_from_slice(payload);

        let mut rest = pes.as_slice();
        let mut first = true;
        while !rest.is_empty() {
            // Adaptation field body (after its length byte): flags, optional PCR, stuffing.
            let mut adaptation: Option<Vec<u8>> = None;
            if first && (pcr.is_some() || random_access) {
                let mut body = vec![if random_access { 0x40 } else { 0x00 }];
                if let Some(pcr) = pcr {
                    body[0] |= 0x10;
                    body.extend_from_slice(&pcr_bytes(pcr));
                }
                adaptation = Some(body);
            }
            let room = |adaptation: &Option<Vec<u8>>| match adaptation {
                None => PACKET - 4,
                Some(body) => PACKET - 5 - body.len(),
            };
            if rest.len() < room(&adaptation) {
                let body = adaptation.get_or_insert_with(Vec::new);
                // A 0-length adaptation field is just the length byte; otherwise flags come first.
                let missing = PACKET - 5 - body.len() - rest.len();
                if missing > 0 {
                    if body.is_empty() {
                        body.push(0x00);
                        body.extend(std::iter::repeat_n(0xFF, missing - 1));
                    } else {
                        body.extend(std::iter::repeat_n(0xFF, missing));
                    }
                }
            }
            let take = rest.len().min(room(&adaptation));
            let mut packet = Vec::with_capacity(PACKET);
            packet.push(0x47);
            packet.push(if first { 0x40 } else { 0x00 } | (pid >> 8) as u8);
            packet.push(pid as u8);
            let control = if adaptation.is_some() { 0x30 } else { 0x10 };
            packet.push(control | self.counter(pid));
            if let Some(body) = &adaptation {
                packet.push(body.len() as u8);
                packet.extend_from_slice(body);
            }
            packet.extend_from_slice(&rest[..take]);
            debug_assert_eq!(packet.len(), PACKET, "packet size");
            out.extend_from_slice(&packet);
            rest = &rest[take..];
            first = false;
        }
    }
}

fn section(table_id: u8, id: u16, body: &[u8]) -> Vec<u8> {
    let length = body.len() + 5 + 4;
    let mut out = vec![table_id, 0xB0 | ((length >> 8) as u8 & 0x0F), length as u8];
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&[0xC1, 0x00, 0x00]);
    out.extend_from_slice(body);
    let crc = crc32(&out);
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

fn timestamp(marker: u8, ts: u64) -> [u8; 5] {
    let ts = ts & 0x1_FFFF_FFFF;
    [
        marker | (((ts >> 30) as u8 & 0x07) << 1) | 1,
        (ts >> 22) as u8,
        (((ts >> 15) as u8 & 0x7F) << 1) | 1,
        (ts >> 7) as u8,
        ((ts as u8 & 0x7F) << 1) | 1,
    ]
}

fn pcr_bytes(pcr: u64) -> [u8; 6] {
    let base = pcr & 0x1_FFFF_FFFF;
    [
        (base >> 25) as u8,
        (base >> 17) as u8,
        (base >> 9) as u8,
        (base >> 1) as u8,
        ((base as u8 & 0x01) << 7) | 0x7E,
        0x00,
    ]
}

/// CRC-32/MPEG-2 used by PSI sections.
pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04C1_1DB7
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_mpeg2_reference() {
        assert_eq!(crc32(b"123456789"), 0x0376_E6E7);
    }

    #[test]
    fn tables_are_two_packets_with_valid_crc() {
        let mut out = Vec::new();
        Muxer::default().tables(&mut out);
        assert_eq!(out.len(), 2 * PACKET);
        for packet in out.chunks(PACKET) {
            assert_eq!(packet[0], 0x47);
            let length = (usize::from(packet[6] & 0x0F) << 8) | usize::from(packet[7]);
            let section = &packet[5..8 + length];
            assert_eq!(crc32(section), 0, "CRC over section including CRC is zero");
        }
    }

    #[test]
    fn pes_fills_whole_packets_and_keeps_continuity() {
        for size in [1usize, 100, 170, 171, 183, 184, 1000, 70_000] {
            let mut muxer = Muxer::default();
            let mut out = Vec::new();
            let payload = vec![0xAB; size];
            muxer.pes(
                Pes {
                    pid: VIDEO_PID,
                    stream_id: 0xE0,
                    pts: 90_000,
                    pcr: Some(90_000),
                    random_access: true,
                },
                &payload,
                &mut out,
            );
            assert_eq!(out.len() % PACKET, 0, "size {size}");
            let mut expected = 0u8;
            let mut carried = 0usize;
            for packet in out.chunks(PACKET) {
                assert_eq!(packet[0], 0x47);
                assert_eq!(packet[3] & 0x0F, expected);
                expected = (expected + 1) & 0x0F;
                let start = if packet[3] & 0x20 != 0 {
                    5 + usize::from(packet[4])
                } else {
                    4
                };
                carried += PACKET - start;
            }
            assert_eq!(carried, size + 14, "PES bytes carried for size {size}");
        }
    }
}
