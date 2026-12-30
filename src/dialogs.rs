//! 磁块设置、分组编辑、全局设置三个窗口。
//! 关键点：编辑中的内容保存在 App 里的 draft 结构上，不能每帧从配置重建（否则输入不进去）。
//! 视觉约定：所有数值调节统一用「− 数字框 +」步进控件，三个窗口的按钮造型完全一致。

use std::sync::mpsc::Sender;

use egui::{Align2, Color32, Context, Pos2, Rect, RichText, Sense, Ui, Vec2};

use crate::config::{
    fit_group_name, font_label, group_name_units, Action, AppTheme, Config, Group, Layout, Tile,
    FONT_LIST, GROUP_NAME_MAX, GROUP_UNITS_MAX, TILE_NAME_MAX,
};
use crate::palette;
use crate::platform::{self, TrayCmd};
use crate::theme::{self, BTN_H, BTN_W, CTRL_H, LABEL_W, SMALL, TEXT};

/// 弹窗里字段标签的列宽
const FLABEL: f32 = LABEL_W;

// ---------------- 弹窗尺寸与滚动条口径 ----------------
// 三个设置窗共用同一套口径，宽度从"小色块尺寸"反推：
//   控件列宽 = 8 个 30px 色块 + 7 个 6px 间隔 = 282（palette::pal_w）
//   内容区 = 标签列 96 + 间距 8 + 控件列 282 = 386
//   窗宽   = 左内边距 12 + 内容区 + 5px 间隙 + 滚动条 10px + 5px = 418
// 这样色板、文本框、下拉框左右边缘互相重合，滚动条仍贴右边框 5px、离内容 5px。
const PAD_L: i8 = 12;
const PAD_R: i8 = 5;
const BAR_W: f32 = 10.0;
const BAR_GAP: f32 = 5.0;
/// 控件列宽（与色板一行同宽）
const FIELD_W: f32 = crate::palette::pal_w();
/// 内容区宽度 = 标签列 + 间距 + 控件列 + 右侧 8px 余量
/// （滚动条会往内容区里压一点，留出余量色板最右一格才不会被盖住）
const BODY_W: f32 = theme::LABEL_W + 8.0 + FIELD_W + 8.0;
pub const DLG_W: f32 = BODY_W + PAD_L as f32 + PAD_R as f32 + BAR_W + BAR_GAP;

/// 内容区宽度（宽度参数保留，实际由色块尺寸决定）
fn body_w(_w: f32) -> f32 {
    BODY_W
}

/// 弹窗的中央面板：统一左右内边距（右侧只留 5px 给滚动条），底色跟主题走
fn dlg_frame(dark: bool) -> egui::Frame {
    egui::Frame::default()
        .fill(theme::pal(dark).canvas)
        .inner_margin(egui::Margin {
            left: PAD_L,
            right: PAD_R,
            top: 8,
            bottom: 8,
        })
}

/// 统一滚动条口径：贴右边框 5px、不自带内外边距、始终可见（不浮动）、宽度按 BAR_W
fn dlg_scroll_style(ui: &mut Ui) {
    let s = &mut ui.spacing_mut().scroll;
    s.bar_width = BAR_W;
    s.bar_inner_margin = 0.0;
    s.bar_outer_margin = 0.0;
    // 浮动条只在滚动时才冒出来，会把位置算得忽左忽右；固定条才能保证"永远离边框 5px"
    s.floating = false;
}

/// 弹窗的滚动内容区（三个窗口共用）：手柄颜色加深、内容宽度按 body_w 收口，
/// 这样滚动条永远在"离内容 5px、离右边框 5px"的那条窄通道里。
fn dlg_body(ui: &mut Ui, dark: bool, w: f32, body_h: f32, body: impl FnOnce(&mut Ui)) {
    let p = theme::pal(dark);
    let mut s = ui.style().as_ref().clone();
    // 手柄：浅色主题给中灰、深色主题给浅灰，比输入框底色明显，滚起来才看得见在哪
    s.visuals.widgets.inactive.bg_fill = if dark {
        Color32::from_rgb(0x6B, 0x6B, 0x72)
    } else {
        Color32::from_rgb(0xC2, 0xC2, 0xBA)
    };
    s.visuals.widgets.hovered.bg_fill = p.text2;
    s.visuals.widgets.active.bg_fill = p.accent;
    ui.scope(|ui| {
        ui.set_style(s);
        egui::ScrollArea::vertical()
            .max_height(body_h)
            .show(ui, |ui| {
                // 内容区恢复成正常配色（上面那套只给滚动条手柄用）
                *ui.visuals_mut() = theme::visuals(dark);
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 9.0);
                ui.set_width(body_w(w));
                body(ui);
            });
    });
}

pub enum DlgResult {
    None,
    Save,
    Cancel,
}

/// 设置窗关窗方式：保存并应用 / 直接关闭（放弃本次修改）
pub enum SettingsOut {
    None,
    Save,
    Close,
}

// ---------------- 通用控件 ----------------

/// 字段标签：固定列宽、统一字号，保证右侧控件全部左边缘对齐
pub fn flabel(ui: &mut Ui, text: &str) {
    let p = theme::pal_of(ui);
    ui.add_sized(
        [FLABEL, CTRL_H],
        egui::Label::new(RichText::new(text).size(TEXT).color(p.text2)),
    );
}

/// 一个字段行能留给控件的宽度：以控件列宽为准（弹窗宽度已按色块算死），
/// 不跟随被撑宽的内容区，免得某一行把后面的行越推越宽
fn rest_w(ui: &Ui) -> f32 {
    let _ = ui;
    (FIELD_W - 2.0).max(90.0)
}

/// 统一的步进控件：标签 + 减号 + 可编辑数字框 + 加号 + 单位。返回是否有改动。
pub fn stepper(
    ui: &mut Ui,
    label: &str,
    v: &mut f32,
    min: f32,
    max: f32,
    step: f32,
    unit: &str,
) -> bool {
    stepper_r(ui, label, v, min, max, step, unit, 0.0)
}

