//! 视觉层：深 / 浅两套配色 + 弹窗控件尺寸规范。
//!
//! 口径与用户的 UDiskTools 对齐（同一套结构、两套皮肤）：
//!   · 浅色 = 暖白画布 + 纯白卡片 + 草绿强调；
//!   · 深色 = 同一套结构的暗色映射；
//! 界面代码只从 `Palette` 取色，不写死颜色；尺寸常量集中在下面几个 const，
//! 弹窗里"文本框 / 下拉框撑满 + 加高 + 字号放大 + 按钮等宽"全按这套走。

use egui::{Color32, Context, CornerRadius, FontId, Stroke, TextStyle, ThemePreference, Visuals};

/// 弹窗里左侧字段标签的固定宽度（标签列对齐，右边控件就能全部左边缘对齐）
pub const LABEL_W: f32 = 96.0;
/// 文本框 / 下拉框的统一高度
pub const CTRL_H: f32 = 34.0;
/// 弹窗按钮统一宽度（保存、取消等一律等宽）
pub const BTN_W: f32 = 128.0;
/// 弹窗按钮统一高度
pub const BTN_H: f32 = 40.0;
/// 正文基准字号（弹窗里的字段标签、输入内容、下拉选项都用它）
pub const TEXT: f32 = 15.0;
/// 小字（计数、提示）
pub const SMALL: f32 = 12.0;

#[derive(Clone, Copy)]
pub struct Palette {
    /// 窗口画布底（卡片之间的缝、弹窗底色）
    pub canvas: Color32,
    /// 卡片 / 弹窗内容底
    pub card: Color32,
    /// 内嵌块（输入框底、色板底板）
    pub inner: Color32,
    /// 分隔线 / 描边
    pub line: Color32,
    /// 主文字
    pub text: Color32,
    /// 次级文字
    pub text2: Color32,
    /// 弱文字（提示、计数）
    pub muted: Color32,
    /// 强调色（主按钮底）
    pub accent: Color32,
    /// 强调色深一档（浅底上的文字）
    pub accent_dark: Color32,
    /// 强调浅底（次按钮底）
    pub accent_weak: Color32,
    /// 悬停底色
    pub hover: Color32,
    /// 危险（删除类文字）
    pub danger: Color32,
    pub dark: bool,
}

const LIGHT: Palette = Palette {
    canvas: Color32::from_rgb(0xF3, 0xF3, 0xF0),
    card: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    inner: Color32::from_rgb(0xF7, 0xF7, 0xF4),
    line: Color32::from_rgb(0xE2, 0xE2, 0xDC),
    text: Color32::from_rgb(0x24, 0x24, 0x28),
    text2: Color32::from_rgb(0x55, 0x55, 0x5D),
    muted: Color32::from_rgb(0x5C, 0x5C, 0x66),
    accent: Color32::from_rgb(0x1F, 0xBF, 0x5B),
    accent_dark: Color32::from_rgb(0x0B, 0x7A, 0x38),
    accent_weak: Color32::from_rgb(0xE7, 0xF8, 0xEE),
    hover: Color32::from_rgb(0xF0, 0xF0, 0xEC),
    danger: Color32::from_rgb(0xC0, 0x39, 0x2B),
    dark: false,
};

const DARK: Palette = Palette {
    canvas: Color32::from_rgb(0x17, 0x17, 0x1A),
    card: Color32::from_rgb(0x1F, 0x1F, 0x23),
    inner: Color32::from_rgb(0x26, 0x26, 0x2B),
    line: Color32::from_rgb(0x36, 0x36, 0x3C),
    text: Color32::from_rgb(0xE9, 0xE9, 0xEC),
    text2: Color32::from_rgb(0xB2, 0xB2, 0xBA),
    muted: Color32::from_rgb(0x8E, 0x8E, 0x99),
    accent: Color32::from_rgb(0x2B, 0xD2, 0x6B),
    accent_dark: Color32::from_rgb(0x8B, 0xEF, 0xB4),
    accent_weak: Color32::from_rgb(0x1A, 0x33, 0x24),
    hover: Color32::from_rgb(0x2A, 0x2A, 0x30),
    danger: Color32::from_rgb(0xFF, 0x7B, 0x72),
    dark: true,
};

/// 按深浅取配色
pub fn pal(dark: bool) -> Palette {
    if dark {
        DARK
    } else {
        LIGHT
    }
}

