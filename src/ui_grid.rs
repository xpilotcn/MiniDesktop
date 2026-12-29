//! 磁块网格层：磁块绘制、悬停动效、滚动区与自绘滚动条。
use egui::{
    Align, Align2, Color32, FontId, Layout as UiLayout, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};

use crate::app::App;
use crate::app::{drag_preview, family_of, fx_preview};
use crate::config::{Tile, GRID_BAR, TILE_NAME_MAX};
use crate::dialogs::TileDraft;
use crate::ui_common::*;

/// 空白磁块 / 预览块的底板透明度比例（0.9.25）：磁块色压到 25%，
/// 既和实心磁块分得开，也和网格末尾那块全透明的「＋」槽形成对比
const BLANK_BG_RATIO: f32 = 0.25;

impl App {
    /// 画一块磁块（底板 + 动效 + 居中文字），返回实际画出来的视觉矩形。
    /// 网格里的常驻块、拖动时跟手的幽灵块都走这一条路，保证长得一模一样。
    pub(crate) fn paint_tile_at(
        &self,
        p: &egui::Painter,
        base: Rect,
        t: &Tile,
        fx: crate::config::HoverFx,
        tf: f32,
        ptr: Option<Pos2>,
    ) -> Rect {
        let label = if t.label.trim().is_empty() {
            auto_label(&t.action)
        } else {
            t.label.clone()
        };
        let label: String = label.chars().take(TILE_NAME_MAX).collect();
        let global_a = self.cfg.tile_alpha as f32 / 255.0;
        let a = (t.bg[3] as f32 * global_a).round().clamp(0.0, 255.0) as u8;
        let bg = Color32::from_rgba_unmultiplied(t.bg[0], t.bg[1], t.bg[2], a);
        let fa = (t.fg[3] as f32).round().clamp(0.0, 255.0) as u8;
        let fg = Color32::from_rgba_unmultiplied(t.fg[0], t.fg[1], t.fg[2], fa);
        let vis = crate::tilefx::visual_rect(base, fx, tf);
        crate::tilefx::paint_tile(p, base, vis, self.cfg.tile_radius, bg, fx, tf, ptr);
        let fam = family_of(&self.cfg.font_family);
        let tsize = fit_text_size(p, vis, &label, self.cfg.font_size, &fam);
        let shadow = if self.cfg.font_shadow {
            Some(Color32::from_black_alpha(130))
        } else {
            None
        };
        paint_centered(p, vis, &label, tsize, fam, fg, self.cfg.font_bold, shadow);
        vis
    }

    /// 新增磁块：只开设置窗 + 在网格末尾画一块"预览磁块"，配置里什么都不加；
    /// 点「保存」才真正落地，点「取消」预览块直接消失。标题栏的「＋」和网格里的「+」槽都走这里。
    pub(crate) fn start_add_tile(&mut self) {
        let count = self.cfg.group().map(|g| g.tiles.len()).unwrap_or(0);
        let nt = self.cfg.new_tile();
        let gi = self.cfg.active_group;
        self.tile_draft = Some(TileDraft::new(count, &nt, true, gi));
    }

