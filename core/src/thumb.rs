//! Small previews for the interface and the report, without decoding images.
//!
//! Camera thumbnails (Sony `Thmbnl/…T01.jpg`) are small and used as they are. Photos are often
//! 10 MB or more, so the JPEG thumbnail cameras embed in the EXIF block (IFD1) is used instead.

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// JPEG bytes to show for `path`: the whole file when it is at most `max_full` bytes, otherwise
/// the embedded EXIF thumbnail. `None` when the file is not a JPEG or has no thumbnail.
pub fn jpeg_preview(path: &Path, max_full: u64) -> Option<Vec<u8>> {
    let size = std::fs::metadata(path).ok()?.len();
    let mut f = File::open(path).ok()?;
    if size <= max_full {
        let mut data = Vec::with_capacity(size as usize);
        f.read_to_end(&mut data).ok()?;
        return data.starts_with(&[0xff, 0xd8]).then_some(data);
    }
    // the EXIF block sits at the start of the file and is at most 64 KB
    let mut head = vec![0u8; 128 * 1024];
    let n = read_up_to(&mut f, &mut head).ok()?;
    head.truncate(n);
    exif_thumbnail(&head)
}

fn read_up_to(f: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut total = 0;
    while total < buf.len() {
        match f.read(&mut buf[total..])? {
            0 => break,
            n => total += n,
        }
    }
    Ok(total)
}

/// The JPEG thumbnail stored in IFD1 of the EXIF block of a JPEG file start.
pub fn exif_thumbnail(jpeg: &[u8]) -> Option<Vec<u8>> {
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut i = 2;
    while i + 4 <= jpeg.len() && jpeg[i] == 0xff {
        let marker = jpeg[i + 1];
        if marker == 0xda || marker == 0xd9 {
            break; // image data starts: no more metadata
        }
        let len = u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]) as usize;
        let seg_end = (i + 2 + len).min(jpeg.len());
        if marker == 0xe1 && jpeg.get(i + 4..i + 10) == Some(b"Exif\0\0") {
            if let Some(t) = tiff_thumbnail(&jpeg[i + 10..seg_end]) {
                return Some(t);
            }
        }
        i = i + 2 + len;
    }
    None
}

fn tiff_thumbnail(t: &[u8]) -> Option<Vec<u8>> {
    let le = match t.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<u16> {
        let b = t.get(o..o + 2)?;
        Some(if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let b = t.get(o..o + 4)?;
        let a = [b[0], b[1], b[2], b[3]];
        Some(if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) })
    };
    let ifd0 = u32_at(4)? as usize;
    let n0 = u16_at(ifd0)? as usize;
    let ifd1 = u32_at(ifd0 + 2 + n0 * 12)? as usize;
    if ifd1 == 0 {
        return None;
    }
    let n1 = u16_at(ifd1)? as usize;
    let (mut off, mut len) = (None, None);
    for k in 0..n1 {
        let e = ifd1 + 2 + k * 12;
        match u16_at(e)? {
            0x0201 => off = Some(u32_at(e + 8)? as usize),
            0x0202 => len = Some(u32_at(e + 8)? as usize),
            _ => {}
        }
    }
    let (off, len) = (off?, len?);
    let data = t.get(off..off + len)?;
    data.starts_with(&[0xff, 0xd8]).then(|| data.to_vec())
}

/// Standard base64 (with padding), for data: URLs.
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JPEG start whose EXIF block carries `thumb` in IFD1, in the given byte order.
    fn jpeg_with_thumb(thumb: &[u8], le: bool) -> Vec<u8> {
        let w16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let w32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let mut tiff = vec![];
        tiff.extend_from_slice(if le { b"II" } else { b"MM" });
        tiff.extend_from_slice(&w16(42));
        tiff.extend_from_slice(&w32(8)); // IFD0 at 8
        // IFD0: one dummy entry, then the offset of IFD1
        tiff.extend_from_slice(&w16(1));
        tiff.extend_from_slice(&w16(0x010f));
        tiff.extend_from_slice(&w16(2));
        tiff.extend_from_slice(&w32(4));
        tiff.extend_from_slice(b"Sony");
        let ifd1 = 8 + 2 + 12 + 4;
        tiff.extend_from_slice(&w32(ifd1 as u32));
        // IFD1: offset and length of the thumbnail
        let data_at = ifd1 + 2 + 2 * 12 + 4;
        tiff.extend_from_slice(&w16(2));
        tiff.extend_from_slice(&w16(0x0201));
        tiff.extend_from_slice(&w16(4));
        tiff.extend_from_slice(&w32(1));
        tiff.extend_from_slice(&w32(data_at as u32));
        tiff.extend_from_slice(&w16(0x0202));
        tiff.extend_from_slice(&w16(4));
        tiff.extend_from_slice(&w32(1));
        tiff.extend_from_slice(&w32(thumb.len() as u32));
        tiff.extend_from_slice(&w32(0));
        tiff.extend_from_slice(thumb);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let mut out = vec![0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0x4a, 0x46]; // a small APP0 first
        out.extend_from_slice(&[0xff, 0xe1]);
        out.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&app1);
        out.extend_from_slice(&[0xff, 0xda, 0x00, 0x02]);
        out.extend_from_slice(&[0u8; 64]);
        out
    }

    #[test]
    fn finds_the_exif_thumbnail_in_both_byte_orders() {
        let thumb = [0xff, 0xd8, 1, 2, 3, 0xff, 0xd9];
        for le in [true, false] {
            assert_eq!(exif_thumbnail(&jpeg_with_thumb(&thumb, le)).as_deref(), Some(&thumb[..]));
        }
        assert_eq!(exif_thumbnail(b"\xff\xd8\xff\xda\x00\x02"), None);
        assert_eq!(exif_thumbnail(b"not a jpeg"), None);
    }

    #[test]
    fn base64_matches_reference() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
