//! 磁块悬停动效（轻量 / 立体加深）
//!
//! 只改“画出来的样子”，不动布局和命中区：磁块被悬停时视觉上上浮、微放大、带投影；
//! 立体加深再加两层侧壁、描边发光、影子随指针做一点点视差。
//! 全部靠 egui 自带的圆角矩形 + 线性模糊阴影，没有贴图、没有缓存，内存开销为 0。

use crate::config::HoverFx;
use egui::epaint::RectShape;
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

/// 悬停系数 t（0 = 常态，1 = 完全悬浮）对应的视觉矩形
pub fn visual_rect(base: Rect, fx: HoverFx, t: f32) -> Rect {
    if fx == HoverFx::None || t <= 0.001 {
        return base;
    }
    let (lift, grow) = match fx {
        HoverFx::Deep => (6.0, 0.020),
        _ => (4.0, 0.015),
    };
    base.translate(Vec2::new(0.0, -lift * t))
        .expand2(base.size() * grow * t)
}

/// 影子相对指针的横向视差（只有立体加深才开）
fn parallax(base: Rect, ptr: Option<Pos2>, t: f32) -> f32 {
    let Some(q) = ptr else { return 0.0 };
    let half = (base.width() * 0.5).max(1.0);
    ((q.x - base.center().x) / half).clamp(-1.0, 1.0) * 2.0 * t
}

fn darken(c: Color32, k: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        (c.r() as f32 * k) as u8,
        (c.g() as f32 * k) as u8,
        (c.b() as f32 * k) as u8,
        c.a(),
    )
}

fn rect_shape(rect: Rect, cr: CornerRadius, fill: Color32, blur: f32) -> Shape {
    Shape::Rect(RectShape {
        rect,
        corner_radius: cr,
        fill,
        stroke: Stroke::NONE,
        stroke_kind: StrokeKind::Inside,
        round_to_pixels: None,
        blur_width: blur,
        brush: None,
        angle: 0.0,
    })
}

/// 拖动时在块下方叠一层更远更浓的投影，做出“被拎起来”的分离感。
/// 磁块和分组标签共用：`strength` 0..1 控制浓度。
pub fn paint_lift_shadow(p: &Painter, vis: Rect, radius: f32, strength: f32) {
    let cr: CornerRadius = radius.into();
    let sh = vis.translate(Vec2::new(0.0, 7.0)).expand2(Vec2::splat(2.0));
    p.add(rect_shape(
        sh,
        cr,
        Color32::from_black_alpha((130.0 * strength) as u8),
        13.0,
    ));
}

/// 画一块磁块的底板（影子 / 侧壁 / 主体 / 提亮 / 描边），文字由调用方按 `visual` 排
pub fn paint_tile(
    p: &Painter,
    base: Rect,
    visual: Rect,
    radius: f32,
    bg: Color32,
    fx: HoverFx,
    t: f32,
    ptr: Option<Pos2>,
) {
    let cr: CornerRadius = radius.into();
    if fx != HoverFx::None && t > 0.01 {
        let dx = if fx == HoverFx::Deep {
            parallax(base, ptr, t)
        } else {
            0.0
        };
        // 投影：越悬浮越远、越糊、越浓
        let sh = visual
            .translate(Vec2::new(dx, 3.0 + 2.5 * t))
            .expand2(Vec2::splat(1.0 + t));
        p.add(rect_shape(
            sh,
            cr,
            Color32::from_black_alpha((70.0 * t) as u8),
            9.0,
        ));
        if fx == HoverFx::Deep {
            // 两层侧壁：靠下的更暗，做出“块有厚度”
            for (off, k) in [(2.0f32, 0.62f32), (1.0, 0.78)] {
                p.add(rect_shape(
                    visual.translate(Vec2::new(dx * 0.45, off * t)),
                    cr,
                    darken(bg, k),
                    0.0,
                ));
            }
        }
    }
    p.add(rect_shape(visual, cr, bg, 0.0));
    if fx != HoverFx::None && t > 0.01 {
        // 受光面整体提亮
        p.rect_filled(visual, cr, Color32::from_white_alpha((14.0 * t) as u8));
        if fx == HoverFx::Deep {
            p.rect_stroke(
                visual,
                cr,
                Stroke::new(1.0, Color32::from_white_alpha((70.0 * t) as u8)),
                StrokeKind::Inside,
            );
        }
    }
}
