//! Binary split-pane layout tree modeled after ELYTerminal (`src/sessions/panes.rs`),
//! rendered as Rex-style rounded pane cards with outer gaps.

use cpui_render::Rect;

pub type PaneId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Side-by-side split (left | right).
    Horizontal,
    /// Stacked split (top / bottom).
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toward {
    Left,
    Right,
    Up,
    Down,
}

/// Identifies a split divider by the first pane ID of each of its two subtrees.
pub type DividerKey = (PaneId, PaneId);

#[derive(Debug, Clone, Copy)]
pub struct DividerHit {
    pub key: DividerKey,
    pub axis: Axis,
    /// Interactive drag bar rectangle in logical pixels.
    pub hit: Rect,
    /// Full bounds of the split container (used to convert pointer position to `0.15..=0.85`).
    pub container: Rect,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Layout {
    Pane(PaneId),
    Split(Axis, f32, Box<Layout>, Box<Layout>),
}

impl Layout {
    /// Splits `at` along `axis`, placing `new_id` after it.
    pub fn split(&mut self, at: PaneId, axis: Axis, new_id: PaneId) -> bool {
        match self {
            Layout::Pane(id) if *id == at => {
                *self = Layout::Split(
                    axis,
                    0.5,
                    Box::new(Layout::Pane(at)),
                    Box::new(Layout::Pane(new_id)),
                );
                true
            }
            Layout::Pane(_) => false,
            Layout::Split(_, _, first, second) => {
                first.split(at, axis, new_id) || second.split(at, axis, new_id)
            }
        }
    }

    /// Removes `gone`, collapsing its parent split to the sibling subtree.
    /// Returns `false` if `gone` is the sole remaining pane or not found.
    pub fn remove(&mut self, gone: PaneId) -> bool {
        let Layout::Split(_, _, first, second) = self else {
            return false;
        };
        let kept = match (first.as_ref(), second.as_ref()) {
            (Layout::Pane(id), _) if *id == gone => second.as_ref().clone(),
            (_, Layout::Pane(id)) if *id == gone => first.as_ref().clone(),
            _ => return first.remove(gone) || second.remove(gone),
        };
        *self = kept;
        true
    }

    /// Panes in visual reading order (left-to-right, top-to-bottom).
    pub fn order(&self) -> Vec<PaneId> {
        match self {
            Layout::Pane(id) => vec![*id],
            Layout::Split(_, _, first, second) => {
                let mut ids = first.order();
                ids.extend(second.order());
                ids
            }
        }
    }

    pub fn first_id(&self) -> PaneId {
        match self {
            Layout::Pane(id) => *id,
            Layout::Split(_, _, first, _) => first.first_id(),
        }
    }

    /// Updates the split ratio for `key`, clamped to `0.15..=0.85`.
    pub fn resize(&mut self, key: DividerKey, share: f32) -> bool {
        let Layout::Split(_, own, first, second) = self else {
            return false;
        };
        if (first.first_id(), second.first_id()) == key {
            *own = share.clamp(0.15, 0.85);
            return true;
        }
        first.resize(key, share) || second.resize(key, share)
    }

    /// Computes each pane's logical rectangle and every draggable divider inside `area`.
    pub fn layout(&self, area: Rect, gap: f32) -> (Vec<(PaneId, Rect)>, Vec<DividerHit>) {
        let mut panes = Vec::new();
        let mut dividers = Vec::new();
        self.collect(area, gap, &mut panes, &mut dividers);
        (panes, dividers)
    }

