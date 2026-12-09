//! Builds profile icons from the Claude icon installed on this machine.
#[cfg_attr(windows, allow(unused_imports))]
use crate::error::{Error, Result, err};
use crate::profile::{Color, Paths};
use image::{Rgba, RgbaImage, imageops};
use std::path::Path;

const SIZE: u32 = 1024;
const BADGE: u32 = 360;
const BADGE_MARGIN: u32 = 40;
const BADGE_OFFSET: u32 = 30;

fn hue(color: Color) -> Option<f32> {
    Some(match color {
        Color::Orange => return None,
        Color::Red => 0.,
        Color::Amber => 42.,
        Color::Green => 155.,
        Color::Cyan => 188.,
        Color::Blue => 218.,
        Color::Violet => 265.,
        Color::Pink => 330.,
    })
}

/// Same lightness and saturation, new hue. Greys and white have no hue, so they do not change.
fn with_hue(p: &Rgba<u8>, hue: f32) -> Rgba<u8> {
    let max = p[0].max(p[1]).max(p[2]) as f32;
    let min = p[0].min(p[1]).min(p[2]) as f32;
    let channel = |shift: f32| {
        let k = (shift + hue / 60.).rem_euclid(6.);
        (max - (max - min) * k.min(4. - k).clamp(0., 1.)).round() as u8
    };
    Rgba([channel(5.), channel(3.), channel(1.), p[3]])
}

/// With a badge, the original icon gets a white disc holding it; without, the icon is recoloured.
pub fn compose(base: &RgbaImage, color: Color, badge: Option<&RgbaImage>) -> RgbaImage {
    let mut out = imageops::resize(base, SIZE, SIZE, imageops::FilterType::Lanczos3);
    if let Some(badge) = badge {
        let at = (SIZE - BADGE - BADGE_OFFSET) as i64;
        imageops::overlay(&mut out, &disc(badge), at, at);
    } else if let Some(h) = hue(color) {
        out.pixels_mut().for_each(|p| *p = with_hue(p, h));
    }
    out
}

fn disc(badge: &RgbaImage) -> RgbaImage {
    let mut d = RgbaImage::from_pixel(BADGE, BADGE, Rgba([255; 4]));
    let room = (BADGE - 2 * BADGE_MARGIN) as f32;
    let scale = room / badge.width().max(badge.height()) as f32;
    let fit = |v: u32| ((v as f32 * scale) as u32).max(1);
    let logo = imageops::resize(badge, fit(badge.width()), fit(badge.height()), imageops::FilterType::Lanczos3);
    imageops::overlay(&mut d, &logo, ((BADGE - logo.width()) / 2) as i64, ((BADGE - logo.height()) / 2) as i64);
    let r = BADGE as f32 / 2.;
    for (x, y, p) in d.enumerate_pixels_mut() {
        let edge = r - (x as f32 + 0.5 - r).hypot(y as f32 + 0.5 - r);
        p[3] = (edge.clamp(0., 1.) * 255.) as u8;
    }
    d
}

#[cfg(target_os = "macos")]
fn sips(format: &str, resize: &[&str], from: &Path, to: &Path) -> Result<()> {
    let ok = std::process::Command::new("/usr/bin/sips").args(["-s", "format", format]).args(resize).arg(from).arg("--out").arg(to).output()?.status.success();
    if ok && to.exists() { Ok(()) } else { err("icon_failed", from.display()) }
}

#[cfg(target_os = "macos")]
pub fn read_icns(icns: &Path) -> Result<RgbaImage> {
    let png = std::env::temp_dir().join(format!("claude-profile-{}.png", uuid::Uuid::new_v4()));
    let img = sips("png", &[], icns, &png).and_then(|_| load(&png));
    let _ = std::fs::remove_file(&png);
    img
}

#[cfg(target_os = "macos")]
pub fn claude_icon(paths: &Paths) -> Result<RgbaImage> {
    read_icns(&paths.claude_app.join("Contents/Resources/electron.icns"))
}

/// The square logo shipped in the Claude package.
#[cfg(windows)]
pub fn claude_icon(paths: &Paths) -> Result<RgbaImage> {
    load(&crate::win::claude_icon_file(&paths.claude_app))
}

pub fn load(file: &Path) -> Result<RgbaImage> {
    decode(&std::fs::read(file)?)
}

pub fn decode(bytes: &[u8]) -> Result<RgbaImage> {
    image::load_from_memory(bytes).map(|i| i.to_rgba8()).map_err(|e| Error::new("icon_failed", e))
}

pub fn encode(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut out = std::io::Cursor::new(vec![]);
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| Error::new("icon_failed", e))?;
    Ok(out.into_inner())
}

pub fn small(img: &RgbaImage) -> RgbaImage {
    imageops::resize(img, 160, 160, imageops::FilterType::Lanczos3)
}

#[cfg(target_os = "macos")]
pub fn to_icns(png: &Path, out: &Path) -> Result<()> {
    // sips cannot write a 1024-pixel icns from a 72 dpi image.
    sips("icns", &["-Z", "512"], png, out)
}