/// 同上，但给行尾预留 reserve 宽度（右边还要放预览块之类的东西）
pub fn stepper_r(
    ui: &mut Ui,
    label: &str,
    v: &mut f32,
    min: f32,
    max: f32,
    step: f32,
    unit: &str,
    reserve: f32,
) -> bool {
    let mut changed = false;
    let p = theme::pal_of(ui);
    let bsz = egui::vec2(32.0, CTRL_H);
    let unit_w = if unit.is_empty() { 0.0 } else { 30.0 };
    ui.horizontal(|ui| {
        flabel(ui, label);
        // 数字框吃掉控件列剩下来的宽度：弹窗变窄后也不会把"+/单位"挤出边界
        let num_w = (rest_w(ui) - bsz.x * 2.0 - unit_w - 24.0 - reserve).max(60.0);
        let minus = egui::Button::new(RichText::new("−").size(TEXT + 3.0)).min_size(bsz);
        if ui.add(minus).clicked() {
            *v = (*v - step).clamp(min, max);
            changed = true;
        }
        let dv = egui::DragValue::new(v)
            .range(min..=max)
            .speed(0.0)
            .max_decimals(0);
        let r = ui.add_sized([num_w, CTRL_H], dv);
        if r.changed() {
            changed = true;
        }
        let plus = egui::Button::new(RichText::new("+").size(TEXT + 3.0)).min_size(bsz);
        if ui.add(plus).clicked() {
            *v = (*v + step).clamp(min, max);
            changed = true;
        }
        if !unit.is_empty() {
            ui.add_sized(
                [unit_w, CTRL_H],
                egui::Label::new(RichText::new(unit).size(SMALL).color(p.muted)),
            );
        }
    });
    changed
}

/// u32 版本（列 / 行这类整数）
pub fn stepper_u32(
    ui: &mut Ui,
    label: &str,
    v: &mut u32,
    min: u32,
    max: u32,
    step: u32,
    unit: &str,
) -> bool {
    let mut f = *v as f32;
    let changed = stepper(ui, label, &mut f, min as f32, max as f32, step as f32, unit);
    if changed {
        *v = (f.round() as u32).clamp(min, max);
    }
    changed
}

/// u8 版本（各种不透明度 / 遮罩浓度）
pub fn stepper_u8(
    ui: &mut Ui,
    label: &str,
    v: &mut u8,
    min: u8,
    max: u8,
    step: u8,
    unit: &str,
) -> bool {
    let mut f = *v as f32;
    let changed = stepper(ui, label, &mut f, min as f32, max as f32, step as f32, unit);
    if changed {
        *v = (f.round() as u8).clamp(min, max);
    }
    changed
}

/// 调试期把对话框里的关键动作写进 exe 同目录的 dialog.log（release 里没有，不影响用户）
fn dlog(msg: &str) {
    #[cfg(debug_assertions)]
    {
        use std::io::Write;
        let p = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("dialog.log")))
            .unwrap_or_else(|| std::path::PathBuf::from("dialog.log"));
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
        {
            let _ = writeln!(f, "{} {}", platform::local_stamp(), msg);
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = msg;
}

/// 取选区文字（按字符下标，egui 的光标是字符索引不是字节）
fn sel_text(text: &str, a: usize, b: usize) -> String {
    text.chars().skip(a).take(b.saturating_sub(a)).collect()
}

/// 删掉 [a, b) 这段字符
fn cut_chars(text: &mut String, a: usize, b: usize) {
    let keep: String = text
        .chars()
        .enumerate()
        .filter(|(i, _)| *i < a || *i >= b)
        .map(|(_, c)| c)
        .collect();
    *text = keep;
}

/// 单行文本框 + 右键菜单（剪切 / 复制 / 粘贴 / 全选）。
/// egui 0.38 的 TextEdit 只认 Ctrl+X/C/V，没有鼠标右键菜单，这里自己补一个：
/// 右键那帧把 TextEditState 取出来，菜单项直接改文本和光标区间，再把 state 存回去。
pub fn text_input(
    ui: &mut Ui,
    id_salt: &str,
    text: &mut String,
    width: f32,
    hint: &str,
    char_limit: usize,
) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    let ctx = ui.ctx().clone();

    // 菜单点是"上一帧"记下的动作，这里落到真正的那一个文本框上（每个文本框每帧都会走到）
    let mut st = egui::text_edit::TextEditState::load(&ctx, id).unwrap_or_default();
    if let Some(p) = pending_action(&ctx) {
        if p.key == id_salt {
            let sel = p.sel;
            let has_sel = sel.map(|(a, b)| b > a).unwrap_or(false);
            match p.kind {
                CtxKind::Cut if has_sel => {
                    if let Some((a, b)) = sel {
                        let s = sel_text(text, a, b);
                        let r = copy_to_clip(&s);
                        cut_chars(text, a, b);
                        set_cursor(&mut st, a);
                        st.clone().store(&ctx, id);
                        dlog(&format!("cut {a}..{b} clip_ok={} now={text}", r.is_ok()));
                    }
                }
                CtxKind::Copy if has_sel => {
                    if let Some((a, b)) = sel {
                        let r = copy_to_clip(&sel_text(text, a, b));
                        dlog(&format!("copy {a}..{b} clip_ok={}", r.is_ok()));
                    }
                }
                CtxKind::Paste => {
                    if let Some(s) = paste_from_clip() {
                        let (a, b) = sel.unwrap_or_else(|| {
                            let end = text.chars().count();
                            (end, end)
                        });
                        cut_chars(text, a, b);
                        let head: String = text.chars().take(a).collect();
                        let tail: String = text.chars().skip(a).collect();
                        *text = format!("{head}{s}{tail}");
                        let at = a + s.chars().count();
                        set_cursor(&mut st, at);
                        st.clone().store(&ctx, id);
                        dlog(&format!("paste at {a} clip={s:?} now={text}"));
                    }
                }
                CtxKind::SelectAll => {
                    st.cursor
                        .set_char_range(Some(egui::text::CCursorRange::select_all_str(text)));
                    st.clone().store(&ctx, id);
                    ctx.memory_mut(|m| m.request_focus(id));
                    dlog(&format!(
                        "select_all {id_salt} len={}",
                        text.chars().count()
                    ));
                }
                _ => {}
            }
            clear_pending(&ctx);
        }
    }

    let mut te = egui::TextEdit::singleline(text)
        .id(id)
        .desired_width(width)
        // 内边距把单行输入框撑到统一高度（CTRL_H），字号跟正文一致
        .margin(egui::Margin::symmetric(10, 8))
        .font(egui::FontId::proportional(TEXT))
        .hint_text(hint);
    if char_limit > 0 {
        te = te.char_limit(char_limit);
    }
    let out = te.show(ui);
    let resp = out.response.response.clone();

    // 右键：记下位置和当时的选区，菜单由 ctx_menu_overlay 在对话框内容层最上面画
    // （egui 0.38 的 Response::context_menu 在子视口里点不动，实测按下去就被判成点在外面）
    let mem_key = egui::Id::new(("md_sel", id_salt));
    let mut sel_now = out.state.cursor.char_range().map(|r| {
        let [a, b] = r.sorted_cursors();
        (a.index.0, b.index.0)
    });
    // 有选区就记下来：右键会把选区收成光标，菜单里的剪切/复制要按右键之前那段选
    if let Some((a, b)) = sel_now {
        if b > a {
            ctx.data_mut(|d| d.insert_temp(mem_key, (a, b)));
        }
    }
    if resp.secondary_clicked() {
        if !sel_now.map(|(a, b)| b > a).unwrap_or(false) {
            if let Some((a, b)) = ctx.data(|d| d.get_temp::<(usize, usize)>(mem_key)) {
                if b > a {
                    let mut st = egui::text_edit::TextEditState::load(&ctx, id).unwrap_or_default();
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(a),
                        egui::text::CCursor::new(b),
                    )));
                    st.store(&ctx, id);
                    sel_now = Some((a, b));
                }
            }
        }
        let pos = resp
            .interact_pointer_pos()
            .unwrap_or_else(|| resp.rect.center());
        dlog(&format!("open ctx {id_salt} sel={sel_now:?} pos={pos:?}"));
        ctx.data_mut(|d| {
            d.insert_temp(
                ctx_menu_id(),
                CtxMenu {
                    key: id_salt.to_string(),
                    pos,
                    sel: sel_now,
                },
            )
        });
    }

    resp
}

