//! 界面绘制用到的小工具：标签配色、绘制、点击判定、文字截断与居中。
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, StrokeKind, Ui, Vec2};

use crate::config::Action;

/// 分组标签底色：按 k 缩放透明度（未选中/悬停/拖动时略有区别）
pub(crate) fn group_tag_bg(c: [u8; 4], k: f32) -> Color32 {
    let a = ((c[3] as f32) * k).clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], a)
}

/// 标签底色：未选中也按分组原色铺满（0.9.22 取消"未选中压到 35% / 加模版"），
/// 选中与否只靠左边/底部那条高亮指示条区分；悬停、拖起时在底色上轻轻提亮当反馈。
pub(crate) fn pill_bg(tag: [u8; 4], _on: bool, hover: bool, drag: bool) -> Color32 {
    if hover || drag {
        // 往白里混 12%：比原色亮一点，又不至于跟选中态撞成两种观感
        let lift = |v: u8| ((v as f32 * 0.88) + 255.0 * 0.12).clamp(0.0, 255.0) as u8;
        Color32::from_rgba_unmultiplied(lift(tag[0]), lift(tag[1]), lift(tag[2]), tag[3])
    } else {
        group_tag_bg(tag, 1.0)
    }
}

/// 标签文字色：一律用分组设定的原色（0.9.22 取消未选中压暗 55%、再往灰混 25% 的旧口径）
pub(crate) fn pill_fg(fg: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(fg[0], fg[1], fg[2], fg[3])
}

/// 选中标签的高亮条颜色（0.9.26）：显眼橙，竖版左侧竖条与横版下方横条共用同一个色值，
/// 避免两处再各写一遍、以后改色只改一处
pub(crate) const PILL_BAR: Color32 = Color32::from_rgb(255, 140, 0);

/// 竖版标签：一个字一行，选中态在左边缘加 2px 高亮指示条
pub(crate) fn paint_pill_v(
    p: &egui::Painter,
    rect: Rect,
    chars: &[char],
    fg: [u8; 4],
    fs: f32,
    fam: egui::FontFamily,
    on: bool,
    bg: Color32,
) {
    p.rect_filled(rect, 5.0, bg);
    let col = pill_fg(fg);
    let start_y = rect.center().y - (chars.len() as f32 * fs) * 0.5;
    for (k, ch) in chars.iter().enumerate() {
        let at = Pos2::new(rect.center().x, start_y + k as f32 * fs);
        let id = FontId::new(fs, fam.clone());
        p.text(at, Align2::CENTER_TOP, ch.to_string(), id.clone(), col);
        if on {
            p.text(
                at + Vec2::new(0.7, 0.0),
                Align2::CENTER_TOP,
                ch.to_string(),
                id,
                col,
            );
        }
    }
    if on {
        let bar = Rect::from_min_size(
            Pos2::new(rect.min.x + 1.0, rect.min.y + 4.0),
            Vec2::new(2.5, (rect.height() - 8.0).max(4.0)),
        );
        p.rect_filled(bar, 1.0, PILL_BAR);
    }
}

/// 横版标签：一行居中文字，选中态在底边加 2px 高亮指示条
pub(crate) fn paint_pill_h(
    p: &egui::Painter,
    rect: Rect,
    name: &str,
    fg: [u8; 4],
    fs: f32,
    fam: egui::FontFamily,
    on: bool,
    bg: Color32,
) {
    p.rect_filled(rect, 5.0, bg);
    let col = pill_fg(fg);
    let id = FontId::new(fs, fam);
    p.text(rect.center(), Align2::CENTER_CENTER, name, id.clone(), col);
    if on {
        p.text(
            rect.center() + Vec2::new(0.7, 0.0),
            Align2::CENTER_CENTER,
            name,
            id,
            col,
        );
        let bar = Rect::from_min_size(
            Pos2::new(rect.min.x + 4.0, rect.max.y - 3.0),
            Vec2::new((rect.width() - 8.0).max(4.0), 2.5),
        );
        p.rect_filled(bar, 1.0, PILL_BAR);
    }
}

