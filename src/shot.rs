use egui::{
    Align2, Color32, CursorIcon, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::platform;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Region,
    FullScreen,
    Window,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Select,
    Annotate,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Rect,
    Ellipse,
    Arrow,
    Line,
    Pen,
    Text,
    Mosaic,
}

impl Tool {
    fn name(&self) -> &'static str {
        match self {
            Tool::Rect => "矩形",
            Tool::Ellipse => "椭圆",
            Tool::Arrow => "箭头",
            Tool::Line => "直线",
            Tool::Pen => "画笔",
            Tool::Text => "文字",
            Tool::Mosaic => "马赛克",
        }
    }
}

#[derive(Clone)]
pub struct Anno {
    pub tool: Tool,
    pub color: Color32,
    pub width: f32,
    pub pts: Vec<Pos2>,
    pub text: String,
}

pub enum ShotAction {
    None,
    Copy(Rect),
    Save(Rect),
}

pub struct Shot {
    pub mode: Mode,
    pub phase: Phase,
    tex: egui::TextureHandle,
    img_size: [usize; 2],
    /// 覆盖窗口的本地尺寸（点）
    pub screen: Rect,
    /// 物理像素 / 点
    pub scale: f32,
    pub sel: Option<Rect>,
    pub tool: Tool,
    pub color: Color32,
    pub width: f32,
    pub annos: Vec<Anno>,
    drag_from: Option<Pos2>,
    cur: Option<Pos2>,
    pub text_edit: Option<(Pos2, String)>,
    pub hover_win: Option<Rect>,
    /// CPU 侧保留的像素（只留选区那一块，供马赛克取色），不再是整屏
    src: std::sync::Arc<egui::ColorImage>,
    /// 上面这块像素对应整屏的左上角像素坐标
    px: (usize, usize),
    /// 是否已经把 CPU 缓冲裁到选区（选区确定后只做一次）
    cpu_cropped: bool,
}

/// 把抓屏拿到的 RGBA 字节串原地当成 Color32 序列（Color32 就是 4 字节 [r,g,b,a]、对齐 1），
/// 这样全屏截图只占一份缓冲，不再额外复制一份 ColorImage。
fn into_pixels(rgba: Vec<u8>) -> Box<[egui::Color32]> {
    debug_assert_eq!(std::mem::size_of::<egui::Color32>(), 4);
    debug_assert_eq!(std::mem::align_of::<egui::Color32>(), 1);
    let bytes: Box<[u8]> = rgba.into_boxed_slice();
    let n = bytes.len() / 4;
    if bytes.len() % 4 != 0 {
        return Vec::new().into_boxed_slice();
    }
    let ptr = Box::into_raw(bytes) as *mut egui::Color32;
    // SAFETY: 长度按 4 字节对齐换算，Box<[u8]> 的分配布局(length*1) 与 Box<[Color32]>(length*4)
    //         完全等价，drop 时按同一块内存、同一大小释放。
    unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, n)) }
}

/// 面板上的点 -> 缓冲区像素坐标（缓冲区可能只是整屏里裁出来的一块，故要减去偏移并夹住边界）
fn px_from_point(p: Pos2, scale: f32, off: (usize, usize), size: [usize; 2]) -> (usize, usize) {
    let x = ((p.x * scale).round() - off.0 as f32).clamp(0.0, size[0].max(1) as f32 - 1.0) as usize;
    let y = ((p.y * scale).round() - off.1 as f32).clamp(0.0, size[1].max(1) as f32 - 1.0) as usize;
    (x, y)
}

