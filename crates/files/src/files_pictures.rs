//! How large a picture is, from the start of its file. So apps can leave room before they load it.

use crate::files_model::image_type;

/// Cameras put a small preview and notes before the size.
pub(crate) const START: usize = 512 * 1024;

/// In pixels, as it is shown: a photo that was taken on its side is already turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
}

/// The type and size of a picture, from the first `START` bytes. Nothing for other files.
pub(crate) fn look(start: &[u8]) -> (Option<String>, Option<Pixels>) {
    let media_type = image_type(start);
    let size = match media_type {
        Some("image/png") => big_32(start, 16).zip(big_32(start, 20)),
        Some("image/gif") => little_16(start, 6).zip(little_16(start, 8)),
        Some("image/webp") => webp(start),
        Some("image/jpeg") => jpeg(start),
        _ => None,
    };
    let size = size.filter(|(width, height)| *width > 0 && *height > 0);
    (media_type.map(Into::into), size.map(|(width, height)| Pixels { width, height }))
}

fn bytes<const N: usize>(of: &[u8], at: usize) -> Option<[u8; N]> {
    of.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn big_16(of: &[u8], at: usize) -> Option<u32> {
    bytes(of, at).map(u16::from_be_bytes).map(u32::from)
}

fn big_32(of: &[u8], at: usize) -> Option<u32> {
    bytes(of, at).map(u32::from_be_bytes)
}

fn little_16(of: &[u8], at: usize) -> Option<u32> {
    bytes(of, at).map(u16::from_le_bytes).map(u32::from)
}

fn webp(file: &[u8]) -> Option<(u32, u32)> {
    const FOURTEEN_BITS: u32 = 0x3fff;
    match &bytes::<4>(file, 12)? {
        b"VP8 " => Some((little_16(file, 26)? & FOURTEEN_BITS, little_16(file, 28)? & FOURTEEN_BITS)),
        b"VP8L" => {
            let both = u32::from_le_bytes(bytes(file, 21)?);
            Some(((both & FOURTEEN_BITS) + 1, ((both >> 14) & FOURTEEN_BITS) + 1))
        }
        b"VP8X" => {
            let side = |at| {
                let [a, b, c] = bytes(file, at)?;
                Some(u32::from_le_bytes([a, b, c, 0]) + 1)
            };
            Some((side(24)?, side(27)?))
        }
        _ => None,
    }
}

fn jpeg(file: &[u8]) -> Option<(u32, u32)> {
    let (mut at, mut is_turned) = (2, false);
    loop {
        let [0xff, marker] = bytes(file, at)? else { return None };
        // Parts can have more of these between them.
        if marker == 0xff {
            at += 1;
            continue;
        }
        let part = at + 4;
        match marker {
            0xc4 | 0xc8 | 0xcc => {}
            0xc0..=0xcf => {
                let (height, width) = (big_16(file, part + 1)?, big_16(file, part + 3)?);
                return Some(if is_turned { (height, width) } else { (width, height) });
            }
            0xe1 if bytes(file, part) == Some(*b"Exif\0\0") => {
                is_turned |=
                    file.get(part + 6..).and_then(orientation).is_some_and(|way| (5..=8).contains(&way));
            }
            // The picture itself begins, and its size should have come before.
            0xd9 | 0xda => return None,
            _ => {}
        }
        at = at.checked_add(2)?.checked_add(big_16(file, at + 2)? as usize)?;
    }
}

/// From 5 on, the picture lies on its side.
fn orientation(notes: &[u8]) -> Option<u32> {
    const ORIENTATION: u32 = 0x0112;
    let is_little = match &bytes::<2>(notes, 0)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let short = |at| if is_little { little_16(notes, at) } else { big_16(notes, at) };
    let first = bytes(notes, 4)?;
    let first = if is_little { u32::from_le_bytes(first) } else { u32::from_be_bytes(first) } as usize;
    let count = short(first)? as usize;
    let note = |number: usize| first.checked_add(2 + number * 12);
    let found = (0..count).filter_map(note).find(|at| short(*at) == Some(ORIENTATION))?;
    short(found.checked_add(8)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(file: &[u8]) -> Option<(u32, u32)> {
        look(file).1.map(|Pixels { width, height }| (width, height))
    }

    fn jpeg(notes: &[u8]) -> Vec<u8> {
        let part = |marker: u8, content: &[u8]| {
            let length = u16::try_from(content.len() + 2).unwrap().to_be_bytes();
            [&[0xff, marker], &length[..], content].concat()
        };
        // 640 wide and 480 high.
        let frame = [8, 1, 0xe0, 2, 0x80, 3];
        [
            vec![0xff, 0xd8],
            part(0xe0, b"JFIF"),
            part(0xe1, notes),
            part(0xc4, &[1, 2]),
            vec![0xff],
            part(0xc2, &frame),
        ]
        .concat()
    }

    #[test]
    fn each_type_says_its_size() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x02\x80\0\0\x01\xe0";
        let lossy = b"RIFF1234WEBPVP8 5678\0\0\0\x9d\x01\x2a\x80\x02\xe0\x01";
        let lossless = b"RIFF1234WEBPVP8L5678\x2f\x7f\xc2\x77\0";
        let extended = b"RIFF1234WEBPVP8X5678\0\0\0\0\x7f\x02\0\xdf\x01\0";
        let files: [&[u8]; 6] =
            [png, b"GIF89a\x80\x02\xe0\x01", lossy, lossless, extended, &jpeg(b"nothing")];
        for file in files {
            assert_eq!(size(file), Some((640, 480)), "{file:?}");
            for end in 0..file.len() {
                // Half a file must never be a problem.
                assert!(matches!(size(&file[..end]), None | Some((640, 480))), "{end} of {file:?}");
            }
        }
    }

    #[test]
    fn a_photo_taken_on_its_side_is_already_turned() {
        let little = |way: u8| {
            [b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0", &[way, 0, 0, 0][..]].concat()
        };
        let big = |way: u8| {
            [b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01", &[0, way, 0, 0][..]].concat()
        };
        for (way, expected) in [(1, (640, 480)), (3, (640, 480)), (6, (480, 640)), (8, (480, 640))] {
            assert_eq!(size(&jpeg(&little(way))), Some(expected), "{way}");
            assert_eq!(size(&jpeg(&big(way))), Some(expected), "{way}");
        }
    }

    #[test]
    fn what_makes_no_sense_has_no_size() {
        for file in [
            &b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\0\0\0\0\0"[..],
            b"\xff\xd8\xff\xd9",
            b"\xff\xd8\xff\xe1\0\0",
            b"text",
            b"",
        ] {
            assert_eq!(size(file), None, "{file:?}");
        }
        assert_eq!(size(&jpeg(b"Exif\0\0II\x2a\0\xff\xff\xff\xff")), Some((640, 480)));
    }
}