#[derive(Clone, Copy, PartialEq)]
enum CtxKind {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

#[derive(Clone)]
struct CtxMenu {
    key: String,
    pos: egui::Pos2,
    sel: Option<(usize, usize)>,
}

#[derive(Clone)]
struct PendingAction {
    key: String,
    kind: CtxKind,
    sel: Option<(usize, usize)>,
}

fn ctx_menu_id() -> egui::Id {
    egui::Id::new("md_text_ctxmenu")
}

fn pending_id() -> egui::Id {
    egui::Id::new("md_text_ctxpending")
}

fn pending_action(ctx: &Context) -> Option<PendingAction> {
    ctx.data(|d| d.get_temp(pending_id()))
}

fn clear_pending(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<PendingAction>(pending_id()));
}

/// 在对话框内容末尾调用：把右键菜菜单画在内容层最上面（和主面板的右键菜单同一套做法，
/// 实测在子视口里能正常点到；单独开 Area 的话点击会落到下面那层去）。
pub fn ctx_menu_overlay(ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let Some(m) = ctx.data(|d| d.get_temp::<CtxMenu>(ctx_menu_id())) else {
        return;
    };
    let has_sel = m.sel.map(|(a, b)| b > a).unwrap_or(false);
    let items = [
        ("剪切", has_sel, CtxKind::Cut),
        ("复制", has_sel, CtxKind::Copy),
        ("粘贴", true, CtxKind::Paste),
        ("全选", true, CtxKind::SelectAll),
    ];
    let row_h = 24.0;
    let w = 100.0;
    let h = row_h * items.len() as f32 + 8.0;
    let max = ui.max_rect();
    let x = m.pos.x.min(max.max.x - w - 4.0).max(max.min.x + 2.0);
    let y = m.pos.y.min(max.max.y - h - 4.0).max(max.min.y + 2.0);
    let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));

    let p = ui.painter();
    p.rect_filled(rect, 6.0, Color32::from_rgb(38, 42, 50));
    p.rect_stroke(
        rect,
        6.0,
        egui::Stroke::new(1.0, Color32::from_white_alpha(45)),
        egui::StrokeKind::Inside,
    );

    let ptr = ctx.input(|i| i.pointer.interact_pos());
    let mut close = false;
    for (i, (name, en, kind)) in items.iter().enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(rect.min.x + 4.0, rect.min.y + 4.0 + i as f32 * row_h),
            Vec2::new(w - 8.0, row_h),
        );
        let resp = ui.interact(r, ui.id().with(("md_ctxitem", name)), Sense::click());
        if resp.hovered() && *en {
            ui.painter()
                .rect_filled(r, 4.0, Color32::from_rgb(58, 116, 198));
        }
        let col = if *en {
            Color32::from_gray(232)
        } else {
            Color32::from_gray(120)
        };
        ui.painter().text(
            Pos2::new(r.min.x + 8.0, r.center().y),
            Align2::LEFT_CENTER,
            *name,
            egui::FontId::proportional(13.0),
            col,
        );
        if resp.clicked() && *en {
            ctx.data_mut(|d| {
                d.insert_temp(
                    pending_id(),
                    PendingAction {
                        key: m.key.clone(),
                        kind: *kind,
                        sel: m.sel,
                    },
                )
            });
            close = true;
        }
    }

    let inside = ptr.map(|p2| rect.contains(p2)).unwrap_or(false);
    if close
        || (ctx.input(|i| i.pointer.primary_clicked()) && !inside)
        || ctx.input(|i| i.key_pressed(egui::Key::Escape))
    {
        ctx.data_mut(|d| d.remove::<CtxMenu>(ctx_menu_id()));
    }
}