impl Shot {
    pub fn new(ctx: &egui::Context, cap: platform::Capture, scale: f32, mode: Mode) -> Self {
        let img_size = [cap.w, cap.h];
        // 全屏截图只留一份缓冲：把抓屏字节串原地转成 Color32 序列（同一块内存），
        // 纹理上传与取色采样共用它，不再额外复制一份 ColorImage。
        let pixels = Vec::from(into_pixels(cap.rgba));
        let color = egui::ColorImage::new(img_size, pixels);
        let src = std::sync::Arc::new(color);
        let tex = ctx.load_texture("md_shot", src.clone(), egui::TextureOptions::LINEAR);
        let screen = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(cap.w as f32 / scale, cap.h as f32 / scale),
        );
        Shot {
            mode,
            phase: Phase::Select,
            tex,
            img_size,
            screen,
            scale,
            sel: None,
            tool: Tool::Rect,
            color: Color32::from_rgb(255, 60, 60),
            width: 3.0,
            annos: Vec::new(),
            drag_from: None,
            cur: None,
            text_edit: None,
            hover_win: None,
            src,
            px: (0, 0),
            cpu_cropped: false,
        }
    }

    /// 选区确定后，把 CPU 侧整屏缓冲裁成选区那一块：纹理（GPU）仍留整屏保证画面一致，
    /// 但省下整屏那份 RGBA（2560×1387 约 14 MB）的常驻内存。
    fn crop_cpu_to_selection(&mut self) {
        if self.cpu_cropped {
            return;
        }
        self.cpu_cropped = true;
        let Some(sel) = self.sel else { return };
        let (w, h) = (self.img_size[0], self.img_size[1]);
        let x0 = (sel.min.x * self.scale).round().max(0.0) as usize;
        let y0 = (sel.min.y * self.scale).round().max(0.0) as usize;
        let x1 = ((sel.max.x * self.scale).round() as isize).clamp(0, w as isize) as usize;
        let y1 = ((sel.max.y * self.scale).round() as isize).clamp(0, h as isize) as usize;
        let (x0, x1) = (x0.min(w), x1.max(x0.min(w)));
        let (y0, y1) = (y0.min(h), y1.max(y0.min(h)));
        let (cw, ch) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        if cw < 2 || ch < 2 {
            return;
        }
        let mut px = vec![egui::Color32::TRANSPARENT; cw * ch];
        for y in 0..ch {
            let s = (y0 + y) * w + x0;
            let d = y * cw;
            px[d..d + cw].copy_from_slice(&self.src.pixels()[s..s + cw]);
        }
        self.src = std::sync::Arc::new(egui::ColorImage::new([cw, ch], px));
        self.img_size = [cw, ch];
        self.px = (x0, y0);
    }

    /// 本地点 -> 原图像素（按裁剪后保留的缓冲区换算）
    fn to_px(&self, p: Pos2) -> (usize, usize) {
        px_from_point(p, self.scale, self.px, self.img_size)
    }

    fn sample(&self, p: Pos2) -> Color32 {
        let (x, y) = self.to_px(p);
        let c = self.src.pixels()[y * self.img_size[0] + x];
        Color32::from_rgb(c.r(), c.g(), c.b())
    }

    pub fn ui(&mut self, ui: &mut Ui) -> ShotAction {
        let mut out = ShotAction::None;
        let ctx = ui.ctx().clone();
        let full = self.screen;

        // 底层截图
        ui.painter().image(
            self.tex.id(),
            full,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );

        let sel = self.sel;
        // 遮罩：选区外压暗
        if let Some(s) = sel {
            let dark = Color32::from_black_alpha(120);
            let r = s.intersect(full);
            ui.painter().rect_filled(
                Rect::from_min_max(full.min, Pos2::new(full.max.x, r.min.y)),
                0.0,
                dark,
            );
            ui.painter().rect_filled(
                Rect::from_min_max(Pos2::new(full.min.x, r.max.y), full.max),
                0.0,
                dark,
            );
            ui.painter().rect_filled(
                Rect::from_min_max(Pos2::new(full.min.x, r.min.y), Pos2::new(r.min.x, r.max.y)),
                0.0,
                dark,
            );
            ui.painter().rect_filled(
                Rect::from_min_max(Pos2::new(r.max.x, r.min.y), Pos2::new(full.max.x, r.max.y)),
                0.0,
                dark,
            );
            ui.painter().rect_stroke(
                r,
                0.0,
                Stroke::new(1.5, Color32::from_rgb(80, 180, 255)),
                StrokeKind::Outside,
            );
            // 尺寸标签
            let w = (r.width() * self.scale).round() as i32;
            let h = (r.height() * self.scale).round() as i32;
            let label = format!("{w} × {h}");
            let lp = Pos2::new(r.min.x + 4.0, (r.min.y - 8.0).max(12.0));
            ui.painter().text(
                lp,
                Align2::LEFT_BOTTOM,
                label,
                FontId::proportional(12.0),
                Color32::WHITE,
            );
        }

        // 已完成的标注
        for a in &self.annos {
            self.draw_anno(ui, a, None);
        }
        // 正在拖的标注
        if let (Some(from), Some(to)) = (self.drag_from, self.cur) {
            let a = Anno {
                tool: self.tool,
                color: self.color,
                width: self.width,
                pts: vec![from, to],
                text: String::new(),
            };
            self.draw_anno(ui, &a, None);
        }

        // 工具条几何（先算出来，交互层要避开它）
        let (cx, cy) = platform::cursor_pos();
        let (mx, my, mw, mh) = platform::monitor_rect(cx, cy);
        let (vx, vy, _, _) = platform::virtual_screen();
        let mon = Rect::from_min_size(
            Pos2::new((mx - vx) as f32 / self.scale, (my - vy) as f32 / self.scale),
            Vec2::new(mw as f32 / self.scale, mh as f32 / self.scale),
        );
        let bar_w = 820.0f32.min(mon.width() - 16.0);
        let bar_h = 42.0f32;
        let (mut bar_x, mut bar_y) = match self.sel {
            Some(s) => (s.max.x - bar_w + 8.0, s.max.y + 8.0),
            None => (mon.center().x - bar_w * 0.5, mon.max.y - bar_h - 14.0),
        };
        if bar_y + bar_h > mon.max.y - 8.0 {
            bar_y = match self.sel {
                Some(s) => s.min.y - bar_h - 8.0,
                None => (cy - vy) as f32 / self.scale - bar_h - 34.0,
            };
        }
        bar_x = bar_x.clamp(
            mon.min.x + 8.0,
            (mon.max.x - bar_w - 8.0).max(mon.min.x + 8.0),
        );
        bar_y = bar_y.clamp(
            mon.min.y + 8.0,
            (mon.max.y - bar_h - 8.0).max(mon.min.y + 8.0),
        );
        let bar_rect = Rect::from_min_size(Pos2::new(bar_x, bar_y), Vec2::new(bar_w, bar_h));

        // 交互层：避开工具条，保证工具栏按钮能收到点击
        let above = Rect::from_min_max(full.min, Pos2::new(full.max.x, bar_rect.min.y));
        let below = Rect::from_min_max(Pos2::new(full.min.x, bar_rect.max.y), full.max);
        let ra = ui.interact(above, egui::Id::new("md_shot_a"), Sense::click_and_drag());
        let rb = ui.interact(below, egui::Id::new("md_shot_b"), Sense::click_and_drag());
        let resp: Response = ra.union(rb);
        let pointer = ctx.input(|i| i.pointer.clone());
        let pos = pointer.interact_pos();

        if self.phase == Phase::Select {
            self.hover_win = None;
            if self.mode == Mode::Window {
                // 窗口模式：悬停高亮，点击即选中
                if let Some(p) = pos {
                    let (vx, vy, _, _) = platform::virtual_screen();
                    let cx = vx + (p.x * self.scale).round() as i32;
                    let cy = vy + (p.y * self.scale).round() as i32;
                    let hit = platform::window_at(cx, cy);
                    if let Some((wx, wy, ww, wh)) = hit {
                        let r = Rect::from_min_size(
                            Pos2::new((wx - vx) as f32 / self.scale, (wy - vy) as f32 / self.scale),
                            Vec2::new(ww as f32 / self.scale, wh as f32 / self.scale),
                        )
                        .intersect(full);
                        if r.width() > 2.0 && r.height() > 2.0 {
                            ui.painter().rect_stroke(
                                r,
                                2.0,
                                Stroke::new(2.0, Color32::from_rgb(80, 180, 255)),
                                StrokeKind::Outside,
                            );
                            self.hover_win = Some(r);
                        }
                    }
                }
            }
        }

        // 选择阶段
        if self.phase == Phase::Select {
            if resp.drag_started() {
                if let Some(p) = pos {
                    self.drag_from = Some(p);
                    self.cur = Some(p);
                }
            }
            if resp.dragged() {
                self.cur = pos;
            }
            if resp.drag_stopped() {
                if let (Some(a), Some(b)) = (self.drag_from, self.cur) {
                    let r = Rect::from_two_pos(a, b);
                    if r.width() > 4.0 && r.height() > 4.0 {
                        self.sel = Some(r);
                        self.phase = Phase::Annotate;
                    } else if let Some(hw) = self.hover_win {
                        self.sel = Some(hw);
                        self.phase = Phase::Annotate;
                    }
                }
                self.drag_from = None;
                self.cur = None;
            }
            if resp.clicked() {
                if let Some(hw) = self.hover_win {
                    self.sel = Some(hw);
                    self.phase = Phase::Annotate;
                }
            }
        } else {
            // 标注阶段：进这一阶段说明选区定了，先把 CPU 侧整屏缓冲裁到选区（省内存）
            self.crop_cpu_to_selection();
            // 在选区内绘制
            if let Some(s) = sel {
                if resp.drag_started() {
                    if let Some(p) = pos {
                        if s.contains(p) {
                            if self.tool == Tool::Text {
                                self.text_edit = Some((p, String::new()));
                            } else {
                                self.drag_from = Some(p);
                                self.cur = Some(p);
                            }
                        }
                    }
                }
                if resp.dragged() {
                    if let Some(p) = pos {
                        if self.tool == Tool::Pen {
                            self.cur = Some(p);
                            // 画笔：边拖边记点
                            if let Some(from) = self.drag_from {
                                if let Some(last) = self.cur {
                                    let _ = last;
                                    if let Some(a) = self.annos.last_mut() {
                                        if a.tool == Tool::Pen && a.pts.len() > 1 {
                                            a.pts.push(p);
                                            let _ = from;
                                        }
                                    }
                                }
                            }
                        } else {
                            self.cur = Some(p);
                        }
                    }
                }
                if resp.drag_stopped() {
                    if let (Some(a), Some(b)) = (self.drag_from, self.cur) {
                        if self.tool == Tool::Pen {
                            self.annos.push(Anno {
                                tool: Tool::Pen,
                                color: self.color,
                                width: self.width,
                                pts: vec![a, b],
                                text: String::new(),
                            });
                        } else {
                            self.annos.push(Anno {
                                tool: self.tool,
                                color: self.color,
                                width: self.width,
                                pts: vec![a, b],
                                text: String::new(),
                            });
                        }
                    }
                    self.drag_from = None;
                    self.cur = None;
                }
            }
        }

        // 画笔：开始拖动时建一条
        if self.tool == Tool::Pen && resp.drag_started() {
            if let Some(p) = pos {
                self.annos.push(Anno {
                    tool: Tool::Pen,
                    color: self.color,
                    width: self.width,
                    pts: vec![p],
                    text: String::new(),
                });
            }
        }

        // 文字输入框
        if let Some((p, mut s)) = self.text_edit.take() {
            let mut keep = true;
            let mut commit = false;
            let box_rect = Rect::from_min_size(p, Vec2::new(220.0, 40.0));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(box_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Min)),
                |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut s)
                                .desired_width(180.0)
                                .hint_text("输入文字后回车"),
                        );
                        r.request_focus();
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            commit = true;
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            keep = false;
                        }
                    });
                },
            );
            if commit && !s.trim().is_empty() {
                self.annos.push(Anno {
                    tool: Tool::Text,
                    color: self.color,
                    width: self.width,
                    pts: vec![p],
                    text: s.clone(),
                });
                keep = false;
            }
            if keep {
                self.text_edit = Some((p, s));
            }
        }

        // 工具条
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(bar_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if self.phase == Phase::Select {
                            for (m, label) in [(Mode::FullScreen, "全屏"), (Mode::Window, "窗口")]
                            {
                                let r = ui.selectable_label(self.mode == m, label);
                                if r.clicked() {
                                    self.mode = m;
                                    self.sel = None;
                                    self.hover_win = None;
                                }
                            }
                            ui.separator();
                        } else {
                            for t in [
                                Tool::Rect,
                                Tool::Ellipse,
                                Tool::Arrow,
                                Tool::Line,
                                Tool::Pen,
                                Tool::Text,
                                Tool::Mosaic,
                            ] {
                                let on = self.tool == t;
                                if ui.selectable_label(on, t.name()).clicked() {
                                    self.tool = t;
                                }
                            }
                            ui.separator();
                            for c in [
                                Color32::from_rgb(255, 60, 60),
                                Color32::from_rgb(255, 200, 0),
                                Color32::from_rgb(60, 180, 90),
                                Color32::from_rgb(60, 140, 255),
                                Color32::WHITE,
                            ] {
                                let (rect, r) =
                                    ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                                ui.painter().rect_filled(rect, 4.0, c);
                                if self.color == c {
                                    ui.painter().rect_stroke(
                                        rect,
                                        4.0,
                                        Stroke::new(2.0, Color32::from_rgb(80, 180, 255)),
                                        StrokeKind::Outside,
                                    );
                                }
                                if r.clicked() {
                                    self.color = c;
                                }
                            }
                            ui.add(
                                egui::Slider::new(&mut self.width, 1.0..=12.0).show_value(false),
                            );
                            ui.separator();
                            if ui.button("复制").clicked() {
                                out = ShotAction::Copy(sel.unwrap_or(full));
                            }
                            if ui.button("保存…").clicked() {
                                out = ShotAction::Save(sel.unwrap_or(full));
                            }
                            if ui.button("取消").clicked() {
                                out = ShotAction::Copy(Rect::NOTHING);
                            }
                        }
                    });
                });
            },
        );

        // 顶部提示
        ui.painter().text(
            Pos2::new(full.min.x + 16.0, full.min.y + 16.0),
            Align2::LEFT_TOP,
            match self.phase {
                Phase::Select => match self.mode {
                    Mode::Window => "移动鼠标选择窗口，点击确定（Esc 取消）",
                    _ => "拖拽框选截图区域（Esc 取消）",
                },
                Phase::Annotate => "工具栏添加标注；回车复制，Ctrl+S 另存为（Esc 取消）",
            },
            FontId::proportional(13.0),
            Color32::from_rgb(230, 230, 230),
        );

        // 鼠标指针
        ctx.set_cursor_icon(if self.phase == Phase::Select {
            CursorIcon::Crosshair
        } else {
            CursorIcon::Default
        });

        // 回车 = 确认并复制；Ctrl+S = 确认并保存
        if matches!(out, ShotAction::None) && sel.is_some() && self.text_edit.is_none() {
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                out = ShotAction::Copy(sel.unwrap_or(full));
            } else if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::S)) {
                out = ShotAction::Save(sel.unwrap_or(full));
            }
        }

        out
    }

    fn draw_anno(&self, ui: &Ui, a: &Anno, _clip: Option<Rect>) {
        let p = ui.painter();
        let stroke = Stroke::new(a.width, a.color);
        let from = a.pts.first().copied().unwrap_or(Pos2::ZERO);
        let to = a.pts.last().copied().unwrap_or(from);
        match a.tool {
            Tool::Rect => {
                p.rect_stroke(
                    Rect::from_two_pos(from, to),
                    0.0,
                    stroke,
                    StrokeKind::Middle,
                );
            }
            Tool::Ellipse => {
                let r = Rect::from_two_pos(from, to);
                let n = 48;
                let mut pts = Vec::with_capacity(n + 1);
                for i in 0..=n {
                    let t = i as f32 / n as f32 * std::f32::consts::TAU;
                    pts.push(Pos2::new(
                        r.center().x + r.width() * 0.5 * t.cos(),
                        r.center().y + r.height() * 0.5 * t.sin(),
                    ));
                }
                p.add(egui::Shape::line(pts, stroke));
            }
            Tool::Line => {
                p.line_segment([from, to], stroke);
            }
            Tool::Arrow => {
                p.line_segment([from, to], stroke);
                let v = to - from;
                let len = v.length().max(1.0);
                let dir = v / len;
                let back = to - dir * (10.0 + a.width * 1.5);
                let n = Vec2::new(-dir.y, dir.x);
                let wdt = 4.0 + a.width;
                p.add(egui::Shape::convex_polygon(
                    vec![to, back + n * wdt, back - n * wdt],
                    a.color,
                    Stroke::NONE,
                ));
            }
            Tool::Pen => {
                if a.pts.len() >= 2 {
                    p.add(egui::Shape::line(a.pts.clone(), stroke));
                }
            }
            Tool::Text => {
                p.text(
                    from,
                    Align2::LEFT_TOP,
                    &a.text,
                    FontId::proportional(16.0 + a.width),
                    a.color,
                );
            }
            Tool::Mosaic => {
                let r = Rect::from_two_pos(from, to);
                let cell = 10.0;
                let mut y = r.min.y;
                while y < r.max.y {
                    let mut x = r.min.x;
                    while x < r.max.x {
                        let c = self.sample(Pos2::new(x + cell * 0.5, y + cell * 0.5));
                        let cr = Rect::from_min_max(
                            Pos2::new(x, y),
                            Pos2::new((x + cell).min(r.max.x), (y + cell).min(r.max.y)),
                        );
                        p.rect_filled(cr, 0.0, c);
                        x += cell;
                    }
                    y += cell;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 未裁剪时点与像素一一对应() {
        let (x, y) = px_from_point(Pos2::new(10.0, 20.0), 1.0, (0, 0), [100, 100]);
        assert_eq!((x, y), (10, 20));
    }

    #[test]
    fn 裁剪后要减去左上角偏移() {
        // 缓冲区是从整屏 (100,50) 处裁出来的，点 (10,20) 应落到缓冲区 (10,20)
        let (x, y) = px_from_point(Pos2::new(110.0, 70.0), 1.0, (100, 50), [200, 200]);
        assert_eq!((x, y), (10, 20));
    }

    #[test]
    fn 高dpi下按比例换算() {
        let (x, y) = px_from_point(Pos2::new(10.0, 20.0), 2.0, (10, 20), [500, 500]);
        assert_eq!((x, y), (10, 20));
    }

    #[test]
    fn 越界会被夹到缓冲区边界内() {
        let (x, y) = px_from_point(Pos2::new(-50.0, 9999.0), 1.0, (10, 10), [40, 30]);
        assert_eq!((x, y), (0, 29));
    }
}
