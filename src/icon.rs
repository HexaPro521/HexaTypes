/// Draws the app icon: a hexagon with a text caret. Shared with build.rs.
pub fn rgba(size: u32) -> Vec<u8> {
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    const N: u32 = 4;
    for y in 0..size {
        for x in 0..size {
            let (mut a, mut w) = (0u32, 0u32);
            for i in 0..N * N {
                let u = ((x * N + i % N) as f32 + 0.5) / (size * N) as f32 * 2.0 - 1.0;
                let v = ((y * N + i / N) as f32 + 0.5) / (size * N) as f32 * 2.0 - 1.0;
                let (p, q) = (u.abs(), v.abs());
                if p < 0.84 && p * 0.5 + q * 0.866 < 0.84 {
                    a += 1;
                    let stem = p < 0.075 && q < 0.44;
                    let serif = p < 0.24 && q > 0.36 && q < 0.48;
                    w += (stem || serif) as u32;
                }
            }
            let t = y as f32 / size as f32;
            let mix = |from: f32, to: f32| {
                let base = from + (to - from) * t;
                let f = if a == 0 { 0.0 } else { w as f32 / a as f32 };
                (base + (255.0 - base) * f) as u8
            };
            px.extend([mix(46.0, 20.0), mix(160.0, 104.0), mix(190.0, 160.0), (a * 255 / (N * N)) as u8]);
        }
    }
    px
}
