//! Each decoded picture is shared by index across the tray, page and undo history.
use super::*;
pub(super) const WORDS: &[&str] = &[
    "Eric", "mamma", "dada", "pup", "toy", "cat", "dog", "car", "sun", "sky", "fish", "ball",
];

pub(super) struct Picture {
    pub theme: Buffer<u8>,
    name: Buffer<u8>,
    pub image: image::Image,
}

fn entries(
    path: &[u8],
    kind: u64,
    mut visit: impl FnMut(&[u8], &[u8]) -> Result<()>,
) -> Result<()> {
    let dir = fs::open(path, p::FS_DIRECTORY, p::FS_ENUMERATE, None)?;
    let mut cookie = 0;
    let mut bytes = [0; 256];
    while let Some(entry) = fs::enumerate(&dir, cookie, &mut bytes)? {
        cookie = entry.next_cookie;
        let name = &bytes[..entry.name_bytes as usize];
        if entry.kind != kind || name.starts_with(b".") || core::str::from_utf8(name).is_err() {
            continue;
        }
        let mut full = Buffer::new();
        full.append(path)?;
        full.append(b"/")?;
        full.append(name)?;
        visit(name, &full)?;
    }
    Ok(())
}

fn decode(path: &[u8]) -> Result<image::Image> {
    let file = fs::open(path, p::FS_REGULAR, p::FS_READ | p::FS_METADATA, None)?;
    let bytes = fs::read_regular_bytes_limited(&file, 4 * 1024 * 1024)?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(-74);
    }
    image::Image::first_frame_bounded(&bytes, 1024)
}

pub(super) fn load(home: &[u8]) -> Result<(Buffer<Picture>, bool)> {
    let mut pics = Buffer::new();
    let mut skipped = false;
    let mut personal = Buffer::new();
    personal.append(home)?;
    personal.append(b"/Stickers")?;
    // Reserve a finite share of resident memory for the gallery. The system
    // collection gets priority so a large personal folder can't displace it.
    let mut remaining: usize = 32 * 1024 * 1024;
    for root in [b"/usr/share/stickers".as_slice(), &personal] {
        let scan = entries(root, p::FS_DIRECTORY_KIND, |theme, dir| {
            let result = entries(dir, p::FS_FILE_KIND, |name, path| {
                if !name
                    .last_chunk::<4>()
                    .is_some_and(|s| s.eq_ignore_ascii_case(b".png"))
                {
                    return Ok(());
                }
                let Ok(image) = decode(path) else {
                    skipped = true;
                    return Ok(());
                };
                let Some(left) = remaining.checked_sub(image.pixels().len() * 4) else {
                    skipped = true;
                    return Ok(());
                };
                let mut pic = Picture {
                    theme: Buffer::new(),
                    name: Buffer::new(),
                    image,
                };
                pic.theme.append(theme)?;
                pic.name.append(name)?;
                pics.reserve_additional(1)?;
                pics.push(pic);
                remaining = left;
                Ok(())
            });
            skipped |= result.is_err();
            Ok(())
        });
        skipped |= !matches!(scan, Ok(()) | Err(-2));
    }
    let rank = |pic: &Picture| {
        (
            &*pic.theme != b"Vehicles",
            !matches!(&*pic.name, b"airplane.png" | b"car.png" | b"train.png"),
        )
    };
    pics.sort_unstable_by(|a, b| {
        (rank(a).0, &*a.theme, rank(a).1, &*a.name).cmp(&(
            rank(b).0,
            &*b.theme,
            rank(b).1,
            &*b.name,
        ))
    });
    Ok((pics, skipped))
}

#[cfg(test)]
pub(super) fn test_picture() -> Picture {
    Picture {
        theme: Buffer::new(),
        name: Buffer::new(),
        image: image::Image::first_frame(include_bytes!(
            "../../config/stickers/Vehicles/airplane.png"
        ))
        .unwrap(),
    }
}