/// 标签条两端的翻页箭头（竖版是上/下，横版是左/右）
pub(crate) fn paint_arrow(p: &egui::Painter, r: Rect, vertical: bool, back: bool, enabled: bool) {
    p.rect_filled(
        r,
        4.0,
        Color32::from_white_alpha(if enabled { 30 } else { 12 }),
    );
    let c = r.center();
    let col = if enabled {
        Color32::from_rgb(210, 222, 240)
    } else {
        Color32::from_white_alpha(70)
    };
    let s = 4.2;
    let (a, b, d) = if vertical && back {
        // 向上
        (
            Pos2::new(c.x - s, c.y + s * 0.5),
            Pos2::new(c.x, c.y - s * 0.5),
            Pos2::new(c.x + s, c.y + s * 0.5),
        )
    } else if vertical {
        // 向下
        (
            Pos2::new(c.x - s, c.y - s * 0.5),
            Pos2::new(c.x, c.y + s * 0.5),
            Pos2::new(c.x + s, c.y - s * 0.5),
        )
    } else if back {
        // 向左
        (
            Pos2::new(c.x + s * 0.5, c.y - s),
            Pos2::new(c.x - s * 0.5, c.y),
            Pos2::new(c.x + s * 0.5, c.y + s),
        )
    } else {
        // 向右
        (
            Pos2::new(c.x - s * 0.5, c.y - s),
            Pos2::new(c.x + s * 0.5, c.y),
            Pos2::new(c.x - s * 0.5, c.y + s),
        )
    };
    p.line_segment([a, b], Stroke::new(1.7, col));
    p.line_segment([b, d], Stroke::new(1.7, col));
}

/// 位置判定式点击：只看"松手点是否落在 rect 内"。/// 弹窗（子视口）关掉后 egui 的悬停/焦点状态可能还没跟上，用户点小按钮会被吞掉一次，
/// 这种按坐标判定的写法能把那一下补回来。
pub(crate) fn click_in(ui: &Ui, rect: Rect) -> bool {
    ui.input(|i| {
        i.pointer.button_released(egui::PointerButton::Primary)
            && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
    })
}

/// 磁块备注的浮层提示：贴在磁块上方（放不下就下方），并限制在面板内
pub(crate) fn draw_tip(ui: &Ui, anchor: Rect, text: &str) {
    let panel = ui.max_rect();
    let max_w = (panel.width() - 12.0).max(90.0).min(260.0);
    let p = ui.painter();
    let galley = p.layout(
        text.to_owned(),
        FontId::proportional(12.5),
        Color32::from_rgb(232, 238, 248),
        max_w - 14.0,
    );
    let pad = 7.0;
    let w = galley.size().x + pad * 2.0;
    let h = galley.size().y + pad * 2.0;
    let mut x = anchor.center().x - w * 0.5;
    let mut y = anchor.min.y - h - 5.0;
    if y < panel.min.y + 3.0 {
        y = anchor.max.y + 5.0;
    }
    x = x.clamp(
        panel.min.x + 3.0,
        (panel.max.x - w - 3.0).max(panel.min.x + 3.0),
    );
    y = y.clamp(
        panel.min.y + 3.0,
        (panel.max.y - h - 3.0).max(panel.min.y + 3.0),
    );
    let box_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
    p.rect_filled(
        box_rect.translate(Vec2::new(0.0, 2.0)),
        7.0,
        Color32::from_black_alpha(90),
    );
    p.rect_filled(box_rect, 7.0, Color32::from_rgb(34, 42, 58));
    p.rect_stroke(
        box_rect,
        7.0,
        Stroke::new(1.0, Color32::from_white_alpha(60)),
        StrokeKind::Inside,
    );
    p.galley(
        Pos2::new(box_rect.min.x + pad, box_rect.min.y + pad),
        galley,
        Color32::from_rgb(232, 238, 248),
    );
}

pub(crate) fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub(crate) fn auto_label(a: &Action) -> String {
    let raw = match a {
        Action::Program { path, .. } => path
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(path)
            .trim_end_matches(".exe")
            .trim_end_matches(".lnk")
            .to_string(),
        Action::Url { url } => url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or(url)
            .to_string(),
        Action::Command { cmd } => cmd.clone(),
        Action::Folder { path } => path
            .trim_end_matches(['\\', '/'])
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(path)
            .to_string(),
    };
    truncate(&raw, 10)
}

