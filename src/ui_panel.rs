//! 主面板层：底板与壁纸、标题行按钮、抓手条、吸附提示、右键菜单。
use egui::{
    Align, Align2, Color32, FontId, Layout as UiLayout, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};

use crate::app::App;
use crate::config::{BgMode, Dock, Layout, TitleMode, MID_GAP, VPAD};
use crate::dialogs::{GroupDraft, TileDraft};
use crate::platform::{self};
use crate::ui_common::*;

impl App {
    pub(crate) fn panel_bg(&self) -> Color32 {
        match self.cfg.bg_mode {
            BgMode::Image if self.wall.texture().is_some() => Color32::TRANSPARENT,
            _ => {
                let c = self.cfg.bg_color;
                Color32::from_rgba_unmultiplied(c[0], c[1], c[2], self.cfg.bg_alpha_val())
            }
        }
    }

    /// 壁纸铺满整个窗口 + 遮罩
    pub(crate) fn paint_wallpaper(&self, ui: &Ui) {
        if self.cfg.bg_mode != BgMode::Image {
            return;
        }
        let Some(tex) = self.wall.texture() else {
            return;
        };
        let full = ui.ctx().viewport_rect();
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        // 背景透明度：0 = 全透明、100 = 不透明，壁纸本身也跟着淡出
        let a = self.cfg.bg_alpha_val();
        ui.painter()
            .image(tex.id(), full, uv, Color32::from_white_alpha(a));
        let m = (self.cfg.bg_mask as u32 * a as u32 / 255) as u8;
        if m > 0 {
            ui.painter()
                .rect_filled(full, 0.0, Color32::from_black_alpha(m));
        }
    }

    /// 收起后抓手条的尺寸（宽 × 长）。调试版可用环境变量 MD_HANDLE=60x120 放大看效果
    pub(crate) fn handle_size() -> (f32, f32) {
        #[cfg(debug_assertions)]
        {
            if let Ok(s) = std::env::var("MD_HANDLE") {
                let mut it = s.split('x');
                if let (Some(a), Some(b)) = (it.next(), it.next()) {
                    if let (Ok(a), Ok(b)) = (a.trim().parse::<f32>(), b.trim().parse::<f32>()) {
                        return (a.clamp(6.0, 200.0), b.clamp(8.0, 400.0));
                    }
                }
            }
        }
        // 厚 20、长 45：左右贴边时是 宽20×高45，上下贴边时自动换成 宽45×高20
        (20.0, 45.0)
    }

    /// 收起后的抓手：3px 圆角的小矩形底 + 一排「::::」似的抓手短线（左右贴边时竖排、上下贴边时横排）
    pub(crate) fn draw_handle(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let p = ui.painter();
        let vertical = rect.height() >= rect.width();
        let pal = crate::theme::pal_of(ui);
        // 底必须完全不透明：只要留一点 alpha，窗口后面的桌面/壁纸就会透上来，
        // 正好压在暖色区域时抓手中间就多一个"橙色方块"（0.8.0~0.8.2 一直是这个）。
        let fill = if pal.dark {
            Color32::from_rgb(32, 36, 42)
        } else {
            Color32::from_rgb(246, 246, 243)
        };
        p.rect_filled(rect, 3.0, fill);
        p.rect_stroke(
            rect,
            3.0,
            Stroke::new(
                1.0,
                if pal.dark {
                    Color32::from_white_alpha(70)
                } else {
                    Color32::from_black_alpha(40)
                },
            ),
            StrokeKind::Inside,
        );
        let light = if pal.dark {
            Color32::from_white_alpha(225)
        } else {
            Color32::from_black_alpha(150)
        };
        let dark = if pal.dark {
            Color32::from_black_alpha(120)
        } else {
            Color32::from_white_alpha(120)
        };
        let dash_len = 7.0f32; // 每根短线的长
        let dash_th = 1.8f32; // 短线的粗
        let gap = 3.4f32; // 线与线之间
        let span = if vertical {
            rect.height()
        } else {
            rect.width()
        };
        let n = (((span - 4.0 + gap) / (dash_th + gap)).floor() as usize).clamp(3, 12);
        let total = n as f32 * dash_th + (n as f32 - 1.0) * gap;
        let start = if vertical {
            rect.center().y - total * 0.5
        } else {
            rect.center().x - total * 0.5
        };
        for i in 0..n {
            let off = start + i as f32 * (dash_th + gap);
            let r = if vertical {
                Rect::from_min_size(
                    Pos2::new(rect.center().x - dash_len * 0.5, off),
                    Vec2::new(dash_len, dash_th),
                )
            } else {
                Rect::from_min_size(
                    Pos2::new(off, rect.center().y - dash_len * 0.5),
                    Vec2::new(dash_th, dash_len),
                )
            };
            // 先垫一层暗影，浅色壁纸上也能看清
            p.rect_filled(r.translate(Vec2::splat(0.8)), 1.0, dark);
            p.rect_filled(r, 1.0, light);
        }
    }

