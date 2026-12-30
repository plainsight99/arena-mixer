//! Picture files: unpacked to plain RGBA in sRGB, the right way up.
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::io::Cursor;
use std::path::Path;

pub struct Still {
    /// The size of the picture in the file; `data` can be smaller.
    pub width: u32,
    pub height: u32,
    /// The size of `data`.
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

/// Read a picture. No side of `data` is longer than `max`.
pub fn read(path: &str, max: u32) -> Result<Still, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let heic = Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("heic"));
    let bytes = if heic { by_the_system(&bytes)? } else { bytes };
    let say = |e: image::ImageError| e.to_string();
    // what is in the file counts, not its name
    let mut from = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?.into_decoder().map_err(say)?;
    let turn = from.orientation().map_err(say)?;
    let profile = from.icc_profile().ok().flatten();
    let mut img = DynamicImage::from_decoder(from).map_err(say)?;
    img.apply_orientation(turn);
    let (width, height) = (img.width(), img.height());
    if width.max(height) > max {
        img = img.resize(max, max, image::imageops::FilterType::Triangle);
    }
    let img = img.into_rgba8();
    let (w, h) = img.dimensions();
    let mut data = img.into_raw();
    if let Some(p) = profile {
        to_srgb(&mut data, &p);
    }
    Ok(Still { width, height, w, h, data })
}

/// Colours of another colour space (a phone's Display P3, Adobe RGB). A profile that can't be used is left alone.
fn to_srgb(data: &mut Vec<u8>, profile: &[u8]) {
    use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
    let Ok(from) = ColorProfile::new_from_slice(profile) else { return };
    if from.color_space != DataColorSpace::Rgb {
        return;
    }
    let Ok(t) = from.create_transform_8bit(Layout::Rgba, &ColorProfile::new_srgb(), Layout::Rgba, TransformOptions::default()) else { return };
    let mut out = vec![0; data.len()];
    if t.transform(data, &mut out).is_ok() {
        *data = out;
    }
}

/// HEIC (photos of an iPhone) is unpacked by macOS, which hands it back as a PNG.
#[cfg(target_os = "macos")]
fn by_the_system(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use objc2::AnyThread;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
    use objc2_foundation::{NSData, NSDictionary};
    objc2::rc::autoreleasepool(|_| {
        let img = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes)).ok_or("macOS can't open this picture")?;
        let tiff = img.TIFFRepresentation().ok_or("macOS can't unpack this picture")?;
        let rep = NSBitmapImageRep::imageRepWithData(&tiff).ok_or("macOS can't unpack this picture")?;
        let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
        Ok(png.ok_or("macOS can't unpack this picture")?.to_vec())
    })
}

#[cfg(not(target_os = "macos"))]
fn by_the_system(_: &[u8]) -> Result<Vec<u8>, String> {
    Err("HEIC pictures only open on a Mac: save it as JPEG or PNG".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, Rgba, RgbaImage};

    fn file(name: &str, bytes: &[u8]) -> String {
        let p = std::env::temp_dir().join(format!("arena-still-{}-{name}", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        p.to_string_lossy().into()
    }

    fn open(name: &str, bytes: &[u8], max: u32) -> Result<Still, String> {
        let p = file(name, bytes);
        let r = read(&p, max);
        std::fs::remove_file(p).unwrap();
        r
    }

    /// Red at the left, half transparent green at the right.
    fn two() -> RgbaImage {
        RgbaImage::from_fn(64, 32, |x, _| if x < 32 { Rgba([255, 0, 0, 255]) } else { Rgba([0, 255, 0, 128]) })
    }

    #[test]
    fn pictures_come_out_as_they_are() {
        let mut png = Cursor::new(vec![]);
        two().write_to(&mut png, image::ImageFormat::Png).unwrap();
        // the name says something else
        let s = open("a.jpg", png.get_ref(), 8192).unwrap();
        assert_eq!((s.width, s.height, s.w, s.h), (64, 32, 64, 32));
        assert_eq!(s.data, two().into_raw());
        let s = open("b.png", png.get_ref(), 16).unwrap();
        assert_eq!((s.width, s.height, s.w, s.h, s.data.len()), (64, 32, 16, 8, 16 * 8 * 4), "made smaller, but it knows its size");
        assert!(open("c.png", b"no picture", 8192).is_err());
        assert!(read("/not/there.png", 8192).is_err());
    }

    /// A photo with red at the left that says: turn me to the right by 90 degrees.
    fn turned() -> Vec<u8> {
        let mut jpg = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 95).write_image(DynamicImage::from(two()).to_rgb8().as_raw(), 64, 32, image::ExtendedColorType::Rgb8).unwrap();
        let exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let mut turned = jpg[..2].to_vec();
        turned.extend([0xff, 0xe1]);
        turned.extend((exif.len() as u16 + 2).to_be_bytes());
        turned.extend(exif);
        turned.extend(&jpg[2..]);
        turned
    }

    fn red_is_on_top(s: &Still) {
        assert_eq!((s.w, s.h), (32, 64));
        assert!(s.data[0] > 200 && s.data[1] < 60 && s.data[63 * 32 * 4] < 60, "{:?}", &s.data[..4]);
    }

    #[test]
    fn a_turned_photo_stands_upright() {
        red_is_on_top(&open("d.jpg", &turned(), 8192).unwrap());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn so_does_a_photo_of_an_iphone() {
        let (jpg, heic) = (file("f.jpg", &turned()), file("f.heic", b""));
        let made = std::process::Command::new("/usr/bin/sips").args(["-s", "format", "heic", &jpg, "--out", &heic]).output().unwrap();
        assert!(made.status.success());
        red_is_on_top(&read(&heic, 8192).unwrap());
        [jpg, heic].iter().for_each(|p| std::fs::remove_file(p).unwrap());
    }

    #[test]
    fn colours_of_a_phone_are_brought_to_srgb() {
        let p3 = moxcms::ColorProfile::new_display_p3().encode().unwrap();
        let px = RgbaImage::from_pixel(4, 4, Rgba([200, 100, 100, 255]));
        let mut png = vec![];
        let mut e = image::codecs::png::PngEncoder::new(&mut png);
        e.set_icc_profile(p3).unwrap();
        e.write_image(px.as_raw(), 4, 4, image::ExtendedColorType::Rgba8).unwrap();
        let s = open("e.png", &png, 8192).unwrap();
        // Display P3 (200, 100, 100) is about (214, 95, 97) in sRGB
        let near = |i: usize, v: i32| (i32::from(s.data[i]) - v).abs() <= 3;
        assert!(near(0, 214) && near(1, 95) && near(2, 97) && s.data[3] == 255, "{:?}", &s.data[..4]);
    }
}
