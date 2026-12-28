//! 四行 × 8 格的取色板：前 31 格是预设色，最后一格（第 32 格）是自定义（可设透明）。
//! 色块固定 30px 见方：弹窗宽度反过来由它推算（见 `dialogs::DLG_W`），
//! 色板整体缩进到"控件列"，左右与文本框、下拉框对齐。

use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

/// 每行几个色块
pub const COLS: usize = 8;

/// 色块边长（px）
pub const CELL: f32 = 30.0;

/// 一行色块的总宽（含间隔），弹窗宽度按它 + 标签列算出
pub const fn pal_w() -> f32 {
    COLS as f32 * CELL + (COLS as f32 - 1.0) * SPACE
}

/// 磁块 / 文字常用的 31 个预设色（4 行 × 8 格里的前 31 格）
pub const PRESETS: [[u8; 3]; 31] = [
    // 第一行：红 → 青蓝
    [244, 67, 54],   // 红
    [255, 112, 67],  // 橙
    [255, 160, 0],   // 琥珀
    [255, 193, 7],   // 黄
    [139, 195, 74],  // 草绿
    [67, 160, 71],   // 绿
    [38, 166, 154],  // 青
    [0, 172, 193],   // 青蓝
    // 第二行：蓝 → 蓝灰
    [66, 165, 245],  // 蓝
    [92, 107, 192],  // 靛
    [171, 71, 188],  // 紫
    [236, 64, 122],  // 粉
    [216, 27, 96],   // 玫红
    [141, 110, 99],  // 棕
    [109, 76, 65],   // 深棕
    [120, 144, 156], // 蓝灰
    // 第三行：沉稳色 + 明度锚点
    [84, 110, 122],  // 钢蓝
    [69, 90, 100],   // 深灰
    [38, 50, 56],    // 近黑
    [240, 240, 240], // 白
    [176, 190, 197], // 浅灰
    [158, 158, 158], // 中灰
    [46, 94, 78],    // 墨绿
    [33, 60, 110],   // 深蓝
    // 第四行：深色与柔和色
    [30, 42, 74],    // 藏青
    [122, 44, 52],   // 酒红
    [106, 112, 58],  // 橄榄
    [178, 223, 219], // 浅青
    [255, 224, 178], // 米粉
    [149, 117, 205], // 薰衣草
    [0, 121, 107],   // 深青
];

/// 文字颜色专用色板：纯白放第一格（最常用），其余预设整体后移一位，
/// 原来那格 [240,240,240] 的"白"撤掉，免得出现两个白。总数仍是 31 格保持 4 行 × 8。
pub const TEXT_PRESETS: [[u8; 3]; 31] = [
    [255, 255, 255], // 白（默认文字色，放第一格好点）
    [244, 67, 54],   // 红
    [255, 112, 67],  // 橙
    [255, 160, 0],   // 琥珀
    [255, 193, 7],   // 黄
    [139, 195, 74],  // 草绿
    [67, 160, 71],   // 绿
    [38, 166, 154],  // 青
    [0, 172, 193],   // 青蓝
    [66, 165, 245],  // 蓝
    [92, 107, 192],  // 靛
    [171, 71, 188],  // 紫
    [236, 64, 122],  // 粉
    [216, 27, 96],   // 玫红
    [141, 110, 99],  // 棕
    [109, 76, 65],   // 深棕
    [120, 144, 156], // 蓝灰
    [84, 110, 122],  // 钢蓝
    [69, 90, 100],   // 深灰
    [38, 50, 56],    // 近黑
    [176, 190, 197], // 浅灰
    [158, 158, 158], // 中灰
    [46, 94, 78],    // 墨绿
    [33, 60, 110],   // 深蓝
    [30, 42, 74],    // 藏青
    [122, 44, 52],   // 酒红
    [106, 112, 58],  // 橄榄
    [178, 223, 219], // 浅青
    [255, 224, 178], // 米粉
    [149, 117, 205], // 薰衣草
    [0, 121, 107],   // 深青
];