    pub(crate) fn draw_panel(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.paint_wallpaper(ui);
        // 拖动窗口只认标题行的空白区（右侧留给设置/关闭按钮；横版还要避开左上角的标签条）。
        // 这个 interact 推迟到标签条/按钮都画完之后：注册得早会在按下瞬间把事件抢走，
        // 导致磁贴右上角编辑按钮和齿轮时灵时不灵。
        let bg = ui.max_rect();
        // 面板顶部留白：Frame 的 inner_margin 在 egui 里只缩可用区、不留内容偏移
        // （内容照样从 0 开始画，留白全堆到右下角），所以上下左右一律这里自己给。
        ui.add_space(VPAD);
        // 左右边距：panel_size 里算的 pad*2 必须在这里真落成留白，
        // 否则标签条会贴死窗口左边被圆角切掉，右边还会白多出一截（竖版单列时最明显）。
        let pad = self.cfg.panel_pad.clamp(0.0, 40.0);
        let mut strip_right = bg.min.x;

        let mut hide = false;
        // 标题行整体压缩：全局 interact_size.y 是 34（给设置窗里的表单控件用），
        // 它会把这一行硬撑到 34+9，改 strip_h/按钮尺寸都没用。这里只在标题行内压到 18。
        let old_interact = ui.spacing().interact_size.y;
        ui.spacing_mut().interact_size.y = 18.0;
        ui.horizontal(|ui| {
            // 间距自己给：item_spacing 扣零，后面的 add_space 才是准数，
            // 否则每个 add_space 后面还会再叠一层 8px，按钮排会把标题行撑宽。
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(pad);
            // 横版：标签条提升到标题行，与右侧的设置/关闭同一高度
            if self.cfg.layout == Layout::Horizontal {
                self.draw_strip(ui, false);
                strip_right = ui.min_rect().max.x;
            }
            // 0.9.24：窄面板把按钮折叠起来，让标题行左侧整块留给拖动
            let mode = self.cfg.title_mode();
            ui.with_layout(UiLayout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                // 最右先留边距，整排按钮不贴窗口右边缘
                ui.add_space(pad);
                // 关闭永远在最右
                if self.title_btn_close(ui) {
                    hide = true;
                }
                match mode {
                    TitleMode::Full => {
                        ui.add_space(8.0);
                        self.title_btn_pin(ui);
                        ui.add_space(8.0);
                        self.title_btn_settings(ui);
                        ui.add_space(8.0);
                        self.title_btn_theme(ui);
                        ui.add_space(8.0);
                        self.title_btn_add(ui);
                    }
                    TitleMode::Mini => {
                        // 只剩「⋯」：＋ / 主题 / 设置 / 图钉 都收进它的菜单
                        ui.add_space(8.0);
                        self.title_btn_more(ui);
                    }
                    TitleMode::Tiny => {}
                }
            });
        });

