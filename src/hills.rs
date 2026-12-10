use sha2::{Digest, Sha256};

const STRIP_WIDTH: usize = 640;
const STRIP_HEIGHT: usize = 48;
const MINI_WIDTH: usize = 160;
const MINI_HEIGHT: usize = 14;
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

fn bins(times: &[i64], first: i64, last: i64, count: usize) -> Vec<f64> {
    let mut bins = vec![0; count];
    for time in times {
        let i = (time - first) * count as i64 / (last - first).max(1);
        bins[(i as usize).min(count - 1)] += 1;
    }
    let top = bins.iter().copied().max().unwrap_or(0).max(1);
    bins.iter()
        .map(|&n| (f64::from(n) / f64::from(top)).sqrt())
        .collect()
}

fn hill(bins: &[f64], at: f64, spread: f64) -> f64 {
    bins.iter()
        .enumerate()
        .map(|(i, height)| height * (-((at - i as f64) / spread).powi(2)).exp())
        .sum()
}

pub fn strip(name: &str, times: &[i64]) -> Vec<u8> {
    let first = times.iter().copied().min().unwrap_or(0);
    let last = times.iter().copied().max().unwrap_or(0);
    let bins = bins(times, first, last, 64);
    let seed = Sha256::digest(name.as_bytes());
    let columns: Vec<(f64, f64)> = (0..STRIP_WIDTH)
        .map(|x| {
            let x = x as f64;
            let near = hill(&bins, x / STRIP_WIDTH as f64 * 63.0, 1.6) / 2.0;
            let wide = x / f64::from(40 + seed[0] % 50) + f64::from(seed[1]);
            let narrow = x / f64::from(13 + seed[2] % 17) + f64::from(seed[3]);
            let far = 0.45 + 0.2 * wide.sin() + 0.12 * narrow.sin();
            (0.08 + 0.8 * near.min(1.0), far)
        })
        .collect();
    png(STRIP_WIDTH, STRIP_HEIGHT, |x, y| {
        let up = (STRIP_HEIGHT - y) as f64 / STRIP_HEIGHT as f64;
        let (near, far) = columns[x];
        let density = if up < near {
            if up > near - 0.12 { 11 } else { 15 }
        } else if up < far {
            4
        } else {
            0
        };
        BAYER[y % 4][x % 4] < density
    })
}

pub fn mini(times: &[i64], first: i64, last: i64) -> Vec<u8> {
    let bins = bins(times, first, last, MINI_WIDTH);
    let levels: Vec<f64> = (0..MINI_WIDTH)
        .map(|x| hill(&bins, x as f64, 1.2) * (MINI_HEIGHT - 2) as f64 * 0.8)
        .collect();
    png(MINI_WIDTH, MINI_HEIGHT, |x, y| {
        y == MINI_HEIGHT - 1 || (MINI_HEIGHT - y) as f64 <= levels[x].min(MINI_HEIGHT as f64)
    })
}

fn png(width: usize, height: usize, set: impl Fn(usize, usize) -> bool) -> Vec<u8> {
    let mut rows = Vec::new();
    for y in 0..height {
        rows.push(0);
        for left in (0..width).step_by(8) {
            let byte = (0..8).fold(0, |byte, i| byte << 1 | u8::from(set(left + i, y)));
            rows.push(byte);
        }
    }
    let mut header = [0; 13];
    header[..4].copy_from_slice(&(width as u32).to_be_bytes());
    header[4..8].copy_from_slice(&(height as u32).to_be_bytes());
    header[8..10].copy_from_slice(&[1, 3]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"PLTE", &[0; 6]);
    chunk(&mut png, b"tRNS", &[0, 255]);
    chunk(&mut png, b"IDAT", &zlib(&rows));
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend((data.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend(kind);
    png.extend(data);
    let crc = !png[start..].iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 * (crc & 1))
        })
    });
    png.extend(crc.to_be_bytes());
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let len = data.len() as u16;
    let mut out = vec![0x78, 0x01, 0x01];
    out.extend(len.to_le_bytes());
    out.extend((!len).to_le_bytes());
    out.extend(data);
    let (a, b) = data.iter().fold((1, 0), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65521;
        (a, (b + a) % 65521)
    });
    out.extend((b << 16 | a).to_be_bytes());
    out
}