/// 纯色背景用的取色板：偏墨绿 / 灰 / 冷色系，第二行掺一排暖色
pub const BG_PRESETS: [[u8; 3]; 31] = [
    // 第一行：墨黑绿 → 亮青灰（冷色，明度逐级拉开）
    [10, 20, 18],    // 墨黑绿
    [20, 40, 34],    // 深墨绿
    [30, 58, 48],    // 墨绿
    [44, 74, 60],    // 松绿
    [58, 92, 76],    // 灰绿
    [40, 72, 74],    // 深青灰
    [56, 90, 96],    // 青灰
    [74, 108, 112],  // 亮青灰
    // 第二行：一小排暖色 + 石墨到中灰
    [120, 56, 44],   // 砖红
    [133, 78, 52],   // 赤陶
    [122, 92, 40],   // 琥珀
    [74, 80, 88],    // 石板灰
    [46, 52, 58],    // 深灰
    [26, 30, 34],    // 石墨
    [60, 64, 70],    // 烟灰
    [110, 116, 122], // 中灰
    // 第三行：亮灰到冷白 + 深蓝系
    [156, 160, 164], // 浅灰
    [206, 209, 210], // 亮灰
    [240, 242, 242], // 近白
    [232, 238, 242], // 冷白
    [24, 34, 52],    // 藏青
    [36, 48, 64],    // 深蓝灰
    [96, 112, 130],  // 雾蓝
    [30, 58, 62],    // 深青
    // 第四行：青瓷 / 暖白 / 收尾深色
    [132, 160, 158], // 青瓷
    [88, 104, 104],  // 灰青
    [244, 240, 228], // 象牙
    [214, 208, 196], // 米灰
    [246, 248, 250], // 银白
    [20, 34, 40],    // 深墨青
    [34, 30, 26],    // 炭褐
];

const SPACE: f32 = 6.0;