/// 手绘三个点（"⋯" 在系统黑体里缺字，只能自己画）
pub(crate) fn dots3(p: &egui::Painter, c: Pos2) {
    for k in -1..=1 {
        p.circle_filled(Pos2::new(c.x + k as f32 * 4.6, c.y), 1.7, Color32::WHITE);
    }
}

/// 磁块文字的字号自适应：`want` 装得下就用 `want`，装不下就二分找一个刚好放得下的大小
/// （换行宽度和 paint_centered 里的排版保持一致，所以这里算出来的尺寸不会再溢出方块）
pub(crate) fn fit_text_size(
    p: &egui::Painter,
    rect: Rect,
    text: &str,
    want: f32,
    fam: &egui::FontFamily,
) -> f32 {
    let wrap = (rect.width() - 8.0).max(20.0);
    let max_w = (rect.width() - 10.0).max(20.0);
    let max_h = (rect.height() - 10.0).max(16.0);
    let fits = |size: f32| -> bool {
        if text.is_empty() {
            return true;
        }
        let job = egui::text::LayoutJob::simple(
            text.to_owned(),
            FontId::new(size, fam.clone()),
            Color32::WHITE,
            wrap,
        );
        let g = p.layout_job(job);
        let s = g.size();
        s.x <= max_w && s.y <= max_h
    };
    if fits(want) {
        return want;
    }
    let (mut lo, mut hi) = (5.0f32, want);
    for _ in 0..14 {
        let mid = (lo + hi) * 0.5;
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo.clamp(5.0, want)
}

/// 在磁块正中画文字：自动换行、可选粗体、可选阴影
pub(crate) fn paint_centered(
    p: &egui::Painter,
    rect: Rect,
    text: &str,
    size: f32,
    fam: egui::FontFamily,
    color: Color32,
    bold: bool,
    shadow: Option<Color32>,
) {
    if text.is_empty() {
        return;
    }
    let wrap = (rect.width() - 8.0).max(20.0);
    let lh = size * 1.18;
    if let Some(sc) = shadow {
        let job = egui::text::LayoutJob::simple(
            text.to_owned(),
            FontId::new(size, fam.clone()),
            sc,
            wrap,
        );
        let g = p.layout_job(job);
        let pos = Pos2::new(
            rect.center().x - g.size().x * 0.5 + (size * 0.055).max(1.0),
            rect.center().y - g.size().y * 0.5 + (size * 0.07).max(1.0),
        );
        p.galley(pos, g, sc);
    }
    let job = egui::text::LayoutJob::simple(text.to_owned(), FontId::new(size, fam), color, wrap);
    let g = p.layout_job(job);
    let pos = Pos2::new(
        rect.center().x - g.size().x * 0.5,
        rect.center().y - g.size().y * 0.5,
    );
    // 粗体：同一串再叠画一遍，横向错开半像素，视觉上变粗
    if bold {
        p.galley(pos + Vec2::new(0.7, 0.0), g.clone(), color);
    }
    let _ = lh;
    p.galley(pos, g, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unselected_pill_uses_full_colour() {
        let tag = [200u8, 120, 80, 205];
        let on = pill_bg(tag, true, false, false);
        let off = pill_bg(tag, false, false, false);
        assert_eq!(on, off, "未选中不该再压暗，应与选中同色");
        assert_eq!(on.a(), 205);
        // Color32 存的是预乘值，比较前先换回非预乘（往返换算会有 1 的舍入）
        let u = off.to_srgba_unmultiplied();
        assert!((u[0] as i32 - 200).abs() <= 1, "r={}", u[0]);
        assert!((u[1] as i32 - 120).abs() <= 1, "g={}", u[1]);
        assert_eq!(u[3], 205);
        // 悬停只提亮、不改透明度
        let hov = pill_bg(tag, false, true, false);
        let h = hov.to_srgba_unmultiplied();
        assert!(h[0] >= u[0] && hov.a() == off.a(), "悬停提亮但保持不透明");
        // 文字一律用原色，不压 alpha、不往灰里混
        let fg = [240u8, 200, 160, 230];
        let c = pill_fg(fg).to_srgba_unmultiplied();
        assert!((c[0] as i32 - 240).abs() <= 1, "r={}", c[0]);
        assert_eq!(c[3], 230);
    }
}
