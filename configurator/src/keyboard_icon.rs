//! Plain keyboard shared by the desktop window and Windows executable.
pub fn rgba(size: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    // Sample on a 32-unit grid. Fewer keys keep the small sizes legible.
    let compact = size <= 20;
    for y in 0..size {
        for x in 0..size {
            let (mut body, mut ink) = (0u32, 0u32);
            for sy in 0..4 {
                for sx in 0..4 {
                    let unit = |n| (n as f32 + 0.5) * 8. / size as f32;
                    let x = unit(x * 4 + sx);
                    let y = unit(y * 4 + sy);
                    let dx = ((x - 16.).abs() - 12.).max(0.);
                    let dy = ((y - 16.).abs() - 7.).max(0.);
                    if dx * dx + dy * dy > 16. {
                        continue;
                    }
                    body += 1;
                    let key = if compact {
                        (3.0..29.).contains(&x)
                            && (9.0..19.).contains(&y)
                            && (x - 3.) % 6. < 3.
                            && (y - 9.) % 6. < 3.
                    } else {
                        (3.0..29.).contains(&x)
                            && (9.0..19.).contains(&y)
                            && (x - 3.) % 4. < 2.
                            && (y - 9.) % 4. < 2.
                    };
                    ink += u32::from(key || ((9.0..23.).contains(&x) && (21.0..24.).contains(&y)));
                }
            }
            let channel = |light, dark| ((light * (body - ink) + dark * ink) / body.max(1)) as u8;
            pixels.extend([
                channel(188, 32),
                channel(177, 33),
                channel(241, 39),
                (body * 255 / 16) as u8,
            ]);
        }
    }
    pixels
}