/// 当前界面主题的配色（跟随 egui 激活主题，弹窗里直接 `pal(ui)`）
pub fn pal_of(ui: &egui::Ui) -> Palette {
    pal(ui.visuals().dark_mode)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        f(a.r(), b.r()),
        f(a.g(), b.g()),
        f(a.b(), b.b()),
        255,
    )
}

/// 组装一套 `Visuals`：弹窗、右键菜单、滚动条、输入框都从这儿取色。
pub fn visuals(dark: bool) -> Visuals {
    let p = pal(dark);
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.dark_mode = dark;
    v.override_text_color = Some(p.text);
    v.panel_fill = p.canvas;
    v.window_fill = p.card;
    v.extreme_bg_color = p.inner;
    v.faint_bg_color = p.inner;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 5],
        blur: 16,
        spread: 0,
        color: if dark {
            Color32::from_black_alpha(90)
        } else {
            Color32::from_black_alpha(24)
        },
    };
    v.popup_shadow = v.window_shadow;
    v.selection.bg_fill = if dark {
        p.accent_weak
    } else {
        Color32::from_rgb(0xEC, 0xFA, 0xF1)
    };
    v.selection.stroke = Stroke::new(1.5, p.accent);
    v.hyperlink_color = p.accent;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.card;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text2);
    w.noninteractive.corner_radius = CornerRadius::same(8);

    // 输入框 / 下拉框的边框就是 inactive.bg_stroke：给到 1.5px 的"线↔次级文字半混"，
    // 浅色下不糊、深色下不刺眼
    w.inactive.bg_fill = p.inner;
    w.inactive.weak_bg_fill = p.inner;
    w.inactive.bg_stroke = Stroke::new(1.5, mix(p.line, p.text2, 0.45));
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = CornerRadius::same(8);

    w.hovered.bg_fill = p.hover;
    w.hovered.weak_bg_fill = p.hover;
    w.hovered.bg_stroke = Stroke::new(1.5, mix(p.line, p.text2, 0.7));
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.corner_radius = CornerRadius::same(8);

    w.active.bg_fill = p.accent_weak;
    w.active.weak_bg_fill = p.accent_weak;
    w.active.bg_stroke = Stroke::new(1.5, p.accent);
    w.active.fg_stroke = Stroke::new(1.0, p.text);
    w.active.corner_radius = CornerRadius::same(8);

    w.open.bg_fill = p.hover;
    w.open.weak_bg_fill = p.hover;
    w.open.bg_stroke = Stroke::new(1.0, p.line);
    w.open.fg_stroke = Stroke::new(1.0, p.text);
    w.open.corner_radius = CornerRadius::same(8);
    v
}

/// 把主题写进 Context：切主题后（以及启动时）调用一次。
pub fn apply(ctx: &Context, dark: bool) {
    ctx.set_theme(if dark {
        ThemePreference::Dark
    } else {
        ThemePreference::Light
    });
    ctx.set_visuals(visuals(dark));
    let s = TEXT;
    let th = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.style_mut_of(th, |st| {
        st.text_styles = [
            (TextStyle::Heading, FontId::proportional(s + 5.0)),
            (TextStyle::Body, FontId::proportional(s)),
            (TextStyle::Button, FontId::proportional(s)),
            (TextStyle::Small, FontId::proportional(SMALL)),
            (TextStyle::Monospace, FontId::monospace(s - 1.0)),
        ]
        .into();
        st.spacing.item_spacing = egui::vec2(8.0, 9.0);
        st.spacing.button_padding = egui::vec2(12.0, 6.0);
        st.spacing.window_margin = egui::Margin::same(14);
        st.spacing.menu_margin = egui::Margin::same(8);
        // 这一项同时决定文本框、下拉框、按钮的最小高度
        st.spacing.interact_size.y = CTRL_H;
        st.spacing.slider_width = 130.0;
    });
}

/// 主操作按钮：强调色实底
pub fn button_primary<'a>(text: impl Into<egui::WidgetText>, p: Palette) -> egui::Button<'a> {
    let fg = if p.dark {
        Color32::from_rgb(6, 30, 16)
    } else {
        Color32::WHITE
    };
    egui::Button::new(text.into().color(fg))
        .fill(p.accent)
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(BTN_W, BTN_H))
}

/// 次操作按钮：浅强调底 + 深强调字
pub fn button_plain<'a>(text: impl Into<egui::WidgetText>, p: Palette) -> egui::Button<'a> {
    egui::Button::new(text.into().color(p.accent_dark))
        .fill(p.accent_weak)
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(BTN_W, BTN_H))
}