    pub(crate) fn draw_grid(&mut self, ui: &mut Ui, content_top: f32) {
        let cols = self.cfg.grid_cols();
        let rows = self.cfg.grid_rows();
        let view_cols = self.cfg.view_cols();
        let view_rows = self.cfg.view_rows();
        let gap = self.cfg.tile_gap.clamp(0.0, 40.0);
        let size = Vec2::new(self.cfg.tile_w.max(1.0), self.cfg.tile_h.max(1.0));
        let count = self.cfg.group().map(|g| g.tiles.len()).unwrap_or(0);
        // 新建磁块还没保存时，网格末尾先画一块"预览磁块"（不写进配置）；
        // 分类选的是别的分组时不画，免得预览落在当前分组、保存后却跑到别处
        let preview: Option<Tile> = match &self.tile_draft {
            Some(d) if d.is_new && d.group == self.cfg.active_group => Some(d.apply()),
            _ => None,
        };
        let total = count + usize::from(preview.is_some());
        let mut slots: Vec<Rect> = Vec::new();
        let mut run: Option<usize> = None;
        let mut menu: Option<(usize, Rect)> = None;
        let mut add = false;
        // 0.9.25：空白磁块 / 预览块中心的「−」被点中，等于删掉这块（预览块 = 取消新增）
        let mut del: Option<usize> = None;
        // 菜单开着的时候，磁贴本身的点击一律不响应，避免"点菜单顺带把磁贴跑了"
        let menu_busy = self.tile_menu.is_some() || self.group_menu.is_some();
        let mut ptr = ui.ctx().pointer_interact_pos();
        let mut dragging = self.drag_tile;
        // 验收开关：假装正在拖着第一块（指针放在面板中间偏右），好截图看效果
        if drag_preview() && dragging.is_none() && count > 0 {
            dragging = Some(0);
            let m = ui.max_rect();
            ptr = Some(Pos2::new(
                m.center().x + size.x * 0.55,
                m.center().y - size.y * 0.1,
            ));
        }
        let mut hover_tip: Option<(usize, Rect)> = None;

        // 可视区（一屏最多 10 行 / 10 列）与内容区（实际行×列）分开算：
        // 内容超出就在可视区里滚动，面板本身永远只按可视区大小长，磁块不会被panel边缘截断。
        let view = Vec2::new(
            view_cols as f32 * size.x + (view_cols - 1) as f32 * gap,
            view_rows as f32 * size.y + (view_rows - 1) as f32 * gap,
        );
        let content = Vec2::new(
            cols as f32 * size.x + (cols - 1) as f32 * gap,
            rows as f32 * size.y + (rows - 1) as f32 * gap,
        );
        let max_scroll = Vec2::new((content.x - view.x).max(0.0), (content.y - view.y).max(0.0));
        self.grid_scroll.x = self.grid_scroll.x.clamp(0.0, max_scroll.x);
        self.grid_scroll.y = self.grid_scroll.y.clamp(0.0, max_scroll.y);
        let origin = ui.cursor().min;
        // 实测"面板顶 → 网格顶"的偏移：面板顶 = 内容区顶 - 上内边距(VPAD)
        {
            let off = origin.y - content_top;
            if off.is_finite() && off >= 0.0 {
                self.grid_off = off;
            }
        }

        if let Some(seek) = self.grid_seek {
            self.grid_scroll = seek;
        }
        let mut sa = egui::ScrollArea::both()
            .id_salt("tile_grid")
            .max_width(view.x)
            .max_height(view.y)
            .auto_shrink([false, false])
            // 自绘那条可变色滚动条，egui 自带的关掉，免得两条叠在一起
            .scroll_bar_visibility(egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .scroll_source(egui::containers::scroll_area::ScrollSource {
                // 拖动磁块排序要吃掉指针拖动，所以滚动区自己不接管拖拽
                drag: egui::containers::scroll_area::DragScroll::Never,
                mouse_wheel: true,
                scroll_bar: false,
            });
        if let Some(seek) = self.grid_seek {
            sa = sa
                .horizontal_scroll_offset(seek.x)
                .vertical_scroll_offset(seek.y);
        }
        // 套一个尺寸正好等于可视区（最多 10 行 × 10 列）的容器：
        // ScrollArea 的可用宽高被锁死，不会因为外层多一点空间就露出半列/半行磁块。
        let out = ui
            .allocate_ui_with_layout(view, UiLayout::top_down(Align::Min), |ui| {
                let inner = sa.show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
                        for _r in 0..rows {
                            ui.horizontal(|ui| {
                                for _c in 0..cols {
                                    let idx = slots.len();
                                    let (rect, resp) =
                                        ui.allocate_exact_size(size, Sense::click_and_drag());
                                    slots.push(rect);
                                    if idx < total {
                                        let is_prev = idx >= count;
                                        let t = if is_prev {
                                            preview.clone().unwrap()
                                        } else {
                                            self.cfg.group().unwrap().tiles[idx].clone()
                                        };
                                        // 0.9.25：空白磁块（没名字没动作）和未保存的预览块，
                                        // 底板压到 25% 半透明，和网格末尾那个全透明的「＋」槽形成对比
                                        let blank = !is_prev && t.is_blank();
                                        // 字号 / 字体 / 粗体统一走全局设置，磁块不再单独设置
                                        let fx = self.cfg.hover_fx;
                                        let held = resp.hovered() || resp.dragged();
                                        // 被拎走的那块在原位只留一个虚线空位，实体跟着指针走
                                        let is_src = dragging == Some(idx) && ptr.is_some();
                                        let fx_t = if fx == crate::config::HoverFx::None {
                                            0.0
                                        } else if fx_preview() {
                                            1.0
                                        } else {
                                            ui.ctx().animate_bool_with_time(
                                                ui.id().with(("tile_fx", idx)),
                                                held && !is_src,
                                                0.12,
                                            )
                                        };
                                        let vis = if is_src {
                                            let p = ui.painter();
                                            p.rect_filled(
                                                rect,
                                                self.cfg.tile_radius,
                                                Color32::from_black_alpha(45),
                                            );
                                            p.rect_stroke(
                                                rect,
                                                self.cfg.tile_radius,
                                                Stroke::new(1.2, Color32::from_white_alpha(120)),
                                                StrokeKind::Inside,
                                            );
                                            rect
                                        } else {
                                            let faded = if blank || is_prev {
                                                Some(t.faded(BLANK_BG_RATIO))
                                            } else {
                                                None
                                            };
                                            self.paint_tile_at(
                                                ui.painter(),
                                                rect,
                                                faded.as_ref().unwrap_or(&t),
                                                fx,
                                                fx_t,
                                                ui.ctx().pointer_hover_pos(),
                                            )
                                        };
                                        // 右上角"⋯"编辑入口（热区 34px，用户反馈原来太小），跟着视觉矩形一起浮
                                        let btn = Rect::from_center_size(
                                            Pos2::new(vis.max.x - 17.0, vis.min.y + 17.0),
                                            Vec2::splat(34.0),
                                        );
                                        if is_prev {
                                            // 预览磁块（弹窗还没保存）：虚框示意，不做任何交互
                                            ui.painter().rect_stroke(
                                                vis,
                                                self.cfg.tile_radius,
                                                Stroke::new(1.4, Color32::from_white_alpha(120)),
                                                StrokeKind::Inside,
                                            );
                                            ui.painter().text(
                                                Pos2::new(vis.center().x, vis.max.y - 9.0),
                                                Align2::CENTER_CENTER,
                                                "预览",
                                                FontId::proportional(10.0),
                                                Color32::from_white_alpha(150),
                                            );
                                        } else if resp.hovered() || resp.dragged() {
                                            let p = ui.painter();
                                            p.circle_filled(
                                                btn.center(),
                                                12.0,
                                                Color32::from_black_alpha(120),
                                            );
                                            p.circle_stroke(
                                                btn.center(),
                                                12.0,
                                                Stroke::new(1.0, Color32::from_white_alpha(110)),
                                            );
                                            dots3(p, btn.center());
                                        }
                                        // 0.9.25：空白块 / 预览块正中心的「−」，线宽与长度对齐「＋」槽的 24px 十字，
                                        // 热区也给 34×34，点一下就把这块删掉（预览块等于取消新增）
                                        let minus_hot = if is_prev || blank {
                                            let c = vis.center();
                                            let hot = Rect::from_center_size(c, Vec2::splat(34.0));
                                            let col =
                                                Color32::from_white_alpha(if resp.hovered() {
                                                    205
                                                } else {
                                                    160
                                                });
                                            ui.painter().line_segment(
                                                [
                                                    Pos2::new(c.x - 6.5, c.y),
                                                    Pos2::new(c.x + 6.5, c.y),
                                                ],
                                                Stroke::new(2.4, col),
                                            );
                                            Some(hot)
                                        } else {
                                            None
                                        };
                                        if !menu_busy && resp.clicked() {
                                            let p = resp
                                                .interact_pointer_pos()
                                                .unwrap_or(rect.center());
                                            if let Some(hot) = minus_hot {
                                                if hot.contains(p) {
                                                    del = Some(idx);
                                                }
                                            } else if !is_prev {
                                                if btn.contains(p) {
                                                    menu = Some((
                                                        idx,
                                                        Rect::from_min_size(
                                                            btn.center(),
                                                            Vec2::ZERO,
                                                        ),
                                                    ));
                                                } else {
                                                    run = Some(idx);
                                                }
                                            }
                                        }
                                        if !is_prev && resp.secondary_clicked() {
                                            let p = resp
                                                .interact_pointer_pos()
                                                .unwrap_or(rect.center());
                                            menu = Some((idx, Rect::from_min_size(p, Vec2::ZERO)));
                                        }
                                        if !is_prev && resp.drag_started() {
                                            self.drag_tile = Some(idx);
                                            if let Some(p) = ui.ctx().pointer_interact_pos() {
                                                self.drag_grab = p - rect.min;
                                            }
                                        }
                                        if !is_prev && resp.hovered() && !resp.dragged() {
                                            hover_tip = Some((idx, rect));
                                        }
                                        if !is_prev && dragging.is_some() {
                                            if let Some(p) = ptr {
                                                if rect.contains(p) {
                                                    ui.painter().rect_stroke(
                                                        rect,
                                                        self.cfg.tile_radius,
                                                        Stroke::new(
                                                            2.0,
                                                            Color32::from_rgb(255, 214, 102),
                                                        ),
                                                        StrokeKind::Inside,
                                                    );
                                                }
                                            }
                                        }
                                    } else if idx == total {
                                        ui.painter().rect_stroke(
                                            rect,
                                            self.cfg.tile_radius,
                                            Stroke::new(1.2, Color32::from_white_alpha(70)),
                                            StrokeKind::Inside,
                                        );
                                        ui.painter().text(
                                            rect.center(),
                                            Align2::CENTER_CENTER,
                                            "+",
                                            FontId::proportional(24.0),
                                            Color32::from_white_alpha(160),
                                        );
                                        if resp.clicked() && !menu_busy {
                                            add = true;
                                        }
                                    }
                                }
                            });
                        }
                    });
                });
                inner
            })
            .inner;

        // 滚轮/滚动区自己算出的偏移量回写；拖动滚动条期间以拖动目标为准，偏离超过阈值就继续喂
        let landed = Vec2::new(
            out.state.offset().x.clamp(0.0, max_scroll.x),
            out.state.offset().y.clamp(0.0, max_scroll.y),
        );
        match self.grid_seek {
            Some(seek) if (landed - seek).length() < 1.5 => {
                self.grid_scroll = landed;
                self.grid_seek = None;
            }
            Some(seek) => self.grid_scroll = seek,
            None => self.grid_scroll = landed,
        }

        // 自绘滚动条：细、会缓慢变色，鼠标靠近/拖动时变宽
        let pad = self.cfg.panel_pad.clamp(0.0, 40.0);
        self.draw_grid_bars(ui, origin, view, content, max_scroll, pad);

        // 备注提示：画在面板内部的浮层（egui 自带 tooltip 会被窗口边界裁掉）
        if let Some((i, r)) = hover_tip {
            if self.tile_menu.is_none() && self.group_menu.is_none() {
                if let Some(t) = self.cfg.group().and_then(|g| g.tiles.get(i)) {
                    if t.show_remark && !t.remark.trim().is_empty() {
                        let tip = t.remark.clone();
                        draw_tip(ui, r, &tip);
                    }
                }
            }
        }

        // 拖动中的磁块：实体跟着指针走、画在最上层，并叠一层更浓的"拎起来"投影。
        // 原位由上面的 is_src 分支留虚线空位，这里只负责那只会跑的块。
        if let (Some(from), Some(p)) = (dragging, ptr) {
            if ui.ctx().input(|i| i.pointer.any_down()) || drag_preview() {
                if let Some(t) = self.cfg.group().and_then(|g| g.tiles.get(from)).cloned() {
                    let fx = self.cfg.hover_fx;
                    let base = Rect::from_min_size(p - self.drag_grab, size);
                    let vis = crate::tilefx::visual_rect(base, fx, 1.0);
                    let layer =
                        egui::LayerId::new(egui::Order::Foreground, ui.id().with("tile_ghost"));
                    let gp = ui.ctx().layer_painter(layer);
                    crate::tilefx::paint_lift_shadow(&gp, vis, self.cfg.tile_radius, 1.0);
                    self.paint_tile_at(&gp, base, &t, fx, 1.0, Some(p));
                }
            }
        }

        // 拖动排序：松手时落到指针所在格
        if let Some(from) = self.drag_tile {
            if ui.ctx().input(|i| i.pointer.any_released()) {
                // 落在分组标签上 = 改归属（高亮的那条就是目标，标签由 draw_strip 画在前面）
                let over_pill = self.strip_drop;
                if let Some(gi) = over_pill.filter(|gi| *gi != self.cfg.active_group) {
                    let ai = self.cfg.active_group;
                    let ok = gi < self.cfg.groups.len()
                        && ai < self.cfg.groups.len()
                        && from < self.cfg.groups[ai].tiles.len();
                    if ok {
                        let t = self.cfg.groups[ai].tiles.remove(from);
                        self.cfg.groups[gi].tiles.push(t);
                        self.cfg.fixup();
                        self.cfg.save();
                        self.strip_active = self.cfg.active_group;
                    }
                } else if let Some(to) = ptr.and_then(|p| slots.iter().position(|r| r.contains(p)))
                {
                    let to = to.min(count);
                    if to != from {
                        if let Some(g) = self.cfg.group_mut() {
                            if from < g.tiles.len() {
                                let t = g.tiles.remove(from);
                                let at = to.min(g.tiles.len());
                                g.tiles.insert(at, t);
                            }
                        }
                        self.cfg.save();
                    }
                }
                self.drag_tile = None;
                self.strip_drop = None;
                ui.ctx().request_repaint();
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(60));
            }
        }

        if let Some(i) = run {
            let tile = self.cfg.group().unwrap().tiles[i].clone();
            if let Err(e) = crate::actions::run_tile(&tile) {
                let t = ui.ctx().input(|i| i.time);
                self.msg = Some((e, t));
            }
        }
        // 0.9.25：点中空白块 / 预览块中心的「−」→ 直接删（预览块 = 取消这次新增）
        if let Some(i) = del {
            if i >= count {
                self.tile_draft = None;
            } else if let Some(g) = self.cfg.group_mut() {
                if i < g.tiles.len() {
                    g.tiles.remove(i);
                }
                self.cfg.save();
            }
            self.tile_menu = None;
            ui.ctx().request_repaint();
        }
        if let Some(m) = menu {
            self.tile_menu = Some(m);
            self.group_menu = None;
            self.menu_at = ui.ctx().input(|i| i.time);
        }
        if add {
            self.start_add_tile();
        }
    }

    /// 自绘网格滚动条：竖条贴在网格右侧、横条贴在网格下方（都在面板为它预留的窄通道里）。
    /// 平时 4px 细条、色相缓慢循环；鼠标靠近变 7px、按住拖动变 8px，拖动/滚动都能改`self.grid_scroll`。
    pub(crate) fn draw_grid_bars(
        &mut self,
        ui: &mut Ui,
        origin: Pos2,
        view: Vec2,
        content: Vec2,
        max_scroll: Vec2,
        _pad: f32,
    ) {
        let need_v = max_scroll.y > 0.5;
        let need_h = max_scroll.x > 0.5;
        if !need_v && !need_h {
            return;
        }
        // 滚动条放在"磁块外沿 → 面板右边缘"这段通道的正中间：
        // 通道宽取实际可用宽度（横版被最小宽撑宽时也不会让滚动条悬在中间），至少留 GRID_BAR。
        let lane = (ui.max_rect().max.x - (origin.x + view.x)).max(GRID_BAR);
        let t = ui.input(|i| i.time) as f32;
        let hue = (t * 0.08) % 1.0;
        let idle = Color32::from(egui::ecolor::Hsva::new(hue, 0.50, 0.95, 0.55));
        let hot = Color32::from(egui::ecolor::Hsva::new(hue, 0.62, 1.0, 0.95));
        let track_c = Color32::from_white_alpha(26);

        if need_v {
            let hit = Rect::from_min_size(
                Pos2::new(origin.x + view.x, origin.y),
                Vec2::new(lane, view.y),
            );
            let resp = ui.interact(hit, ui.id().with("grid_vbar"), Sense::click_and_drag());
            let w = if resp.dragged() {
                8.0
            } else if resp.hovered() {
                7.0
            } else {
                4.0
            };
            let cx = hit.center().x;
            let p = ui.painter();
            p.rect_filled(
                Rect::from_min_max(
                    Pos2::new(cx - 2.0, origin.y),
                    Pos2::new(cx + 2.0, origin.y + view.y),
                ),
                2.0,
                track_c,
            );
            let span = (view.y - 0.0).max(1.0);
            let (off, maxs) = (
                self.grid_seek.map(|s| s.y).unwrap_or(self.grid_scroll.y),
                max_scroll.y,
            );
            let len = ((span / content.y) * span).clamp(24.0, span);
            let y = origin.y + (off / maxs) * (span - len);
            let hr =
                Rect::from_min_max(Pos2::new(cx - w * 0.5, y), Pos2::new(cx + w * 0.5, y + len));
            p.rect_filled(
                hr,
                w * 0.5,
                if resp.hovered() || resp.dragged() {
                    hot
                } else {
                    idle
                },
            );
            if resp.dragged() {
                let d = resp.drag_delta().y;
                let travel = (span - len).max(1.0);
                self.grid_seek = Some(Vec2::new(
                    self.grid_seek.map(|s| s.x).unwrap_or(self.grid_scroll.x),
                    (off + d / travel * maxs).clamp(0.0, maxs),
                ));
                ui.ctx().request_repaint();
            } else if resp.clicked() {
                if let Some(q) = resp.interact_pointer_pos() {
                    let frac =
                        ((q.y - origin.y - len * 0.5) / (span - len).max(1.0)).clamp(0.0, 1.0);
                    self.grid_seek = Some(Vec2::new(
                        self.grid_seek.map(|s| s.x).unwrap_or(self.grid_scroll.x),
                        frac * maxs,
                    ));
                }
            }
        }

        if need_h {
            let hit = Rect::from_min_size(
                Pos2::new(origin.x, origin.y + view.y),
                Vec2::new(view.x, lane),
            );
            let resp = ui.interact(hit, ui.id().with("grid_hbar"), Sense::click_and_drag());
            let w = if resp.dragged() {
                8.0
            } else if resp.hovered() {
                7.0
            } else {
                4.0
            };
            let cy = hit.center().y;
            let p = ui.painter();
            p.rect_filled(
                Rect::from_min_max(
                    Pos2::new(origin.x, cy - 2.0),
                    Pos2::new(origin.x + view.x, cy + 2.0),
                ),
                2.0,
                track_c,
            );
            let span = view.x.max(1.0);
            let (off, maxs) = (
                self.grid_seek.map(|s| s.x).unwrap_or(self.grid_scroll.x),
                max_scroll.x,
            );
            let len = ((span / content.x) * span).clamp(24.0, span);
            let x = origin.x + (off / maxs) * (span - len);
            let hr =
                Rect::from_min_max(Pos2::new(x, cy - w * 0.5), Pos2::new(x + len, cy + w * 0.5));
            p.rect_filled(
                hr,
                w * 0.5,
                if resp.hovered() || resp.dragged() {
                    hot
                } else {
                    idle
                },
            );
            if resp.dragged() {
                let d = resp.drag_delta().x;
                let travel = (span - len).max(1.0);
                self.grid_seek = Some(Vec2::new(
                    (off + d / travel * maxs).clamp(0.0, maxs),
                    self.grid_seek.map(|s| s.y).unwrap_or(self.grid_scroll.y),
                ));
                ui.ctx().request_repaint();
            } else if resp.clicked() {
                if let Some(q) = resp.interact_pointer_pos() {
                    let frac =
                        ((q.x - origin.x - len * 0.5) / (span - len).max(1.0)).clamp(0.0, 1.0);
                    self.grid_seek = Some(Vec2::new(
                        frac * maxs,
                        self.grid_seek.map(|s| s.y).unwrap_or(self.grid_scroll.y),
                    ));
                }
            }
        }

        // 滚动条可见时让色相继续走
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(120));
    }

    // ---------------- 弹窗 ----------------
}