fn set_cursor(st: &mut egui::text_edit::TextEditState, at: usize) {
    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
        egui::text::CCursor::new(at),
        egui::text::CCursor::new(at),
    )));
}

fn copy_to_clip(s: &str) -> Result<(), arboard::Error> {
    arboard::Clipboard::new()?.set_text(s.to_string())
}

fn paste_from_clip() -> Option<String> {
    arboard::Clipboard::new()
        .ok()?
        .get_text()
        .ok()
        .filter(|s| !s.is_empty())
}

/// 主操作按钮（强调色实底）。宽度、高度全软件统一，不看文字长短。
pub fn btn_primary(ui: &mut Ui, text: &str) -> bool {
    let p = theme::pal_of(ui);
    let b = theme::button_primary(RichText::new(text).size(TEXT).strong(), p);
    ui.add(b).clicked()
}

/// 次操作按钮（浅强调底）。与主按钮等宽等高。
pub fn btn_plain(ui: &mut Ui, text: &str) -> bool {
    let p = theme::pal_of(ui);
    let b = theme::button_plain(RichText::new(text).size(TEXT), p);
    ui.add(b).clicked()
}

fn section(ui: &mut Ui, title: &str) {
    let p = theme::pal_of(ui);
    ui.add_space(2.0);
    let col = if p.dark { p.accent } else { p.accent_dark };
    ui.label(RichText::new(title).size(TEXT + 1.0).strong().color(col));
}

fn sub_label(ui: &mut Ui, text: &str) {
    let p = theme::pal_of(ui);
    ui.label(RichText::new(text).size(SMALL + 1.0).color(p.text2));
}

/// 提示文字（小一号、弱色）
fn hint(ui: &mut Ui, text: &str) {
    let p = theme::pal_of(ui);
    ui.label(RichText::new(text).size(SMALL).color(p.muted));
}

/// 弹窗底部的按钮行：统一等宽，居中偏左摆放
fn buttons_row(ui: &mut Ui) -> (bool, bool) {
    let mut save = false;
    let mut cancel = false;
    // 两个按钮同宽，整行居中，视觉上不偏到一边
    let total = BTN_W * 2.0 + 10.0;
    let pad = ((ui.available_width() - total) * 0.5).max(0.0);
    ui.horizontal(|ui| {
        ui.add_space(pad);
        if btn_primary(ui, "保存") {
            save = true;
        }
        ui.add_space(10.0);
        if btn_plain(ui, "取消") {
            cancel = true;
        }
    });
    (save, cancel)
}

// ---------------- 磁块编辑 ----------------

pub struct TileDraft {
    pub idx: usize,
    /// true = 这是一块还没落地的新磁块（取消时要从分组里删掉）
    pub is_new: bool,
    /// 打开弹窗时所在的分组下标（取消要还原到这里）
    pub origin: usize,
    /// 分类下拉选中的分组下标（和 origin 不同就是"改归属"，保存时才动配置）
    pub group: usize,
    /// 原始磁块，保存时以它为底，避免丢掉未在界面上出现的字段
    pub base: Tile,
    pub label: String,
    pub bg: [u8; 4],
    pub fg: [u8; 4],
    pub remark: String,
    pub show_remark: bool,
    pub kind: usize,
    pub path: String,
    pub args: String,
    pub url: String,
    pub cmd: String,
    pub focus: bool,
}

impl TileDraft {
    pub fn new(idx: usize, t: &Tile, is_new: bool, group: usize) -> Self {
        let (kind, path, args, url, cmd) = match &t.action {
            Action::Program { path, args } => {
                (0, path.clone(), args.clone(), String::new(), String::new())
            }
            Action::Url { url } => (1, String::new(), String::new(), url.clone(), String::new()),
            Action::Command { cmd } => {
                (2, String::new(), String::new(), String::new(), cmd.clone())
            }
            Action::Folder { path } => {
                (3, path.clone(), String::new(), String::new(), String::new())
            }
        };
        TileDraft {
            idx,
            is_new,
            origin: group,
            group,
            base: t.clone(),
            label: t.label.clone(),
            bg: t.bg,
            fg: t.fg,
            remark: t.remark.clone(),
            show_remark: t.show_remark,
            kind,
            path,
            args,
            url,
            cmd,
            focus: true,
        }
    }

    pub fn apply(&self) -> Tile {
        let mut t = self.base.clone();
        t.label = self.label.chars().take(TILE_NAME_MAX).collect();
        t.bg = self.bg;
        t.fg = self.fg;
        t.remark = self.remark.clone();
        t.show_remark = self.show_remark;
        t.color = None;
        t.action = match self.kind {
            0 => Action::Program {
                path: self.path.clone(),
                args: self.args.clone(),
            },
            1 => Action::Url {
                url: self.url.clone(),
            },
            2 => Action::Command {
                cmd: self.cmd.clone(),
            },
            _ => Action::Folder {
                path: self.path.clone(),
            },
        };
        t
    }
}

