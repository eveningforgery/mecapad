//! The icon, drawn in code: a coloured disc with a white cross (the cross-shaped dead zone).
//! Shared by the tray (one colour per state) and by the build script (the program's file icon).

/// Colours of the states.
pub const GREEN: (u8, u8, u8) = (0x22, 0xB8, 0x5F);
pub const GRAY: (u8, u8, u8) = (0x7C, 0x84, 0x90);
pub const ORANGE: (u8, u8, u8) = (0xF0, 0x93, 0x1B);
pub const RED: (u8, u8, u8) = (0xE0, 0x3E, 0x3E);

/// Premultiplied BGRA pixels, top row first, `size` x `size`.
pub fn render(size: usize, rgb: (u8, u8, u8)) -> Vec<u8> {
    const SS: usize = 4; // 4 x 4 samples per pixel
    let s = size as f64;
    let c = s / 2.0;
    let radius = s / 2.0 - 0.5;
    let (bar_w, bar_l) = (s * 0.17, s * 0.58);
    let mut out = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let (mut disc, mut cross) = (0u32, 0u32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let dx = x as f64 + (sx as f64 + 0.5) / SS as f64 - c;
                    let dy = y as f64 + (sy as f64 + 0.5) / SS as f64 - c;
                    if dx * dx + dy * dy <= radius * radius {
                        disc += 1;
                        let vertical = dx.abs() <= bar_w / 2.0 && dy.abs() <= bar_l / 2.0;
                        let horizontal = dy.abs() <= bar_w / 2.0 && dx.abs() <= bar_l / 2.0;
                        if vertical || horizontal {
                            cross += 1;
                        }
                    }
                }
            }
            let n = (SS * SS) as f64;
            let white = cross as f64 / n;
            let colour = (disc - cross) as f64 / n;
            let i = (y * size + x) * 4;
            out[i] = (rgb.2 as f64 * colour + 255.0 * white).round() as u8;
            out[i + 1] = (rgb.1 as f64 * colour + 255.0 * white).round() as u8;
            out[i + 2] = (rgb.0 as f64 * colour + 255.0 * white).round() as u8;
            out[i + 3] = (disc as f64 / n * 255.0).round() as u8;
        }
    }
    out
}

/// A `.ico` file holding the icon at several sizes (32-bit images with an empty mask).
#[allow(dead_code)]
pub fn ico_file(sizes: &[usize], rgb: (u8, u8, u8)) -> Vec<u8> {
    let mut images: Vec<Vec<u8>> = Vec::new();
    for &size in sizes {
        let pixels = render(size, rgb);
        let mask_row = size.div_ceil(32) * 4;
        let mut img = Vec::with_capacity(40 + pixels.len() + mask_row * size);
        img.extend(40u32.to_le_bytes());
        img.extend((size as i32).to_le_bytes());
        img.extend((size as i32 * 2).to_le_bytes()); // colour image + mask
        img.extend(1u16.to_le_bytes());
        img.extend(32u16.to_le_bytes());
        img.extend([0u8; 24]);
        // a .ico stores straight (not premultiplied) alpha, bottom row first
        for y in (0..size).rev() {
            for x in 0..size {
                let p = &pixels[(y * size + x) * 4..][..4];
                let a = p[3] as f64 / 255.0;
                let un = |v: u8| if a > 0.0 { (v as f64 / a).round().min(255.0) as u8 } else { 0 };
                img.extend([un(p[0]), un(p[1]), un(p[2]), p[3]]);
            }
        }
        img.extend(std::iter::repeat_n(0u8, mask_row * size));
        images.push(img);
    }
    let mut out = Vec::new();
    out.extend(0u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend((images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (img, &size) in images.iter().zip(sizes) {
        out.extend([if size >= 256 { 0 } else { size as u8 }, if size >= 256 { 0 } else { size as u8 }, 0, 0]);
        out.extend(1u16.to_le_bytes());
        out.extend(32u16.to_le_bytes());
        out.extend((img.len() as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
        offset += img.len();
    }
    for img in images {
        out.extend(img);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disc_with_a_white_cross() {
        let px = render(32, GREEN);
        let at = |x: usize, y: usize| &px[(y * 32 + x) * 4..][..4];
        assert_eq!(at(0, 0)[3], 0, "corners are transparent");
        assert_eq!(at(16, 16), &[255, 255, 255, 255], "the centre is the white cross");
        assert_eq!(at(8, 8), &[GREEN.2, GREEN.1, GREEN.0, 255], "between the arms: the state colour");
        let ico = ico_file(&[16, 32], GREEN);
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 2, 0]);
        assert_eq!(ico.len(), 6 + 32 + (40 + 16 * 16 * 4 + 4 * 16) + (40 + 32 * 32 * 4 + 4 * 32));
    }
}