pub fn to_c32(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

pub fn from_c32(c: Color32) -> [u8; 4] {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    [r, g, b, a]
}

/// RGB 版本（alpha 固定 255），给分组标签色等使用
pub fn color_rgb(ui: &mut Ui, id: &str, color: &mut [u8; 3]) -> bool {
    color_rgb_with(ui, id, color, &PRESETS)
}

/// RGB 版本 + 指定调色板
pub fn color_rgb_with(ui: &mut Ui, id: &str, color: &mut [u8; 3], presets: &[[u8; 3]]) -> bool {
    let mut c4 = [color[0], color[1], color[2], 255];
    let changed = color_rgba_with(ui, id, &mut c4, presets);
    if changed {
        *color = [c4[0], c4[1], c4[2]];
    }
    changed
}

/// 主控件：4 行 × 8 格（31 预设 + 第 32 格自定义）。返回是否变化。
pub fn color_rgba(ui: &mut Ui, id: &str, color: &mut [u8; 4]) -> bool {
    color_rgba_with(ui, id, color, &PRESETS)
}

/// 主控件 + 指定调色板（背景色用冷色系，磁块用常用色）
pub fn color_rgba_with(
    ui: &mut Ui,
    id: &str,
    color: &mut [u8; 4],
    presets: &[[u8; 3]],
) -> bool {
    let mut changed = false;
    let pid = ui.id().with(("pal", id));
    let mut open_custom: bool = ui.data(|d| d.get_temp(pid).unwrap_or(false));

    let custom_idx = presets.len();
    let total = presets.len() + 1;
    let rows = total.div_ceil(COLS);

    // 色块固定 CELL(30)，宽高都由它决定；整体缩进一个标签列的宽度，
    // 这种"控件列对齐"让色板左右边缘正好和上面的文本框/下拉框重合
    let cell = CELL;
    let indent = crate::theme::LABEL_W + ui.spacing().item_spacing.x;
    let total_h = rows as f32 * cell + (rows as f32 - 1.0) * SPACE;
    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(indent + pal_w(), total_h), Sense::hover());
    let base = Pos2::new(row_rect.min.x + indent, row_rect.min.y);

    for i in 0..total {
        let r = i / COLS;
        let c = i % COLS;
        let cell_r = Rect::from_min_size(
            Pos2::new(
                base.x + c as f32 * (cell + SPACE),
                base.y + r as f32 * (cell + SPACE),
            ),
            Vec2::splat(cell),
        );
        let resp = ui.interact(cell_r, pid.with(i), Sense::click());
        let p = ui.painter();
        if i == custom_idx {
            // 彩虹格（最后一格）
            for k in 0..6 {
                let h = k as f32 / 6.0;
                let col = Color32::from(egui::ecolor::Hsva::new(h, 0.75, 1.0, 1.0));
                let x0 = cell_r.min.x + cell_r.width() * (k as f32 / 6.0);
                let x1 = cell_r.min.x + cell_r.width() * ((k + 1) as f32 / 6.0);
                p.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(x0, cell_r.min.y),
                        Pos2::new(x1 + 0.6, cell_r.max.y),
                    ),
                    0.0,
                    col,
                );
            }
            // 已经是自定义色时，把当前色画在彩虹格中间的小方块里
            let is_custom = !presets
                .iter()
                .any(|c| c[0] == color[0] && c[1] == color[1] && c[2] == color[2] && color[3] == 255);
            if is_custom {
                let inner = cell_r.shrink(6.0);
                p.rect_filled(inner, 3.0, to_c32(*color));
                p.rect_stroke(
                    inner,
                    3.0,
                    Stroke::new(1.0, Color32::from_black_alpha(120)),
                    StrokeKind::Inside,
                );
            }
        } else {
            let col = presets[i];
            p.rect_filled(cell_r, 5.0, Color32::from_rgb(col[0], col[1], col[2]));
            // 深色块在深色面板里也要能看清，统一描一圈细边
            p.rect_stroke(
                cell_r,
                5.0,
                Stroke::new(1.0, Color32::from_white_alpha(45)),
                StrokeKind::Inside,
            );
            if col[0] == color[0] && col[1] == color[1] && col[2] == color[2] && color[3] == 255 {
                p.rect_stroke(
                    cell_r.expand(2.0),
                    6.0,
                    Stroke::new(2.0, Color32::from_rgb(255, 214, 102)),
                    StrokeKind::Outside,
                );
            }
        }
        if resp.hovered() {
            p.rect_stroke(
                cell_r.expand(1.5),
                6.0,
                Stroke::new(1.2, Color32::from_white_alpha(180)),
                StrokeKind::Outside,
            );
        }
        if resp.clicked() {
            if i == custom_idx {
                open_custom = !open_custom;
                ui.data_mut(|d| d.insert_temp(pid, open_custom));
            } else {
                let col = presets[i];
                if color[0] != col[0] || color[1] != col[1] || color[2] != col[2] || color[3] != 255 {
                    *color = [col[0], col[1], col[2], 255];
                    changed = true;
                }
                open_custom = false;
                ui.data_mut(|d| d.insert_temp(pid, open_custom));
            }
        }
    }

    if open_custom {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_max_width(210.0);
            let mut c = to_c32(*color);
            if egui::color_picker::color_picker_color32(
                ui,
                &mut c,
                egui::color_picker::Alpha::OnlyBlend,
            ) {
                let n = from_c32(c);
                if n != *color {
                    *color = n;
                    changed = true;
                }
            }
            ui.label(
                egui::RichText::new("透明度：0 = 全透明")
                    .size(11.0)
                    .color(Color32::GRAY),
            );
            if ui.small_button("收起").clicked() {
                open_custom = false;
                ui.data_mut(|d| d.insert_temp(pid, open_custom));
            }
        });
    }
    changed
}