/// 磁块设置窗口；返回 Save 时由调用方保留改动，Cancel 时回滚。
/// `groups` 是所有分组的名字，用来在「分类」下拉里改磁块归属。
pub fn tile_dialog(ctx: &Context, d: &mut TileDraft, groups: &[String]) -> DlgResult {
    let mut res = DlgResult::None;
    // 色板 4 行 × 撑满宽，窗口高度跟着加
    let (w, h) = (DLG_W, 600.0);
    let pos = centered(ctx, w, h);
    ctx.show_viewport_immediate(
        crate::editor_viewport_id(),
        egui::ViewportBuilder::default()
            .with_title("磁块设置")
            .with_inner_size([w, h])
            .with_resizable(false)
            .with_minimize_button(false)
            .with_maximize_button(false)
            .with_always_on_top()
            .with_position(pos),
        |ui, _class| {
            if ui.input(|i| i.viewport().close_requested()) {
                res = DlgResult::Cancel;
            }
            let dark = ui.visuals().dark_mode;
            egui::CentralPanel::default()
                .frame(dlg_frame(dark))
                .show(ui, |ui| {
                    *ui.visuals_mut() = theme::visuals(dark);
                    dlg_scroll_style(ui);
                    // 按钮固定在底部，内容区自己滚动：不滚动也能看到「保存/取消」
                    let body_h = (ui.available_height() - BTN_H - 16.0).max(160.0);
                    dlg_body(ui, dark, w, body_h, |ui| {
                        // ---- 分类（所属分组）----
                        ui.horizontal(|ui| {
                            flabel(ui, "分类");
                            let fw = rest_w(ui);
                            let cur = groups
                                .get(d.group)
                                .cloned()
                                .unwrap_or_else(|| "常用".to_string());
                            egui::ComboBox::from_id_salt("md_group")
                                .selected_text(cur)
                                .width(fw)
                                .show_ui(ui, |ui| {
                                    for (i, n) in groups.iter().enumerate() {
                                        ui.selectable_value(&mut d.group, i, n);
                                    }
                                });
                        });

                        // ---- 名称 ----
                        ui.horizontal(|ui| {
                            flabel(ui, "名称");
                            let cw = 46.0;
                            let fw = (rest_w(ui) - cw).max(120.0);
                            let r = text_input(
                                ui,
                                "tile_label",
                                &mut d.label,
                                fw,
                                "最多 8 个字，留空自动截取",
                                TILE_NAME_MAX,
                            );
                            if d.focus {
                                r.request_focus();
                                d.focus = false;
                            }
                            let n = d.label.chars().count();
                            let p = theme::pal_of(ui);
                            ui.label(
                                RichText::new(format!("{n}/{TILE_NAME_MAX}"))
                                    .size(SMALL)
                                    .color(p.muted),
                            );
                        });

                        // ---- 类型（含该类型的全部字段）----
                        ui.horizontal(|ui| {
                            flabel(ui, "类型");
                            let fw = rest_w(ui);
                            egui::ComboBox::from_id_salt("md_kind")
                                .selected_text(["程序", "网站", "命令", "目录"][d.kind.min(3)])
                                .width(fw)
                                .show_ui(ui, |ui| {
                                    for (i, n) in
                                        ["程序", "网站", "命令", "目录"].iter().enumerate()
                                    {
                                        ui.selectable_value(&mut d.kind, i, *n);
                                    }
                                });
                        });
                        match d.kind {
                            0 => {
                                ui.horizontal(|ui| {
                                    flabel(ui, "程序");
                                    let fw = (rest_w(ui) - 66.0).max(120.0);
                                    text_input(
                                        ui,
                                        "tile_path",
                                        &mut d.path,
                                        fw,
                                        "C:\\Windows\\notepad.exe 或 .lnk",
                                        0,
                                    );
                                    if ui
                                        .add_sized(
                                            [58.0, CTRL_H],
                                            egui::Button::new(RichText::new("浏览").size(TEXT)),
                                        )
                                        .clicked()
                                    {
                                        if let Some(p) = platform::open_file_dialog(
                                            "选择要启动的程序",
                                            "程序\0*.exe;*.lnk;*.bat;*.cmd\0所有文件\0*.*\0\0",
                                        ) {
                                            d.path = p;
                                        }
                                    }
                                });
                                ui.horizontal(|ui| {
                                    flabel(ui, "参数");
                                    let fw = rest_w(ui);
                                    text_input(ui, "tile_args", &mut d.args, fw, "可留空", 0);
                                });
                            }
                            1 => {
                                ui.horizontal(|ui| {
                                    flabel(ui, "网址");
                                    let fw = rest_w(ui);
                                    text_input(ui, "tile_url", &mut d.url, fw, "https://", 0);
                                });
                            }
                            2 => {
                                ui.horizontal(|ui| {
                                    flabel(ui, "命令");
                                    let fw = rest_w(ui);
                                    text_input(
                                        ui,
                                        "tile_cmd",
                                        &mut d.cmd,
                                        fw,
                                        "如 shutdown /s /t 0",
                                        0,
                                    );
                                });
                            }
                            _ => {
                                ui.horizontal(|ui| {
                                    flabel(ui, "目录");
                                    let fw = (rest_w(ui) - 66.0).max(120.0);
                                    text_input(ui, "tile_dir", &mut d.path, fw, "D:\\", 0);
                                    if ui
                                        .add_sized(
                                            [58.0, CTRL_H],
                                            egui::Button::new(RichText::new("浏览").size(TEXT)),
                                        )
                                        .clicked()
                                    {
                                        if let Some(p) = platform::open_file_dialog(
                                            "选择目录下的任意文件以确定目录",
                                            "所有文件\0*.*\0\0",
                                        ) {
                                            let mut pb = std::path::PathBuf::from(p);
                                            pb.pop();
                                            d.path = pb.to_string_lossy().to_string();
                                        }
                                    }
                                });
                            }
                        }

                        // ---- 颜色 ----
                        sub_label(ui, "磁块颜色");
                        palette::color_rgba(ui, "tile_bg", &mut d.bg);
                        sub_label(ui, "文字颜色");
                        // 文字颜色单独一套色板：纯白在第一格，其余色整体后移
                        palette::color_rgba_with(ui, "tile_fg", &mut d.fg, &palette::TEXT_PRESETS);
                        hint(ui, "字号、字体、粗体统一在「设置 → 字体」里调整");

                        // ---- 备注 ----
                        ui.horizontal(|ui| {
                            flabel(ui, "备注");
                            let mut show = d.show_remark;
                            if ui
                                .checkbox(&mut show, RichText::new("显示").size(TEXT))
                                .changed()
                            {
                                d.show_remark = show;
                            }
                            let fw = rest_w(ui);
                            text_input(
                                ui,
                                "tile_remark",
                                &mut d.remark,
                                fw,
                                "鼠标悬停磁块时显示",
                                40,
                            );
                        });

                        ui.add_space(8.0);
                        hint(ui, "改动会实时反映到主界面；点「保存」保留，点「取消」撤销");
                    });
                    ui.add_space(6.0);
                    let (s, c) = buttons_row(ui);
                    if s {
                        res = DlgResult::Save;
                    }
                    if c {
                        res = DlgResult::Cancel;
                    }
                });
            ctx_menu_overlay(ui);
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                res = DlgResult::Cancel;
            }
        },
    );
    res
}