/// A Windows icon with the sizes the taskbar and Start menu use.
pub fn to_ico(png: &Path, out: &Path) -> Result<()> {
    use image::codecs::ico::{IcoEncoder, IcoFrame};
    let img = load(png)?;
    let fail = |e: image::ImageError| Error::new("icon_failed", e);
    let frames = [256, 64, 48, 32, 24, 16]
        .into_iter()
        .map(|s| {
            let small = imageops::resize(&img, s, s, imageops::FilterType::Lanczos3);
            IcoFrame::as_png(small.as_raw(), s, s, image::ExtendedColorType::Rgba8).map_err(fail)
        })
        .collect::<Result<Vec<_>>>()?;
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut bytes = vec![];
    IcoEncoder::new(&mut bytes).encode_images(&frames).map_err(fail)?;
    Ok(std::fs::write(out, bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORANGE: Rgba<u8> = Rgba([0xd9, 0x77, 0x57, 255]);
    const WHITE: Rgba<u8> = Rgba([255; 4]);

    fn base() -> RgbaImage {
        RgbaImage::from_fn(SIZE, SIZE, |x, y| {
            if x < 100 && y < 100 {
                Rgba([0; 4])
            } else if x.abs_diff(512) < 100 && y.abs_diff(512) < 100 {
                WHITE
            } else {
                ORANGE
            }
        })
    }

    fn hue(p: &Rgba<u8>) -> f32 {
        let [r, g, b] = [p[0] as f32, p[1] as f32, p[2] as f32];
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let h = if max == r { (g - b) / (max - min) } else if max == g { 2. + (b - r) / (max - min) } else { 4. + (r - g) / (max - min) };
        (h * 60.).rem_euclid(360.)
    }

    #[test]
    fn recolours_only_coloured_pixels() {
        let v = compose(&base(), Color::Violet, None);
        assert!((hue(v.get_pixel(200, 200)) - 265.).abs() <= 3., "{:?}", v.get_pixel(200, 200));
        assert_eq!((v.get_pixel(512, 512), v.get_pixel(10, 10)[3]), (&WHITE, 0));
        assert_eq!(compose(&base(), Color::Orange, None), base());
    }

    #[test]
    fn badge_is_added_on_the_original_icon() {
        let red = RgbaImage::from_pixel(64, 64, Rgba([255, 0, 0, 255]));
        let b = compose(&base(), Color::Violet, Some(&red));
        assert_eq!(b.get_pixel(814, 814), &Rgba([255, 0, 0, 255]));
        assert_eq!(b.get_pixel(814, 640), &WHITE);
        assert_eq!(b.get_pixel(200, 200), &ORANGE);
    }

    #[test]
    fn icon_becomes_ico() {
        let d = tempfile::tempdir().unwrap();
        let png = d.path().join("i.png");
        std::fs::write(&png, encode(&base()).unwrap()).unwrap();
        let ico = d.path().join("x/i.ico");
        to_ico(&png, &ico).unwrap();
        let back = image::load_from_memory_with_format(&std::fs::read(&ico).unwrap(), image::ImageFormat::Ico).unwrap();
        assert_eq!(back.width(), 256);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn full_size_icon_becomes_icns() {
        let d = tempfile::tempdir().unwrap();
        let png = d.path().join("i.png");
        std::fs::write(&png, encode(&base()).unwrap()).unwrap();
        to_icns(&png, &d.path().join("i.icns")).unwrap();
        assert_eq!(read_icns(&d.path().join("i.icns")).unwrap().get_pixel(250, 250)[0], 255);
    }

    #[test]
    fn wide_badge_keeps_its_proportions() {
        let red = RgbaImage::from_pixel(200, 50, Rgba([255, 0, 0, 255]));
        let b = compose(&base(), Color::Orange, Some(&red));
        assert_eq!(b.get_pixel(814, 814), &Rgba([255, 0, 0, 255]));
        assert_eq!(b.get_pixel(814, 900), &WHITE);
    }
}

#[cfg(test)]
mod preview {
    use super::*;

    /// Contact sheet of the 8 colours, to look at: cargo test sheet -- --ignored
    #[test]
    #[ignore]
    fn sheet() {
        let base = claude_icon(&Paths::system()).unwrap();
        let mut s = RgbaImage::from_pixel(8 * 220, 220, Rgba([13, 20, 38, 255]));
        for (i, c) in [Color::Orange, Color::Red, Color::Amber, Color::Green, Color::Cyan, Color::Blue, Color::Violet, Color::Pink].into_iter().enumerate() {
            let icon = imageops::resize(&compose(&base, c, None), 200, 200, imageops::FilterType::Lanczos3);
            imageops::overlay(&mut s, &icon, i as i64 * 220 + 10, 10);
        }
        s.save(std::env::var("SHEET").unwrap()).unwrap();
    }
}
