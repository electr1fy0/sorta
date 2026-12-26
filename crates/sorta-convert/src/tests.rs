use super::*;

/// A picture of 40 by 20 pixels, see-through on the right and red on the left.
const PICTURE: &[u8] = include_bytes!("../testdata/half.png");

fn folder(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    (dir, path)
}

#[test]
fn only_pictures_of_another_kind_are_converted() {
    for name in ["IMG_1.HEIC", "a.png", "scan.TIFF", "b.bmp", "c.webp"] {
        assert!(applies(name, Format::Jpg), "{name}");
    }
    for name in ["a.jpg", "a.JPEG", "a.gif", "a.svg", "a.pdf", "heic", "a.cr2"] {
        assert!(!applies(name, Format::Jpg), "{name}");
    }
    assert!(applies("a.jpg", Format::Png) && !applies("a.png", Format::Png));
    assert_eq!(Format::parse(".JPEG"), Some(Format::Jpg));
    assert_eq!(Format::parse("gif"), None);
}

#[test]
fn a_png_becomes_a_jpeg_and_back() {
    let (dir, png) = folder("half.png");
    std::fs::write(&png, PICTURE).unwrap();
    let jpg = dir.path().join("half.jpg");
    convert(&png, &jpg, Format::Jpg).unwrap();
    assert!(std::fs::read(&jpg).unwrap().starts_with(&[0xff, 0xd8, 0xff]));
    let back = dir.path().join("back.png");
    convert(&jpg, &back, Format::Png).unwrap();
    assert!(std::fs::read(&back).unwrap().starts_with(b"\x89PNG"));
    let picture = image::open(&back).unwrap().to_rgb8();
    assert_eq!((picture.width(), picture.height()), (40, 20));
    let (red, clear) = (picture.get_pixel(5, 5).0, picture.get_pixel(35, 5).0);
    assert!(red[0] > 180 && red[1] < 80, "{red:?}");
    assert!(clear.iter().all(|channel| *channel > 240), "see-through turns white, not {clear:?}");
}

/// Only a Mac can make a HEIC file to try.
#[cfg(target_os = "macos")]
#[test]
fn a_heic_becomes_a_jpeg_and_a_png() {
    let (dir, png) = folder("half.png");
    std::fs::write(&png, PICTURE).unwrap();
    let heic = dir.path().join("half.heic");
    let mut sips = std::process::Command::new("sips");
    let made = sips.args(["-s", "format", "heic"]).arg(&png).arg("--out").arg(&heic).output().unwrap();
    assert!(made.status.success() && heic.exists());
    for format in Format::ALL {
        let out = dir.path().join(format!("out.{}", format.ending()));
        convert(&heic, &out, format).unwrap();
        let picture = image::open(&out).unwrap();
        assert_eq!((picture.width(), picture.height()), (40, 20), "{format:?}");
    }
}

#[test]
fn a_file_that_is_no_picture_says_why() {
    let (dir, path) = folder("broken.png");
    std::fs::write(&path, "not a picture").unwrap();
    assert!(convert(&path, &dir.path().join("broken.jpg"), Format::Jpg).is_err());
}

#[test]
fn pictures_with_several_frames_are_known() {
    let (_dir, path) = folder("a.png");
    std::fs::write(&path, PICTURE).unwrap();
    assert!(!has_frames(&path));
    let moving = [&PICTURE[..33], &[0, 0, 0, 8], b"acTL", &[0; 12], &PICTURE[33..]].concat();
    std::fs::write(&path, moving).unwrap();
    assert!(has_frames(&path));

    let tiff = |pages: u32| {
        let mut data = b"II*\0\x08\0\0\0".to_vec();
        for page in 1..=pages {
            data.extend([0, 0]);
            let next = if page == pages { 0 } else { data.len() as u32 + 4 };
            data.extend(next.to_le_bytes());
        }
        data.resize(64, 0);
        data
    };
    let (_dir, path) = folder("a.tif");
    std::fs::write(&path, tiff(1)).unwrap();
    assert!(!has_frames(&path));
    std::fs::write(&path, tiff(2)).unwrap();
    assert!(has_frames(&path));
    // Also under another name, and as a BigTIFF.
    let (_dir, path) = folder("scan.jpg");
    std::fs::write(&path, tiff(2)).unwrap();
    assert!(has_frames(&path));
    let big = |pages: u64| {
        let mut data = b"II+\0\x08\0\0\0\x10\0\0\0\0\0\0\0".to_vec();
        for page in 1..=pages {
            data.extend(0u64.to_le_bytes());
            let next = if page == pages { 0 } else { data.len() as u64 + 8 };
            data.extend(next.to_le_bytes());
        }
        data.resize(64, 0);
        data
    };
    let (_dir, path) = folder("big.tif");
    std::fs::write(&path, big(1)).unwrap();
    assert!(!has_frames(&path));
    std::fs::write(&path, big(2)).unwrap();
    assert!(has_frames(&path));
}

#[test]
fn details_are_found_in_a_heic_file() {
    let boxed = |name: &[u8], inside: &[u8]| [&(inside.len() as u32 + 8).to_be_bytes()[..], name, inside].concat();
    let entry = boxed(b"infe", &[&[2, 0, 0, 0, 0, 7, 0, 0][..], b"Exif", &[0]].concat());
    let items = boxed(b"iinf", &[&[0, 0, 0, 0, 0, 1][..], &entry].concat());
    let payload = [&[0, 0, 0, 6][..], b"Exif\0\0", b"MM\0*here"].concat();
    let places = |at: u32| {
        let head = [0, 0, 0, 0, 0x44, 0, 0, 1, 0, 7, 0, 0, 0, 1];
        boxed(b"iloc", &[&head[..], &at.to_be_bytes(), &(payload.len() as u32).to_be_bytes()].concat())
    };
    let file = |at| {
        let meta = boxed(b"meta", &[&[0, 0, 0, 0][..], &items, &places(at)].concat());
        [boxed(b"ftyp", b"heic"), meta].concat()
    };
    let at = file(0).len() as u32 + 8;
    let file = [file(at), boxed(b"mdat", &payload)].concat();
    assert_eq!(heif::exif(&file).unwrap(), b"MM\0*here");
    assert_eq!(heif::exif(b"not a heic"), None);
    assert_eq!(heif::exif(&file[..file.len() - 9]), None);
}