// ---------------- 分组编辑 ----------------

pub struct GroupDraft {
    pub idx: usize,
    pub base: Group,
    pub name: String,
    pub fg: [u8; 4],
    pub tag_bg: [u8; 4],
    pub focus: bool,
}

impl GroupDraft {
    pub fn new(idx: usize, g: &Group) -> Self {
        GroupDraft {
            idx,
            base: g.clone(),
            name: g.name.clone(),
            fg: g.fg,
            tag_bg: g.tag_bg,
            focus: true,
        }
    }

    pub fn apply(&self) -> Group {
        let mut g = self.base.clone();
        g.name = fit_group_name(&self.name);
        if g.name.trim().is_empty() {
            g.name = "常用".into();
        }
        g.fg = self.fg;
        g.tag_bg = self.tag_bg;
        g
    }
}

pub fn group_dialog(ctx: &Context, d: &mut GroupDraft) -> DlgResult {
    let mut res = DlgResult::None;
    // 两个色板都撑满宽、4 行，窗口加高
    let (w, h) = (DLG_W, 500.0);
    let pos = centered(ctx, w, h);
    ctx.show_viewport_immediate(
        crate::rename_viewport_id(),
        egui::ViewportBuilder::default()
            .with_title("编辑分组")
            .with_inner_size([w, h])
            .with_resizable(false)
            .with_minimize_button(false)
            .with_maximize_button(false)
            .with_always_on_top()
            .with_position(pos),
        |ui, _class| {
            if ui.input(|i| i.viewport().close_requested()) {
                res = DlgResult::Cancel;
            }
            let dark = ui.visuals().dark_mode;
            egui::CentralPanel::default()
                .frame(dlg_frame(dark))
                .show(ui, |ui| {
                    *ui.visuals_mut() = theme::visuals(dark);
                    dlg_scroll_style(ui);
                    // 按钮固定底部，内容区滚动
                    let body_h = (ui.available_height() - BTN_H - 16.0).max(160.0);
                    dlg_body(ui, dark, w, body_h, |ui| {
                        ui.horizontal(|ui| {
                            flabel(ui, "名称");
                            let fw = (rest_w(ui) - 46.0).max(120.0);
                            let r = text_input(
                                ui,
                                "group_name",
                                &mut d.name,
                                fw,
                                "最多 4 个字或 8 个字母",
                                GROUP_NAME_MAX,
                            );
                            if d.focus {
                                r.request_focus();
                                d.focus = false;
                            }
                            // 0.9.27：字符上限放宽到 8 个（纯字母能填满 8 个），
                            // 汉字仍按「2 单位」裁，最多 4 个字
                            if r.changed() {
                                d.name = fit_group_name(&d.name);
                            }
                            let n = group_name_units(&d.name);
                            let p = theme::pal_of(ui);
                            ui.label(
                                RichText::new(format!("{n}/{GROUP_UNITS_MAX}"))
                                    .size(SMALL)
                                    .color(p.muted),
                            );
                        });

                        ui.add_space(4.0);
                        sub_label(ui, "标签颜色（底色）");
                        palette::color_rgba(ui, "group_tagbg", &mut d.tag_bg);

                        ui.add_space(4.0);
                        sub_label(ui, "文字颜色");
                        palette::color_rgba(ui, "group_fg", &mut d.fg);

                        ui.add_space(4.0);
                        hint(ui, "字号与字体在「设置 → 分组标签」里统一调整");
                    });
                    ui.add_space(6.0);
                    let (s, c) = buttons_row(ui);
                    if s {
                        res = DlgResult::Save;
                    }
                    if c {
                        res = DlgResult::Cancel;
                    }
                });
            ctx_menu_overlay(ui);
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                res = DlgResult::Cancel;
            }
        },
    );
    res
}

// ---------------- 全局设置 ----------------

fn centered(ctx: &Context, w: f32, h: f32) -> [f32; 2] {
    let (ax, ay, bx, by) = platform::work_area(0, 0);
    let ppp = ctx.pixels_per_point();
    [
        ((ax + bx) as f32 * 0.5 - w * 0.5) / ppp,
        ((ay + by) as f32 * 0.5 - h * 0.5) / ppp,
    ]
}

