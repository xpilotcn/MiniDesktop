//! 壁纸背景：图片按 cover 缩放 + CPU 盒式模糊 + 遮罩（在 app 里叠一层黑色 alpha）。

use egui::{ColorImage, Context, TextureHandle, TextureOptions, Vec2};

use crate::config::{BgMode, Config};

pub struct Wallpaper {
    key: String,
    /// 上次生成纹理用的像素尺寸（面板尺寸小幅抖动时不重建，省一次整图解码）
    size: (u32, u32),
    tex: Option<TextureHandle>,
    pub err: Option<String>,
}

impl Wallpaper {
    pub fn new() -> Self {
        Wallpaper {
            key: String::new(),
            size: (0, 0),
            tex: None,
            err: None,
        }
    }

    pub fn texture(&self) -> Option<&TextureHandle> {
        self.tex.as_ref()
    }

    /// 配置或面板尺寸变化时重算纹理
    pub fn sync(&mut self, ctx: &Context, cfg: &Config, panel: Vec2) {
        if cfg.bg_mode != BgMode::Image || cfg.bg_image.trim().is_empty() {
            self.key.clear();
            self.size = (0, 0);
            self.tex = None;
            return;
        }
        let ppp = ctx.pixels_per_point();
        let w = ((panel.x * ppp).round() as u32).clamp(32, 3000);
        let h = ((panel.y * ppp).round() as u32).clamp(32, 3000);
        let key = format!("{}|{:.1}", cfg.bg_image, cfg.bg_blur);
        // 尺寸只差几像素就当没变：调面板尺寸/换分组时会连着重解码整张图，没必要
        let close = (w as i64 - self.size.0 as i64).abs() <= 4
            && (h as i64 - self.size.1 as i64).abs() <= 4;
        if key == self.key && close {
            return;
        }
        self.key = key;
        self.size = (w, h);
        match build(&cfg.bg_image, w, h, cfg.bg_blur) {
            Ok(img) => {
                self.err = None;
                self.tex = Some(ctx.load_texture("md_wall", img, TextureOptions::LINEAR));
            }
            Err(e) => {
                self.err = Some(e);
                self.tex = None;
            }
        }
    }
}

fn build(path: &str, w: u32, h: u32, blur: f32) -> Result<ColorImage, String> {
    let src = image::open(path).map_err(|e| format!("壁纸读取失败：{e}"))?;
    let (sw, sh) = (src.width().max(1), src.height().max(1));
    // cover：先按短边放大，再居中裁剪
    let scale = (w as f32 / sw as f32).max(h as f32 / sh as f32);
    let dw = (sw as f32 * scale).round().max(1.0) as u32;
    let dh = (sh as f32 * scale).round().max(1.0) as u32;
    let mut big = image::imageops::resize(&src, dw, dh, image::imageops::FilterType::Triangle);
    let cw = w.min(dw);
    let ch = h.min(dh);
    let ox = (dw - cw) / 2;
    let oy = (dh - ch) / 2;
    let mut img = image::imageops::crop(&mut big, ox, oy, cw, ch).to_image();

    let r = blur.round().clamp(0.0, 48.0) as u32;
    if r > 0 {
        box_blur(img.as_mut(), cw, ch, r);
    }
    let rgba = img.as_raw().to_vec();
    Ok(ColorImage::from_rgba_unmultiplied(
        [cw as usize, ch as usize],
        &rgba,
    ))
}

/// 可分离盒式模糊（前缀和实现），跑两遍近似高斯；边缘 clamp
fn box_blur(buf: &mut [u8], w: u32, h: u32, r: u32) {
    let (w, h) = (w as usize, h as usize);
    if w < 2 || h < 2 || r == 0 {
        return;
    }
    let r = r as usize;
    let mut tmp = buf.to_vec();
    let mut pre = vec![0u32; w.max(h) + 1];

    for _ in 0..2 {
        // 横向
        for y in 0..h {
            let row = y * w * 4;
            for ch in 0..3 {
                pre[0] = 0;
                for x in 0..w {
                    pre[x + 1] = pre[x] + buf[row + x * 4 + ch] as u32;
                }
                for x in 0..w {
                    let a = x.saturating_sub(r);
                    let b = (x + r).min(w - 1);
                    let sum = pre[b + 1] - pre[a];
                    tmp[row + x * 4 + ch] = (sum / (b - a + 1) as u32) as u8;
                }
            }
        }
        // 纵向
        for x in 0..w {
            for ch in 0..3 {
                pre[0] = 0;
                for y in 0..h {
                    pre[y + 1] = pre[y] + tmp[(y * w + x) * 4 + ch] as u32;
                }
                for y in 0..h {
                    let a = y.saturating_sub(r);
                    let b = (y + r).min(h - 1);
                    let sum = pre[b + 1] - pre[a];
                    buf[(y * w + x) * 4 + ch] = (sum / (b - a + 1) as u32) as u8;
                }
            }
        }
    }
}
