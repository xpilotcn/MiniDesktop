//! 分组标签条层：竖版左侧竖条 / 横版顶部横条的绘制与拖动落点高亮。
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::app::App;
use crate::app::{drag_preview, family_of};
use crate::config::{GROUP_NAME_MAX, STRIP_ADD_H, STRIP_ADD_V, STRIP_ARROW, STRIP_GAP};
use crate::dialogs::GroupDraft;
use crate::ui_common::*;

impl App {
    /// 分组条：竖版在左侧、横版在上方。右键出菜单，拖动可排序。
    pub(crate) fn draw_strip(&mut self, ui: &mut Ui, vertical: bool) {
        let total = self.cfg.groups.len();
        let active = self.cfg.active_group;
        let mut switch_to: Option<usize> = None;
        let mut menu_for: Option<(usize, Rect)> = None;
        let mut edit_for: Option<usize> = None;
        let mut add = false;
        // (分组下标, 标签矩形)；下标 == total 表示"+"按钮
        let mut pills: Vec<(usize, Rect)> = Vec::new();
        let strip_bg = Color32::from_white_alpha(18);
        let mut dragging = self.drag_group;
        let mut ptr = ui.ctx().pointer_interact_pos();
        // 验收开关：假装正拖着第一个分组标签，指针落在标签条中段
        let preview_drag = drag_preview() && dragging.is_none() && total > 0;
        let strip_w = self.cfg.strip_w();
        let strip_h = self.cfg.strip_h();
        let fs = self.cfg.group_fs();
        let fam = family_of(&self.cfg.group_font_family);
        // 正拖着的磁块占的那块矩形：高亮和松手落点都按"磁块与标签的重叠面积"判，
        // 不再只看指针——贴着标签边一碰就亮，压住大半就一直亮着，随时松手都能丢进去
        let drag_box: Option<Rect> = match (self.drag_tile, ptr) {
            (Some(_), Some(p)) => Some(Rect::from_min_size(
                p - self.drag_grab,
                Vec2::new(self.cfg.tile_w.max(1.0), self.cfg.tile_h.max(1.0)),
            )),
            _ => None,
        };

        // 标签条一次最多露几个（含"+"）：竖版 10、横版 3。超了只在这条里滚动，面板不再变长/变宽。
        let cap = self.cfg.strip_cap(vertical).max(1);
        let items = total + 1;
        let overflow = items > cap;
        let shown = items.min(cap);
        let max_start = items.saturating_sub(shown);
        let mut start = self.strip_start.min(max_start);
        // 只在"选中的分组变了"时把它滚进可见范围；手动翻页时不跟选中项打架
        if active != self.strip_active {
            self.strip_active = active;
            if active < start {
                start = active;
            } else if active >= start + shown {
                start = (active + 1).saturating_sub(shown);
            }
        }
        start = start.min(max_start);
        self.strip_start = start;

        if vertical {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = STRIP_GAP;
                // 上翻箭头
                if overflow {
                    let (r, resp) =
                        ui.allocate_exact_size(Vec2::new(strip_w, STRIP_ARROW), Sense::click());
                    let can = start > 0;
                    paint_arrow(ui.painter(), r, true, true, can);
                    if resp.clicked() && can {
                        self.strip_start = start.saturating_sub(shown);
                    }
                }
                for k in start..(start + shown) {
                    if k == total {
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(strip_w, STRIP_ADD_V), Sense::click());
                        ui.painter().rect_filled(rect, 5.0, strip_bg);
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            "+",
                            FontId::proportional(15.0),
                            Color32::from_rgb(200, 210, 230),
                        );
                        if resp.clicked() {
                            add = true;
                        }
                        continue;
                    }
                    let i = k;
                    let name: String = self.cfg.groups[i]
                        .name
                        .chars()
                        .take(GROUP_NAME_MAX)
                        .collect();
                    let g = &self.cfg.groups[i];
                    let gcolor = g.fg;
                    let tag = g.tag_bg;
                    let chars: Vec<char> = name.chars().collect();
                    let h = self.cfg.pill_h(g);
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(strip_w, h), Sense::click_and_drag());
                    pills.push((i, rect));
                    let is_on = i == active;
                    let hover = resp.hovered();
                    let is_src = dragging == Some(i) && ptr.is_some();
                    if is_src {
                        // 被拎起来的那一个：原位只留空槽，实体在 Foreground 层跟手
                        let p = ui.painter();
                        p.rect_filled(rect, 5.0, Color32::from_white_alpha(8));
                        p.rect_stroke(
                            rect,
                            5.0,
                            Stroke::new(1.0, Color32::from_white_alpha(80)),
                            StrokeKind::Inside,
                        );
                    } else {
                        let bg = pill_bg(tag, is_on, hover, false);
                        paint_pill_v(
                            ui.painter(),
                            rect,
                            &chars,
                            gcolor,
                            fs,
                            fam.clone(),
                            is_on,
                            hover,
                            bg,
                        );
                    }
                    if dragging.is_some() {
                        if let Some(q) = ptr {
                            if rect.contains(q) && !is_src {
                                ui.painter().rect_stroke(
                                    rect.expand(1.0),
                                    6.0,
                                    Stroke::new(2.0, Color32::from_rgb(255, 214, 102)),
                                    StrokeKind::Inside,
                                );
                            }
                        }
                    }
                    // 磁块拖到标签上的高亮统一在下面按重叠面积画，这一分支只保留分组自身拖动的金框
                    if resp.clicked() && self.tile_menu.is_none() && self.group_menu.is_none() {
                        switch_to = Some(i);
                    }
                    if resp.secondary_clicked() {
                        let p = resp.interact_pointer_pos().unwrap_or(rect.center());
                        menu_for = Some((i, Rect::from_min_size(p, Vec2::ZERO)));
                    }
                    if resp.double_clicked() {
                        edit_for = Some(i);
                    }
                    if resp.drag_started() {
                        self.drag_group = Some(i);
                        if let Some(p) = ui.ctx().pointer_interact_pos() {
                            self.drag_grab = p - rect.min;
                        }
                    }
                }
                // 下翻箭头
                if overflow {
                    let (r, resp) =
                        ui.allocate_exact_size(Vec2::new(strip_w, STRIP_ARROW), Sense::click());
                    let can = start < max_start;
                    paint_arrow(ui.painter(), r, true, false, can);
                    if resp.clicked() && can {
                        self.strip_start = (start + shown).min(max_start);
                    }
                }
            });
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = STRIP_GAP;
                if overflow {
                    let (r, resp) =
                        ui.allocate_exact_size(Vec2::new(STRIP_ARROW, strip_h), Sense::click());
                    paint_arrow(ui.painter(), r, false, true, start > 0);
                    if resp.clicked() && start > 0 {
                        self.strip_start = start.saturating_sub(shown);
                    }
                }
                for k in start..(start + shown) {
                    if k == total {
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(STRIP_ADD_H, strip_h), Sense::click());
                        ui.painter().rect_filled(rect, 5.0, strip_bg);
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            "+",
                            FontId::proportional(15.0),
                            Color32::from_rgb(200, 210, 230),
                        );
                        if resp.clicked() {
                            add = true;
                        }
                        continue;
                    }
                    let i = k;
                    let name: String = self.cfg.groups[i]
                        .name
                        .chars()
                        .take(GROUP_NAME_MAX)
                        .collect();
                    let g = &self.cfg.groups[i];
                    let gcolor = g.fg;
                    let tag = g.tag_bg;
                    let w = self.cfg.pill_w(g);
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(w, strip_h), Sense::click_and_drag());
                    pills.push((i, rect));
                    let is_on = i == active;
                    let hover = resp.hovered();
                    let is_src = dragging == Some(i) && ptr.is_some();
                    if is_src {
                        let p = ui.painter();
                        p.rect_filled(rect, 5.0, Color32::from_white_alpha(8));
                        p.rect_stroke(
                            rect,
                            5.0,
                            Stroke::new(1.0, Color32::from_white_alpha(80)),
                            StrokeKind::Inside,
                        );
                    } else {
                        let bg = pill_bg(tag, is_on, hover, false);
                        paint_pill_h(
                            ui.painter(),
                            rect,
                            &name,
                            gcolor,
                            fs,
                            fam.clone(),
                            is_on,
                            hover,
                            bg,
                        );
                    }
                    if dragging.is_some() {
                        if let Some(q) = ptr {
                            if rect.contains(q) && !is_src {
                                ui.painter().rect_stroke(
                                    rect.expand(1.0),
                                    6.0,
                                    Stroke::new(2.0, Color32::from_rgb(255, 214, 102)),
                                    StrokeKind::Inside,
                                );
                            }
                        }
                    }
                    // 磁块拖到标签上的高亮统一在下面按重叠面积画，这一分支只保留分组自身拖动的金框
                    if resp.clicked() && self.tile_menu.is_none() && self.group_menu.is_none() {
                        switch_to = Some(i);
                    }
                    if resp.secondary_clicked() {
                        let p = resp.interact_pointer_pos().unwrap_or(rect.center());
                        menu_for = Some((i, Rect::from_min_size(p, Vec2::ZERO)));
                    }
                    if resp.double_clicked() {
                        edit_for = Some(i);
                    }
                    if resp.drag_started() {
                        self.drag_group = Some(i);
                        if let Some(p) = ui.ctx().pointer_interact_pos() {
                            self.drag_grab = p - rect.min;
                        }
                    }
                }
                if overflow {
                    let (r, resp) =
                        ui.allocate_exact_size(Vec2::new(STRIP_ARROW, strip_h), Sense::click());
                    paint_arrow(ui.painter(), r, false, false, start < max_start);
                    if resp.clicked() && start < max_start {
                        self.strip_start = (start + shown).min(max_start);
                    }
                }
            });
        }

        // 验收开关：标签位置要画完才知道，这里再补上"假装在拖"的指针位置
        if preview_drag {
            if let Some((i, r)) = pills.first().copied() {
                dragging = Some(i);
                ptr = Some(if vertical {
                    Pos2::new(r.center().x, r.min.y + r.height() * 1.8)
                } else {
                    Pos2::new(r.max.x + r.width() * 1.9, r.center().y)
                });
            }
        }

        // 拖动中的分组标签：被拎起来的那一块在最上层跟手（横版沿横轴、竖版沿纵轴），
        // 位置由指针决定，松手时的落点仍按 pills 判。
        if let (Some(from), Some(p)) = (dragging, ptr) {
            if ui.ctx().input(|i| i.pointer.any_down()) || drag_preview() {
                if let Some(orig) = pills.iter().find(|(i, _)| *i == from).map(|(_, r)| *r) {
                    if let Some(g) = self.cfg.groups.get(from) {
                        let name: String = g.name.chars().take(GROUP_NAME_MAX).collect();
                        let gcolor = g.fg;
                        let bg = pill_bg(g.tag_bg, true, true, true);
                        let ghost = if vertical {
                            Rect::from_min_size(
                                Pos2::new(orig.min.x, p.y - self.drag_grab.y),
                                orig.size(),
                            )
                        } else {
                            Rect::from_min_size(
                                Pos2::new(p.x - self.drag_grab.x, orig.min.y),
                                orig.size(),
                            )
                        };
                        let layer =
                            egui::LayerId::new(egui::Order::Foreground, ui.id().with("pill_ghost"));
                        let gp = ui.ctx().layer_painter(layer);
                        crate::tilefx::paint_lift_shadow(&gp, ghost, 6.0, 0.85);
                        if vertical {
                            let chars: Vec<char> = name.chars().collect();
                            paint_pill_v(
                                &gp,
                                ghost,
                                &chars,
                                gcolor,
                                fs,
                                fam.clone(),
                                true,
                                true,
                                bg,
                            );
                        } else {
                            paint_pill_h(
                                &gp,
                                ghost,
                                &name,
                                gcolor,
                                fs,
                                fam.clone(),
                                true,
                                true,
                                bg,
                            );
                        }
                    }
                }
            }
        }

        // 滚轮在标签条上滚：直接翻窗口，不必去点小箭头
        if overflow && self.drag_group.is_none() {
            let strip_rect = ui.min_rect();
            if let Some(p) = ptr {
                if strip_rect.contains(p) {
                    let dy = ui.ctx().input(|i| i.smooth_scroll_delta.y);
                    if dy.abs() > 0.5 {
                        let next = if dy < 0.0 {
                            start + 1
                        } else {
                            start.saturating_sub(1)
                        };
                        self.strip_start = next.min(max_start);
                        ui.ctx().request_repaint();
                    }
                }
            }
        }

        // 拖动排序：松手时看落在哪个分组上
        if let Some(from) = self.drag_group {
            if ui.ctx().input(|i| i.pointer.any_released()) {
                let to =
                    ptr.and_then(|p| pills.iter().find(|(_, r)| r.contains(p)).map(|(i, _)| *i));
                if let Some(to) = to {
                    if to != from && to < total {
                        let g = self.cfg.groups.remove(from);
                        self.cfg.groups.insert(to, g);
                        self.cfg.active_group = to;
                        self.cfg.save();
                    }
                }
                self.drag_group = None;
                ui.ctx().request_repaint();
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(60));
            }
        }

        // 记下这一帧各标签的位置：磁块拖过来松手时按它判落点
        self.strip_pills = pills.clone();

        // 磁块被拎着时：按"磁块矩形与标签矩形"的重叠面积选目标，重叠最多的那条整条亮起。
        // 只要真碰上一点（重叠 > 1px²）就亮；压住大半后自然是这条赢，一直亮着；松手就归到它。
        // 验收开关 drag-preview.flag：没有真拖动时，假装磁块正压在第 2 条标签上，方便截图核对高亮
        self.strip_drop = None;
        let drop_box: Option<Rect> = drag_box.or_else(|| {
            if drag_preview() && self.strip_pills.len() > 1 {
                self.strip_pills.get(1).map(|(_, r)| {
                    Rect::from_center_size(
                        r.center(),
                        Vec2::new(self.cfg.tile_w.max(1.0), self.cfg.tile_h.max(1.0)),
                    )
                })
            } else {
                None
            }
        });
        if let Some(dr) = drop_box {
            // 判定逻辑抽到 geom::pick_drop_target（纯函数 + 单测）；
            // 口径不变：不设比例闸门，碰上就亮，多个候选取占比最高的。
            self.strip_drop = crate::geom::pick_drop_target(dr, &self.strip_pills);
            if let Some(i) = self.strip_drop {
                if let Some(r) = self
                    .strip_pills
                    .iter()
                    .find(|(k, _)| *k == i)
                    .map(|(_, r)| *r)
                {
                    let p = ui.painter();
                    // 淡淡一层光晕 + 贴边亮绿框：不盖住标签文字，又能一眼看出"松手就丢这里"
                    p.rect_filled(
                        r.expand(3.0),
                        8.0,
                        Color32::from_rgba_unmultiplied(120, 240, 180, 46),
                    );
                    p.rect_stroke(
                        r.expand(2.5),
                        7.0,
                        Stroke::new(3.0, Color32::from_rgb(150, 255, 190)),
                        StrokeKind::Middle,
                    );
                }
            }
        }

        if let Some((i, r)) = menu_for {
            self.cfg.active_group = i;
            self.group_menu = Some((i, r));
            self.tile_menu = None;
            self.menu_at = ui.ctx().input(|i| i.time);
        }
        if let Some(i) = switch_to {
            if self.cfg.active_group != i {
                self.cfg.active_group = i;
                self.cfg.save();
            }
        }
        if add {
            let n = self.cfg.groups.len() + 1;
            let g = self.cfg.new_group(n);
            self.cfg.groups.push(g);
            self.cfg.active_group = self.cfg.groups.len() - 1;
            self.cfg.fixup();
            self.cfg.save();
            // 新分组在末尾，滚到能看见它的位置
            self.strip_start = usize::MAX;
        }
        // 双击分组标签：直接打开编辑分组
        if let Some(i) = edit_for {
            if self.tile_menu.is_none() && self.group_menu.is_none() {
                if let Some(g) = self.cfg.groups.get(i) {
                    self.group_draft = Some(GroupDraft::new(i, g));
                }
                if self.cfg.active_group != i {
                    self.cfg.active_group = i;
                    self.cfg.save();
                }
            }
        }
    }
}