/// 单栏纵向设置窗。改动全程实时写进 cfg（主界面即时联动），
/// 点「保存并应用」保留，点「关闭」由调用方回滚到打开时的快照。
pub fn settings(ctx: &Context, cfg: &mut Config, tx: &Sender<TrayCmd>) -> SettingsOut {
    let (w, h) = (DLG_W, 720.0);
    let pos = centered(ctx, w, h);
    let mut out = SettingsOut::None;
    ctx.show_viewport_immediate(
        crate::settings_viewport_id(),
        egui::ViewportBuilder::default()
            .with_title("MiniDesktop 设置")
            .with_inner_size([w, h])
            .with_position(pos)
            .with_resizable(true)
            .with_minimize_button(false)
            .with_maximize_button(false)
            .with_always_on_top(),
        |ui, _class| {
            if ui.input(|i| i.viewport().close_requested()) {
                out = SettingsOut::Close;
            }
            let dark = ui.visuals().dark_mode;
            egui::CentralPanel::default()
                .frame(dlg_frame(dark))
                .show(ui, |ui| {
                    *ui.visuals_mut() = theme::visuals(dark);
                    dlg_scroll_style(ui);
                    // 底部按钮条固定，内容区自己滚动
                    let body_h = (ui.available_height() - BTN_H - 16.0).max(180.0);
                    dlg_body(ui, dark, w, body_h, |ui| {
                        // ---- 外观 ----
                        section(ui, "外观");
                        ui.horizontal(|ui| {
                            flabel(ui, "主题");
                            ui.selectable_value(&mut cfg.theme, AppTheme::Dark, "深色");
                            ui.selectable_value(&mut cfg.theme, AppTheme::Light, "浅色");
                        });
                        hint(ui, "也可以点主界面右上角、齿轮左边那个按钮一键切换");

                        // ---- 布局 ----
                        section(ui, "布局");
                        ui.horizontal(|ui| {
                            flabel(ui, "方向");
                            ui.selectable_value(&mut cfg.layout, Layout::Vertical, "竖版");
                            ui.selectable_value(&mut cfg.layout, Layout::Horizontal, "横版");
                        });
                        let mut cols = cfg.cols as u32;
                        if stepper_u32(ui, "列数", &mut cols, 1, 12, 1, "列") {
                            cfg.cols = cols as usize;
                        }
                        let mut rows = cfg.rows as u32;
                        if stepper_u32(ui, "行数", &mut rows, 1, 30, 1, "行") {
                            cfg.rows = rows as usize;
                        }

                        // ---- 磁块 ----
                        section(ui, "磁块");
                        sub_label(ui, "磁块尺寸");
                        let near = |a: f32, b: f32| (a - b).abs() < 0.6;
                        let is_big =
                            !cfg.tile_custom && near(cfg.tile_w, 120.0) && near(cfg.tile_h, 120.0);
                        let is_small =
                            !cfg.tile_custom && near(cfg.tile_w, 80.0) && near(cfg.tile_h, 80.0);
                        let is_card =
                            !cfg.tile_custom && near(cfg.tile_w, 120.0) && near(cfg.tile_h, 60.0);
                        ui.horizontal(|ui| {
                            if ui.selectable_label(is_big, "大 120×120").clicked() {
                                cfg.tile_w = 120.0;
                                cfg.tile_h = 120.0;
                                cfg.tile_custom = false;
                            }
                            if ui.selectable_label(is_small, "小 80×80").clicked() {
                                cfg.tile_w = 80.0;
                                cfg.tile_h = 80.0;
                                cfg.tile_custom = false;
                            }
                            if ui.selectable_label(is_card, "卡片 120×60").clicked() {
                                cfg.tile_w = 120.0;
                                cfg.tile_h = 60.0;
                                cfg.tile_custom = false;
                            }
                            if ui.selectable_label(cfg.tile_custom, "自定义").clicked() {
                                cfg.tile_custom = true;
                            }
                        });
                        if cfg.tile_custom {
                            stepper(ui, "磁块宽", &mut cfg.tile_w, 48.0, 220.0, 2.0, "px");
                            stepper(ui, "磁块高", &mut cfg.tile_h, 36.0, 220.0, 2.0, "px");
                        }
                        ui.horizontal(|ui| {
                            // 圆角：步进 + 实时预览块（窄窗里预览块缩到 44×32，宽度从步进行预留）
                            let _ = stepper_r(
                                ui,
                                "圆角",
                                &mut cfg.tile_radius,
                                0.0,
                                60.0,
                                1.0,
                                "px",
                                52.0,
                            );
                            let (pr, _) = ui
                                .allocate_exact_size(egui::vec2(44.0, 32.0), egui::Sense::hover());
                            let rad = cfg
                                .tile_radius
                                .clamp(0.0, pr.height().min(pr.width()) * 0.5);
                            ui.painter()
                                .rect_filled(pr, rad, Color32::from_rgb(70, 120, 200));
                            ui.painter().rect_stroke(
                                pr,
                                rad,
                                egui::Stroke::new(1.0, Color32::from_white_alpha(90)),
                                egui::StrokeKind::Inside,
                            );
                        });
                        stepper_u8(ui, "整块不透明度", &mut cfg.tile_alpha, 30, 255, 5, "");
                        stepper(ui, "磁块间距", &mut cfg.tile_gap, 0.0, 40.0, 1.0, "px");
                        stepper(ui, "左右边距", &mut cfg.panel_pad, 0.0, 40.0, 1.0, "px");
                        ui.label(
                            RichText::new(
                                "左边距从分组标签条算起，右边距到最右一列磁块，两边一起变",
                            )
                            .size(SMALL)
                            .color(theme::pal_of(ui).muted),
                        );
                        sub_label(ui, "磁块悬停动效");
                        ui.horizontal(|ui| {
                            use crate::config::HoverFx;
                            ui.selectable_value(&mut cfg.hover_fx, HoverFx::None, "无");
                            ui.selectable_value(&mut cfg.hover_fx, HoverFx::Light, "轻量");
                            ui.selectable_value(&mut cfg.hover_fx, HoverFx::Deep, "立体加深");
                        });
                        ui.label(
                            RichText::new(
                                "轻量＝上浮+微放大+投影；立体加深＝再加侧壁、描边发光、影子视差",
                            )
                            .size(SMALL)
                            .color(theme::pal_of(ui).muted),
                        );

                        // ---- 壁纸 ----
                        section(ui, "壁纸");
                        ui.horizontal(|ui| {
                            ui.selectable_value(
                                &mut cfg.bg_mode,
                                crate::config::BgMode::Color,
                                "纯色",
                            );
                            ui.selectable_value(
                                &mut cfg.bg_mode,
                                crate::config::BgMode::Image,
                                "图片",
                            );
                        });
                        if cfg.bg_mode == crate::config::BgMode::Color {
                            sub_label(ui, "背景色（墨绿 / 灰冷色系，第二行掺一排暖色）");
                            palette::color_rgb_with(
                                ui,
                                "bg_solid",
                                &mut cfg.bg_color,
                                &palette::BG_PRESETS,
                            );
                        } else {
                            ui.horizontal(|ui| {
                                if ui.button("更换壁纸").clicked() {
                                    if let Some(p) = platform::open_file_dialog(
                                        "选择壁纸图片",
                                        "图片\0*.png;*.jpg;*.jpeg;*.bmp;*.webp\0所有文件\0*.*\0\0",
                                    ) {
                                        cfg.bg_image = p;
                                    }
                                }
                                let short = if cfg.bg_image.is_empty() {
                                    "（未选择）".to_string()
                                } else {
                                    std::path::Path::new(&cfg.bg_image)
                                        .file_name()
                                        .map(|s| s.to_string_lossy().to_string())
                                        .unwrap_or_else(|| cfg.bg_image.clone())
                                };
                                ui.label(
                                    RichText::new(short)
                                        .size(SMALL)
                                        .color(theme::pal_of(ui).text2),
                                );
                            });
                            stepper_u8(ui, "遮罩浓度", &mut cfg.bg_mask, 0, 230, 5, "");
                            stepper(ui, "模糊度", &mut cfg.bg_blur, 0.0, 30.0, 1.0, "");
                        }
                        // 透明度：纯色和壁纸两种模式都生效，0 = 全透明、100 = 不透明
                        stepper_u8(ui, "背景透明度", &mut cfg.bg_transparency, 0, 100, 5, "%");
                        sub_label(ui, "0 = 全透明，100 = 不透明（默认 100）");

                        // ---- 字体 ----
                        section(ui, "字体（全部磁块统一）");
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut cfg.font_bold, "粗体");
                            ui.checkbox(&mut cfg.font_shadow, "字体阴影");
                        });
                        stepper(ui, "字号", &mut cfg.font_size, 8.0, 50.0, 1.0, "");
                        ui.horizontal(|ui| {
                            flabel(ui, "字体");
                            let fw = rest_w(ui);
                            egui::ComboBox::from_id_salt("md_gfont")
                                .selected_text(font_label(&cfg.font_family))
                                .width(fw)
                                .show_ui(ui, |ui| {
                                    for (k, l, _) in FONT_LIST.iter() {
                                        ui.selectable_value(
                                            &mut cfg.font_family,
                                            (*k).to_string(),
                                            *l,
                                        );
                                    }
                                });
                        });

                        // ---- 分组标签 ----
                        section(ui, "分组标签");
                        stepper(ui, "标签字号", &mut cfg.group_font_size, 8.0, 50.0, 1.0, "");
                        ui.horizontal(|ui| {
                            flabel(ui, "标签字体");
                            let fw = rest_w(ui);
                            egui::ComboBox::from_id_salt("md_groupfont")
                                .selected_text(font_label(&cfg.group_font_family))
                                .width(fw)
                                .show_ui(ui, |ui| {
                                    for (k, l, _) in FONT_LIST.iter() {
                                        ui.selectable_value(
                                            &mut cfg.group_font_family,
                                            (*k).to_string(),
                                            *l,
                                        );
                                    }
                                });
                        });

                        // ---- 快捷键 ----
                        section(ui, "快捷键");
                        ui.horizontal(|ui| {
                            flabel(ui, "显示/隐藏");
                            let fw = rest_w(ui);
                            text_input(
                                ui,
                                "hotkey_toggle",
                                &mut cfg.hotkey_toggle,
                                fw,
                                "如 Ctrl+Alt+M",
                                0,
                            );
                        });
                        ui.horizontal(|ui| {
                            flabel(ui, "截图");
                            let fw = rest_w(ui);
                            text_input(
                                ui,
                                "hotkey_shot",
                                &mut cfg.hotkey_shot,
                                fw,
                                "如 Ctrl+Alt+S",
                                0,
                            );
                        });
                        ui.checkbox(&mut cfg.edge_hide, "贴边后自动隐藏（留细条抓手）");
                        let warn = conflict_text(&cfg.hotkey_toggle, &cfg.hotkey_shot);
                        if !warn.is_empty() {
                            ui.colored_label(Color32::from_rgb(240, 180, 60), warn);
                        }

                        // ---- 其他 ----
                        section(ui, "其他");
                        let mut auto = cfg.autostart;
                        if ui.checkbox(&mut auto, "开机自动启动").changed() {
                            cfg.autostart = auto;
                            platform::set_autostart(auto);
                        }
                        ui.horizontal(|ui| {
                            flabel(ui, "截图目录");
                            let fw = rest_w(ui);
                            text_input(
                                ui,
                                "shot_dir",
                                &mut cfg.shot_save_dir,
                                fw,
                                "留空则用图片目录",
                                0,
                            );
                        });

                        ui.add_space(12.0);
                        hint(ui, "以上调节会实时作用到主界面；「关闭」将放弃未保存的改动");
                        ui.add_space(6.0);
                        let p = theme::pal_of(ui);
                        ui.label(
                            RichText::new(format!(
                                "配置文件：{}",
                                Config::config_path().to_string_lossy()
                            ))
                            .size(SMALL)
                            .color(p.muted),
                        );
                    });
                    // 底部按钮条固定，不随内容滚走；两个按钮同宽居中
                    ui.add_space(6.0);
                    let total = BTN_W * 2.0 + 10.0;
                    let pad = ((ui.available_width() - total) * 0.5).max(0.0);
                    ui.horizontal(|ui| {
                        ui.add_space(pad);
                        if btn_primary(ui, "保存并应用") {
                            out = SettingsOut::Save;
                        }
                        ui.add_space(10.0);
                        if btn_plain(ui, "关闭") {
                            out = SettingsOut::Close;
                        }
                        // 底部这条最右侧挂版本号（编译期从 Cargo.toml 注入，升版自动跟着变）
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let p = theme::pal_of(ui);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                                        .size(SMALL)
                                        .color(p.muted),
                                )
                                .selectable(false),
                            );
                            ui.add_space(2.0);
                        });
                    });
                });
            ctx_menu_overlay(ui);
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                out = SettingsOut::Close;
            }
        },
    );
    if let SettingsOut::Save = out {
        cfg.fixup();
        cfg.save();
        let _ = tx.send(TrayCmd::SetHotkeys(
            cfg.hotkey_toggle.clone(),
            cfg.hotkey_shot.clone(),
        ));
    }
    out
}

fn conflict_text(a: &str, b: &str) -> String {
    let norm = |s: &str| -> String {
        s.split('+')
            .map(|p| p.trim().to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join("+")
    };
    let (na, nb) = (norm(a), norm(b));
    let mut out = String::new();
    if na == nb {
        out.push_str("两个快捷键重复，请改一个。\n");
    }
    for risky in ["alt+a", "ctrl+alt+a", "ctrl+shift+a", "win+shift+s"] {
        if na == risky || nb == risky {
            out.push_str(&format!("{risky} 可能与微信 / QQ / 系统截图冲突。"));
        }
    }
    out
}