        ui.spacing_mut().interact_size.y = old_interact;

        // 竖向留白仍交给 item_spacing.y；横向间距全部手工给，宽度才能和 panel_size 对得上：
        // 竖版 = 左边距 | 标签条 | MID_GAP | 磁块 | 滚动条通道(GRID_BAR + pad) → 正好收到窗口右边。
        ui.spacing_mut().item_spacing = Vec2::new(pad, pad);
        match self.cfg.layout {
            Layout::Vertical => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(pad);
                    self.draw_strip(ui, true);
                    ui.add_space(MID_GAP);
                    self.draw_grid(ui, bg.min.y);
                });
            }
            Layout::Horizontal => {
                // 标签条已经在标题行里跟设置/关闭并排画过了，这里只画磁块
                ui.spacing_mut().item_spacing.y = MID_GAP;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(pad);
                    self.draw_grid(ui, bg.min.y);
                });
            }
        }

        // 标题行空白区就是拖窗口的手柄：横版从标签条右侧起，右侧那排按钮留给点击。
        // 0.9.24：宽度按「实际按钮区」算，并且不再用「至少 24」硬兜底——
        // 兜底会把拖动区硬塞到按钮底下，两者重叠、按钮抢事件，等于没有拖动区。
        let drag_x0 = if self.cfg.layout == Layout::Horizontal {
            (strip_right + 4.0).max(bg.min.x + 4.0)
        } else {
            bg.min.x + 4.0
        };
        let drag_x1 = (bg.max.x - pad - self.cfg.title_btns_w() - 4.0).max(drag_x0);
        if drag_x1 - drag_x0 > 8.0 {
            let drag_rect = Rect::from_min_size(
                Pos2::new(drag_x0, bg.min.y + 4.0),
                Vec2::new(drag_x1 - drag_x0, 22.0),
            );
            let drag = ui.interact(drag_rect, ui.id().with("md_drag"), Sense::drag());
            if drag.drag_started() {
                // 不用 StartDrag：那会把控制权交给 Windows 的模态移动循环，拖动期间本程序不出帧，
                // 就画不出"靠近边缘"的吸附提示。改成自己挪窗口（抓鼠标，指针跑出窗口也不掉拖）。
                if let Some(h) = self.hwnd {
                    let (cx, cy) = platform::cursor_pos();
                    let (wl, wt, _, _) = platform::window_rect(h);
                    self.win_drag = Some((cx, cy, wl, wt));
                    platform::capture_mouse(h);
                }
            }
        }

        // 内容超出可绘区域多少（间距调大、磁块变多时会超出）→ 交给 ui() 把窗口撑大
        let over = ui.min_rect().max - ui.max_rect().max;
        self.panel_over = Vec2::new(over.x.max(0.0), over.y.max(0.0));

        // 磁贴 / 分组的"编辑·删除"菜单：画在面板内部的浮层里，不会被窗口边界裁掉
        self.draw_menu(ui);
        self.paint_snap_hint(ui, bg);

        if hide {
            self.set_visible(&ctx, false);
        }
    }

    /// 拖动中靠近屏幕边缘时的吸附提示：对应边亮起一道半透明高亮 + 「松手吸附」字样
    pub(crate) fn paint_snap_hint(&self, ui: &Ui, bg: Rect) {
        let Some(dock) = self.snap_hint else { return };
        let p = ui.painter();
        let t = 5.0;
        let hi = Color32::from_rgba_unmultiplied(120, 190, 255, 150);
        let bar = match dock {
            Dock::Left => Rect::from_min_size(bg.min, Vec2::new(t, bg.height())),
            Dock::Right => {
                Rect::from_min_size(Pos2::new(bg.max.x - t, bg.min.y), Vec2::new(t, bg.height()))
            }
            Dock::Top => Rect::from_min_size(bg.min, Vec2::new(bg.width(), t)),
            Dock::Bottom => {
                Rect::from_min_size(Pos2::new(bg.min.x, bg.max.y - t), Vec2::new(bg.width(), t))
            }
        };
        p.rect_filled(bar, 2.0, hi);
        let ctr = match dock {
            Dock::Left => Pos2::new(bg.min.x + t + 54.0, bg.min.y + 16.0),
            Dock::Right => Pos2::new(bg.max.x - t - 54.0, bg.min.y + 16.0),
            Dock::Top => Pos2::new(bg.center().x, bg.min.y + 16.0),
            Dock::Bottom => Pos2::new(bg.center().x, bg.max.y - 16.0),
        };
        let txt = Rect::from_center_size(ctr, Vec2::new(84.0, 20.0));
        p.rect_filled(txt, 4.0, Color32::from_rgba_unmultiplied(20, 30, 45, 210));
        p.text(
            ctr,
            Align2::CENTER_CENTER,
            "松手吸附",
            FontId::proportional(12.0),
            Color32::from_rgb(200, 226, 255),
        );
    }

    /// 磁块 / 分组的"编辑·删除"浮层菜单，直接画在面板窗口内，避免被窗口边界裁剪。
    pub(crate) fn draw_menu(&mut self, ui: &mut Ui) {
        let title = self.title_menu;
        let tile = self.tile_menu;
        let group = self.group_menu;
        // kind：0 = ⋯ 折叠菜单（0.9.24），1 = 磁块菜单，2 = 分组菜单
        let (anchor, labels, kind): (Rect, &[&str], u8) = if let Some(a) = title {
            (a, &["新增磁块", "切换主题", "设置", "置顶开关"], 0)
        } else if let Some((_, a)) = tile {
            (a, &["编辑磁块", "删除磁块"], 1)
        } else if let Some((_, a)) = group {
            (a, &["编辑分组", "删除分组"], 2)
        } else {
            return;
        };

        let ctx = ui.ctx().clone();
        // 各种"关不掉"的兜底：Esc / 点到菜单外 / 菜单活了太久
        let pass_guard = ctx.input(|i| i.time) - self.menu_at > 0.12;
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let clicking = ctx.input(|i| i.pointer.any_pressed());
        let ptr = ctx.pointer_interact_pos();

        let panel = ui.max_rect();
        let w = 108.0;
        let row_h = 29.0;
        let pad = 5.0;
        let h = row_h * labels.len() as f32 + pad * 2.0;

        let mut x = anchor.min.x;
        let mut y = anchor.max.y + 2.0;
        if y + h > panel.max.y - 2.0 {
            y = anchor.min.y - 2.0 - h;
        }
        x = x.clamp(
            panel.min.x + 2.0,
            (panel.max.x - w - 2.0).max(panel.min.x + 2.0),
        );
        y = y.clamp(
            panel.min.y + 2.0,
            (panel.max.y - h - 2.0).max(panel.min.y + 2.0),
        );
        let box_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));

        let p = ui.painter();
        let pal = crate::theme::pal_of(ui);
        p.rect_filled(
            box_rect.translate(Vec2::new(0.0, 2.0)),
            8.0,
            Color32::from_black_alpha(if pal.dark { 90 } else { 26 }),
        );
        p.rect_filled(box_rect, 8.0, pal.card);
        p.rect_stroke(
            box_rect,
            8.0,
            Stroke::new(1.0, pal.line),
            StrokeKind::Inside,
        );

        let mut act: Option<u8> = None;
        for (k, label) in labels.iter().enumerate() {
            let r = Rect::from_min_size(
                Pos2::new(x + pad, y + pad + row_h * k as f32),
                Vec2::new(w - pad * 2.0, row_h),
            );
            let rr = ui.interact(r, ui.id().with(("md_menu_row", k)), Sense::click());
            if rr.hovered() {
                ui.painter().rect_filled(r, 5.0, pal.hover);
            }
            let color = if k == 1 { pal.danger } else { pal.text };
            ui.painter().text(
                Pos2::new(r.min.x + 9.0, r.center().y),
                Align2::LEFT_CENTER,
                *label,
                FontId::proportional(13.0),
                color,
            );
            if rr.clicked() && pass_guard {
                act = Some(k as u8);
            }
        }

        let clicked_out =
            clicking && pass_guard && !ptr.map(|pt| box_rect.contains(pt)).unwrap_or(false);
        if act.is_none() && (clicked_out || esc) {
            self.tile_menu = None;
            self.group_menu = None;
            self.title_menu = None;
            return;
        }

        let Some(k) = act else { return };
        if kind == 0 {
            self.title_menu = None;
            self.last_hover = ctx.input(|i| i.time);
            match k {
                0 => self.start_add_tile(),
                1 => self.toggle_theme(&ctx),
                2 => self.open_settings(),
                _ => self.toggle_pin(&ctx),
            }
            return;
        }
        if kind == 1 {
            let Some((idx, _)) = tile else { return };
            match k {
                0 => {
                    if let Some(t) = self.cfg.group().and_then(|g| g.tiles.get(idx)).cloned() {
                        let gi = self.cfg.active_group;
                        self.tile_draft = Some(TileDraft::new(idx, &t, false, gi));
                    }
                }
                _ => {
                    if let Some(g) = self.cfg.group_mut() {
                        if idx < g.tiles.len() {
                            g.tiles.remove(idx);
                        }
                    }
                    self.cfg.save();
                }
            }
            self.tile_menu = None;
            self.last_hover = ctx.input(|i| i.time);
        } else {
            let Some((gi, _)) = group else { return };
            match k {
                0 => {
                    if let Some(g) = self.cfg.groups.get(gi) {
                        self.group_draft = Some(GroupDraft::new(gi, g));
                    }
                }
                _ => {
                    if self.cfg.groups.len() > 1 {
                        self.cfg.groups.remove(gi);
                        self.cfg.active_group =
                            self.cfg.active_group.min(self.cfg.groups.len() - 1);
                        self.cfg.save();
                    }
                }
            }
            self.group_menu = None;
            self.last_hover = ctx.input(|i| i.time);
        }
    }

    // ---------------- 标题行按钮（0.9.24 抽成方法，可按宽度折叠） ----------------

    /// 关闭：点一下收进托盘（返回 true 表示该隐藏）
    fn title_btn_close(&mut self, ui: &mut Ui) -> bool {
        let (xr, xresp) = ui.allocate_exact_size(Vec2::new(24.0, 16.0), Sense::click());
        let xc = if xresp.hovered() {
            Color32::from_rgb(255, 150, 150)
        } else {
            Color32::from_white_alpha(150)
        };
        if xresp.hovered() {
            ui.painter()
                .circle_filled(xr.center(), 6.5, Color32::from_white_alpha(30));
        }
        let r = 3.4;
        let p = ui.painter();
        let cc = xr.center();
        p.line_segment(
            [Pos2::new(cc.x - r, cc.y - r), Pos2::new(cc.x + r, cc.y + r)],
            Stroke::new(1.5, xc),
        );
        p.line_segment(
            [Pos2::new(cc.x + r, cc.y - r), Pos2::new(cc.x - r, cc.y + r)],
            Stroke::new(1.5, xc),
        );
        xresp.clicked() || click_in(ui, xr)
    }

    /// 置顶锁定（图钉）：实心 = 锁在最顶层，空心 = 普通窗口
    fn title_btn_pin(&mut self, ui: &mut Ui) {
        let (toprect, topresp) = ui.allocate_exact_size(Vec2::new(24.0, 16.0), Sense::click());
        if topresp.hovered() {
            ui.painter()
                .circle_filled(toprect.center(), 6.5, Color32::from_white_alpha(30));
        }
        let locked = self.cfg.always_on_top;
        let tpc = if topresp.hovered() {
            Color32::from_rgb(255, 226, 150)
        } else if locked {
            Color32::from_white_alpha(160)
        } else {
            Color32::from_white_alpha(125)
        };
        let ctr = toprect.center();
        let p = ui.painter();
        // 钉帽：上窄下宽的梯形（0.9.17 随标题行压缩到 0.8 比例）
        let hat = vec![
            Pos2::new(ctr.x - 2.9, ctr.y - 5.0),
            Pos2::new(ctr.x + 2.9, ctr.y - 5.0),
            Pos2::new(ctr.x + 3.8, ctr.y - 1.4),
            Pos2::new(ctr.x - 3.8, ctr.y - 1.4),
        ];
        if locked {
            p.add(egui::Shape::convex_polygon(hat, tpc, Stroke::NONE));
        } else {
            p.add(egui::Shape::closed_line(hat, Stroke::new(1.3, tpc)));
        }
        // 针
        p.line_segment(
            [Pos2::new(ctr.x, ctr.y - 1.4), Pos2::new(ctr.x, ctr.y + 5.6)],
            Stroke::new(1.4, tpc),
        );
        if topresp.clicked() || click_in(ui, toprect) {
            self.toggle_pin(ui.ctx());
        }
    }

    /// 置顶开关（图钉按钮与 ⋯ 菜单共用）
    fn toggle_pin(&mut self, ctx: &egui::Context) {
        self.cfg.always_on_top = !self.cfg.always_on_top;
        if let Some(h) = self.hwnd {
            crate::platform::set_topmost_lock(h, self.cfg.always_on_top);
        }
        self.cfg.save();
        self.dlog(&format!(
            "topmost -> {}",
            if self.cfg.always_on_top {
                "lock"
            } else {
                "unlock"
            }
        ));
        // 解锁后贴边自动收起会被暂停；万一此刻正收成抓手条，立刻展开回面板
        self.after_topmost_change(ctx);
    }

    /// 设置（六角螺母）
    fn title_btn_settings(&mut self, ui: &mut Ui) {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 16.0), Sense::click());
        let c = if resp.hovered() {
            Color32::from_rgb(235, 240, 250)
        } else {
            Color32::from_white_alpha(150)
        };
        let p = ui.painter();
        let ctr = rect.center();
        // 六角螺母 + 中心圆孔：闭合多边形轮廓，和「太阳/月亮」的放射状图案不是一套形状，
        // 小框里也不会糊成一团（旧的圆环+8 根放射齿会被看成太阳）
        let r_out = 5.6;
        let hex: Vec<Pos2> = (0..6)
            .map(|k| {
                let a = std::f32::consts::TAU * (k as f32) / 6.0 + std::f32::consts::FRAC_PI_6;
                Pos2::new(ctr.x + a.cos() * r_out, ctr.y + a.sin() * r_out)
            })
            .collect();
        p.add(egui::Shape::closed_line(hex, Stroke::new(1.5, c)));
        p.circle_stroke(ctr, 2.4, Stroke::new(1.5, c));
        if resp.clicked() || click_in(ui, rect) {
            self.open_settings();
        }
    }

    /// 打开设置窗（记住打开那一刻的配置，点「关闭」要能整体回滚）
    fn open_settings(&mut self) {
        if !self.settings_open {
            self.settings_base = Some(self.cfg.clone());
        }
        self.settings_open = true;
    }

    /// 主题切换：深色画太阳、浅色画月亮，一眼能看出点它会切到哪边
    fn title_btn_theme(&mut self, ui: &mut Ui) {
        let (trect, tresp) = ui.allocate_exact_size(Vec2::new(24.0, 16.0), Sense::click());
        if tresp.hovered() {
            ui.painter()
                .circle_filled(trect.center(), 6.5, Color32::from_white_alpha(30));
        }
        let tc = if tresp.hovered() {
            Color32::from_rgb(255, 226, 150)
        } else {
            Color32::from_white_alpha(150)
        };
        let ctr = trect.center();
        let p = ui.painter();
        if self.cfg.theme.is_dark() {
            let r = 2.7;
            p.circle_filled(ctr, r, tc);
            for k in 0..8 {
                let a = std::f32::consts::TAU * (k as f32) / 8.0;
                let (s, co) = (a.sin(), a.cos());
                p.line_segment(
                    [
                        Pos2::new(ctr.x + co * (r + 1.3), ctr.y + s * (r + 1.3)),
                        Pos2::new(ctr.x + co * (r + 2.7), ctr.y + s * (r + 2.7)),
                    ],
                    Stroke::new(1.4, tc),
                );
            }
        } else {
            p.circle_stroke(ctr, 4.2, Stroke::new(1.4, tc));
            p.circle_filled(Pos2::new(ctr.x + 2.1, ctr.y - 1.3), 3.7, self.panel_bg());
        }
        if tresp.clicked() || click_in(ui, trect) {
            self.toggle_theme(ui.ctx());
        }
    }

    /// 明暗切换（主题按钮与 ⋯ 菜单共用）
    fn toggle_theme(&mut self, ctx: &egui::Context) {
        self.cfg.theme.toggle();
        crate::theme::apply(ctx, self.cfg.theme.is_dark());
        self.applied_dark = self.cfg.theme.is_dark();
        self.cfg.save();
        self.dlog(&format!("theme -> {}", self.cfg.theme.label()));
    }

    /// ＋ 新增磁块：和网格末尾的「+」槽同一套流程
    fn title_btn_add(&mut self, ui: &mut Ui) {
        let (prect, presp) = ui.allocate_exact_size(Vec2::new(24.0, 16.0), Sense::click());
        if presp.hovered() {
            ui.painter()
                .circle_filled(prect.center(), 6.5, Color32::from_white_alpha(30));
        }
        let pc = if presp.hovered() {
            Color32::from_rgb(150, 240, 190)
        } else {
            Color32::from_white_alpha(150)
        };
        let ctr = prect.center();
        let r = 3.7;
        let p = ui.painter();
        p.line_segment(
            [Pos2::new(ctr.x - r, ctr.y), Pos2::new(ctr.x + r, ctr.y)],
            Stroke::new(1.5, pc),
        );
        p.line_segment(
            [Pos2::new(ctr.x, ctr.y - r), Pos2::new(ctr.x, ctr.y + r)],
            Stroke::new(1.5, pc),
        );
        if presp.clicked() || click_in(ui, prect) {
            self.start_add_tile();
        }
    }

    /// ⋯ 折叠菜单入口：＋ / 主题 / 设置 / 图钉 都在它的菜单里
    fn title_btn_more(&mut self, ui: &mut Ui) {
        let (mrect, mresp) = ui.allocate_exact_size(Vec2::new(24.0, 16.0), Sense::click());
        if mresp.hovered() {
            ui.painter()
                .circle_filled(mrect.center(), 6.5, Color32::from_white_alpha(30));
        }
        let c = if mresp.hovered() {
            Color32::from_rgb(235, 240, 250)
        } else {
            Color32::from_white_alpha(150)
        };
        let ctr = mrect.center();
        let p = ui.painter();
        for k in -1..=1 {
            p.circle_filled(Pos2::new(ctr.x + k as f32 * 4.4, ctr.y), 1.5, c);
        }
        if mresp.clicked() || click_in(ui, mrect) {
            self.menu_at = ui.ctx().input(|i| i.time);
            self.title_menu = Some(mrect);
            // 别的菜单顺手关掉，免得两个叠在一起
            self.tile_menu = None;
            self.group_menu = None;
        }
    }
}
