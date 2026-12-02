//! Elementary stream helpers: H.264 Annex B access units and AAC ADTS frames.

/// NAL unit types inside an Annex B access unit.
pub(crate) fn nal_types(au: &[u8]) -> Vec<u8> {
    let mut types = Vec::new();
    let mut i = 0;
    while i + 3 < au.len() {
        let start = if au[i..].starts_with(&[0, 0, 1]) {
            Some(i + 3)
        } else if au[i..].starts_with(&[0, 0, 0, 1]) {
            Some(i + 4)
        } else {
            None
        };
        match start {
            Some(header) if header < au.len() => {
                types.push(au[header] & 0x1F);
                i = header + 1;
            }
            _ => i += 1,
        }
    }
    types
}

/// Split NAL units (with their start codes) to cache SPS and PPS.
pub(crate) fn nal_units(au: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= au.len() {
        if au[i..].starts_with(&[0, 0, 1]) {
            let begin = if i > 0 && au[i - 1] == 0 { i - 1 } else { i };
            starts.push(begin);
            i += 3;
        } else {
            i += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(n, &begin)| &au[begin..starts.get(n + 1).copied().unwrap_or(au.len())])
        .collect()
}

pub(crate) const AUD: [u8; 6] = [0, 0, 0, 1, 0x09, 0xF0];

/// Length of every ADTS frame in a buffer, or None if the buffer is not whole ADTS frames.
pub(crate) fn adts_frames(data: &[u8]) -> Option<Vec<&[u8]>> {
    let mut frames = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        if rest.len() < 7 || rest[0] != 0xFF || rest[1] & 0xF6 != 0xF0 {
            return None;
        }
        let length = (usize::from(rest[3] & 0x03) << 11)
            | (usize::from(rest[4]) << 3)
            | usize::from(rest[5] >> 5);
        if length < 7 || length > rest.len() {
            return None;
        }
        frames.push(&rest[..length]);
        rest = &rest[length..];
    }
    Some(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_nal_types_with_short_and_long_start_codes() {
        let au = [
            0, 0, 0, 1, 0x09, 0xF0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 9,
        ];
        assert_eq!(nal_types(&au), vec![9, 7, 8, 5]);
        assert_eq!(nal_units(&au).len(), 4);
    }

    #[test]
    fn splits_adts_frames_and_rejects_garbage() {
        let frame = |len: usize| {
            let mut f = vec![
                0xFF,
                0xF1,
                0x50,
                0x80 | ((len >> 11) as u8 & 0x03),
                (len >> 3) as u8,
                ((len as u8 & 0x07) << 5) | 0x1F,
                0xFC,
            ];
            f.resize(len, 0);
            f
        };
        let mut data = frame(20);
        data.extend(frame(30));
        assert_eq!(adts_frames(&data).unwrap().len(), 2);
        assert!(adts_frames(&[1, 2, 3]).is_none());
    }
}
