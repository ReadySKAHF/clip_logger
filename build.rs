use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    const W: i32 = 32;
    const H: i32 = 32;
    let mut pixels = [0u32; (W * H) as usize];

    let set_px = |buf: &mut [u32], x: i32, y: i32, r: u8, g: u8, b: u8, a: u8| {
        if x >= 0 && x < W && y >= 0 && y < H {
            buf[(y * W + x) as usize] =
                ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
        }
    };

    let fill_round_rect =
        |buf: &mut [u32], x0: i32, y0: i32, x1: i32, y1: i32, rad: i32, r: u8, g: u8, b: u8| {
            for y in y0..y1 {
                for x in x0..x1 {
                    let dx = if x < x0 + rad {
                        x0 + rad - x
                    } else if x >= x1 - rad {
                        x - (x1 - rad - 1)
                    } else {
                        0
                    };
                    let dy = if y < y0 + rad {
                        y0 + rad - y
                    } else if y >= y1 - rad {
                        y - (y1 - rad - 1)
                    } else {
                        0
                    };
                    if dx * dx + dy * dy <= rad * rad {
                        set_px(buf, x, y, r, g, b, 255);
                    }
                }
            }
        };

    fill_round_rect(&mut pixels, 5, 5, 27, 30, 3, 20, 95, 175);
    fill_round_rect(&mut pixels, 6, 6, 26, 29, 2, 38, 150, 240);
    fill_round_rect(&mut pixels, 8, 9, 24, 27, 1, 244, 247, 252);
    fill_round_rect(&mut pixels, 11, 14, 21, 16, 0, 70, 95, 125);
    fill_round_rect(&mut pixels, 11, 18, 21, 20, 0, 70, 95, 125);
    fill_round_rect(&mut pixels, 11, 22, 18, 24, 0, 70, 95, 125);
    fill_round_rect(&mut pixels, 12, 2, 20, 6, 1, 130, 145, 165);
    fill_round_rect(&mut pixels, 13, 3, 19, 6, 1, 215, 225, 236);
    fill_round_rect(&mut pixels, 10, 4, 22, 10, 1, 120, 135, 155);
    fill_round_rect(&mut pixels, 11, 5, 21, 9, 1, 220, 230, 240);

    // Собираем валидный 32x32 RGBA .ico файл
    let mut ico = Vec::with_capacity(4286);
    let data_size: u32 = 40 + (W * H * 4) as u32 + (W * H / 8) as u32;

    // ICONDIR (6 байт)
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());

    // ICONDIRENTRY (16 байт)
    ico.push(W as u8);
    ico.push(H as u8);
    ico.push(0);
    ico.push(0);
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&data_size.to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());

    // BITMAPINFOHEADER (40 байт)
    ico.extend_from_slice(&40u32.to_le_bytes());
    ico.extend_from_slice(&W.to_le_bytes());
    ico.extend_from_slice(&(H * 2).to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&0u32.to_le_bytes());
    ico.extend_from_slice(&((W * H * 4 + W * H / 8) as u32).to_le_bytes());
    ico.extend_from_slice(&[0u8; 16]);

    // Пиксели в .ico хранятся снизу вверх
    for y in (0..H).rev() {
        for x in 0..W {
            ico.extend_from_slice(&pixels[(y * W + x) as usize].to_le_bytes());
        }
    }
    // AND-маска
    ico.extend_from_slice(&vec![0u8; (W * H / 8) as usize]);

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let ico_path = out_dir.join("app.ico");
    fs::write(&ico_path, ico).unwrap();

    let mut res = winresource::WindowsResource::new();
    res.set_icon(ico_path.to_str().unwrap());
    res.compile().unwrap();
}