    fn collect(
        &self,
        area: Rect,
        gap: f32,
        panes: &mut Vec<(PaneId, Rect)>,
        dividers: &mut Vec<DividerHit>,
    ) {
        match self {
            Layout::Pane(id) => panes.push((*id, area)),
            Layout::Split(axis, share, first, second) => {
                let share = share.clamp(0.15, 0.85);
                let key = (first.first_id(), second.first_id());
                match axis {
                    Axis::Horizontal => {
                        let avail = (area.w - gap).max(2.0);
                        let w1 = (avail * share).round();
                        let w2 = (avail - w1).max(1.0);
                        let r1 = Rect::new(area.x, area.y, w1, area.h);
                        let r2 = Rect::new(area.x + w1 + gap, area.y, w2, area.h);
                        let hit_w = gap.max(8.0);
                        let hit = Rect::new(
                            area.x + w1 + (gap - hit_w) * 0.5,
                            area.y,
                            hit_w,
                            area.h,
                        );
                        dividers.push(DividerHit {
                            key,
                            axis: *axis,
                            hit,
                            container: area,
                        });
                        first.collect(r1, gap, panes, dividers);
                        second.collect(r2, gap, panes, dividers);
                    }
                    Axis::Vertical => {
                        let avail = (area.h - gap).max(2.0);
                        let h1 = (avail * share).round();
                        let h2 = (avail - h1).max(1.0);
                        let r1 = Rect::new(area.x, area.y, area.w, h1);
                        let r2 = Rect::new(area.x, area.y + h1 + gap, area.w, h2);
                        let hit_h = gap.max(8.0);
                        let hit = Rect::new(
                            area.x,
                            area.y + h1 + (gap - hit_h) * 0.5,
                            area.w,
                            hit_h,
                        );
                        dividers.push(DividerHit {
                            key,
                            axis: *axis,
                            hit,
                            container: area,
                        });
                        first.collect(r1, gap, panes, dividers);
                        second.collect(r2, gap, panes, dividers);
                    }
                }
            }
        }
    }

    /// Finds the nearest neighboring pane in direction `toward` from `from`.
    pub fn neighbor(&self, area: Rect, gap: f32, from: PaneId, toward: Toward) -> Option<PaneId> {
        let (rects, _) = self.layout(area, gap);
        let (_, cur) = rects.iter().find(|(id, _)| *id == from)?;
        let cx = cur.x + cur.w * 0.5;
        let cy = cur.y + cur.h * 0.5;

        let mut best: Option<(f32, PaneId)> = None;
        for &(id, r) in &rects {
            if id == from {
                continue;
            }
            let rx = r.x + r.w * 0.5;
            let ry = r.y + r.h * 0.5;
            let (primary, secondary) = match toward {
                Toward::Left => {
                    if r.x + r.w > cur.x + 1.0 {
                        continue;
                    }
                    (cur.x - (r.x + r.w), (ry - cy).abs())
                }
                Toward::Right => {
                    if r.x < cur.x + cur.w - 1.0 {
                        continue;
                    }
                    (r.x - (cur.x + cur.w), (ry - cy).abs())
                }
                Toward::Up => {
                    if r.y + r.h > cur.y + 1.0 {
                        continue;
                    }
                    (cur.y - (r.y + r.h), (rx - cx).abs())
                }
                Toward::Down => {
                    if r.y < cur.y + cur.h - 1.0 {
                        continue;
                    }
                    (r.y - (cur.y + cur.h), (rx - cx).abs())
                }
            };
            let score = primary * 4.0 + secondary;
            if best.is_none_or(|(b, _)| score < b) {
                best = Some((score, id));
            }
        }
        best.map(|(_, id)| id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_remove_and_navigate() {
        let mut tree = Layout::Pane(1);
        assert!(tree.split(1, Axis::Horizontal, 2));
        assert!(tree.split(2, Axis::Vertical, 3));
        assert_eq!(tree.order(), vec![1, 2, 3]);

        let area = Rect::new(0.0, 0.0, 1000.0, 600.0);
        let (panes, dividers) = tree.layout(area, 6.0);
        assert_eq!(panes.len(), 3);
        assert_eq!(dividers.len(), 2);

        assert_eq!(tree.neighbor(area, 6.0, 1, Toward::Right), Some(2));
        assert_eq!(tree.neighbor(area, 6.0, 2, Toward::Down), Some(3));
        assert_eq!(tree.neighbor(area, 6.0, 3, Toward::Up), Some(2));
        assert_eq!(tree.neighbor(area, 6.0, 3, Toward::Left), Some(1));

        assert!(tree.resize((1, 2), 0.6));
        assert!(tree.remove(2));
        assert_eq!(tree.order(), vec![1, 3]);
        assert!(tree.remove(3));
        assert_eq!(tree.order(), vec![1]);
        assert!(!tree.remove(1));
    }
}
