//! 纯几何判定：只吃矩形、不碰 UI 状态与配置，方便写单测。
//!
//! 这里的东西必须保持"无副作用、可重复"——同样的输入永远同样的输出，
//! 这样 CI 里 `cargo test` 才能真的挡住"改 A 崩 B"。

use egui::Rect;

/// 拖动落点判定：把拖着的磁块矩形和一堆候选标签矩形比，选"重叠面积占目标面积比例"最大的那个。
///
/// 交互语义（2026-12 定下的口径，别随手改）：
/// - 只要重叠面积 > 0 就算候选（"一碰到就亮"），不设比例闸门；
/// - 多个候选取占比最高的；
/// - 用**占比**而不是绝对面积：小标签被整个压住时，压住一半的大标签抢不走它。
///
/// 返回候选里的那个 `usize` 标识（调用方自己约定是标签序号还是下标）。
pub fn pick_drop_target(drag: Rect, targets: &[(usize, Rect)]) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (idx, r) in targets {
        let overlap = r.intersect(drag);
        if !overlap.is_positive() {
            continue;
        }
        let ratio = overlap.area() / r.area().max(1.0);
        if best.map(|(_, b)| ratio > b).unwrap_or(true) {
            best = Some((*idx, ratio));
        }
    }
    best.map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, Vec2};

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
    }

    #[test]
    fn no_overlap_returns_none() {
        let drag = r(0.0, 0.0, 100.0, 60.0);
        let pills = [(0, r(200.0, 200.0, 40.0, 40.0))];
        assert_eq!(pick_drop_target(drag, &pills), None);
    }

    #[test]
    fn touching_edge_still_counts() {
        // 只压住 1px：按"一碰就亮"的口径必须算命中
        let drag = r(0.0, 0.0, 100.0, 60.0);
        let pills = [(7, r(99.0, 20.0, 40.0, 40.0))];
        assert_eq!(pick_drop_target(drag, &pills), Some(7));
    }

    #[test]
    fn picks_the_bigger_share() {
        // 两块同尺寸：左边压住 50%，右边压住 80% → 选右边
        let drag = r(0.0, 0.0, 100.0, 100.0);
        let pills = [
            (0, r(0.0, 0.0, 100.0, 50.0)),
            (1, r(20.0, 20.0, 100.0, 80.0)),
        ];
        // 左：100×50 全压住 = 1.0（ratio 上限也不截断）；右：80×80/100×80 = 0.8
        assert_eq!(pick_drop_target(drag, &pills), Some(0));

        // 反过来：左边只压到一点，右边大半
        let drag2 = r(90.0, 0.0, 60.0, 100.0);
        assert_eq!(pick_drop_target(drag2, &pills), Some(1));
    }

    #[test]
    fn ratio_beats_absolute_area() {
        // 大标签被压住一半，小标签被完全压住 → 按占比选小标签
        let drag = r(0.0, 0.0, 200.0, 60.0);
        let big = r(0.0, 0.0, 400.0, 60.0); // 重叠 200×60=12000，占 50%
        let small = r(0.0, 0.0, 40.0, 60.0); // 重叠 40×60=2400，占 100%
        let pills = [(0, big), (1, small)];
        assert_eq!(pick_drop_target(drag, &pills), Some(1));
    }

    #[test]
    fn full_cover_wins_over_partial() {
        let drag = r(0.0, 0.0, 60.0, 60.0);
        let pills = [(0, r(0.0, 0.0, 120.0, 60.0)), (1, r(0.0, 0.0, 40.0, 60.0))];
        assert_eq!(pick_drop_target(drag, &pills), Some(1));
    }

    #[test]
    fn empty_candidates_is_none() {
        assert_eq!(pick_drop_target(r(0.0, 0.0, 10.0, 10.0), &[]), None);
    }

    #[test]
    fn zero_area_target_does_not_panic() {
        let drag = r(0.0, 0.0, 10.0, 10.0);
        let pills = [(3, r(0.0, 0.0, 0.0, 0.0))];
        assert_eq!(pick_drop_target(drag, &pills), None);
    }
}
