//! Geometry shared by the two cell-based front ends. Later views obscure
//! earlier ones even when the covering window has no handle of its own.
use rsedit_core::{AnchorDrag, AnchorPhase, Rect, RenderableWindowView, WindowId};

#[derive(Clone, Copy)]
pub(crate) struct Surface {
    outer: Rect,
    grip: Option<(WindowId, Rect)>,
}

impl Surface {
    pub fn new(view: &RenderableWindowView) -> Self {
        let r = view.rect;
        let m = usize::from(view.has_border);
        let outer = Rect {
            x: r.x - m as isize, y: r.y - m as isize,
            width: r.width + 2 * m, height: r.height + 2 * m,
        };
        let grip = view.anchor.map(|id| {
            let width = if view.has_border { outer.width } else { 1 };
            (id, Rect {
                x: outer.x + outer.width as isize - width as isize,
                y: outer.y, width, height: 1,
            })
        });
        Self { outer, grip }
    }

    pub fn mark(self) -> Option<(isize, isize)> {
        self.grip.map(|(_, r)| (r.x + r.width as isize - 1, r.y))
    }
}

#[derive(Default)]
pub(crate) struct Anchors {
    layers: Vec<Surface>,
    held: Option<WindowId>,
}

impl Anchors {
    pub fn update(&mut self, views: &[RenderableWindowView]) {
        self.layers.clear();
        self.layers.extend(views.iter().map(Surface::new));
    }

    pub fn event(&mut self, phase: AnchorPhase, column: isize, row: isize, available: bool)
        -> Option<AnchorDrag>
    {
        if phase == AnchorPhase::Start {
            self.held = None;
            if !available { return None; }
            let top = self.layers.iter().rev().find(|s| s.outer.contains(column, row))?;
            let (id, grip) = top.grip?;
            self.held = grip.contains(column, row).then_some(id);
        }
        let window = self.held?;
        if phase == AnchorPhase::End { self.held = None; }
        Some(AnchorDrag { window, phase, column, row })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AnchorPhase::*;

    #[test]
    fn only_a_visible_handle_captures_until_release() {
        let mut a = Anchors::default();
        let mut v = RenderableWindowView {
            rect: Rect { x: 2, y: 3, width: 8, height: 4 },
            has_border: true, ..Default::default()
        };
        a.update(std::slice::from_ref(&v));
        assert!(a.event(Start, 4, 2, true).is_none());
        let cover = v.clone();
        v.anchor = Some(WindowId(7));
        a.update(&[v.clone(), cover]);
        assert!(a.event(Start, 4, 2, true).is_none());
        a.update(std::slice::from_ref(&v));
        assert!(a.event(Start, 4, 2, false).is_none());
        assert_eq!(a.event(Start, 4, 2, true).unwrap().window, WindowId(7));
        assert_eq!(a.event(Move, -3, -2, false).unwrap().row, -2);
        assert!(a.event(End, 1, -1, false).is_some());
        assert!(a.event(Move, 2, 1, true).is_none());
        v.has_border = false;
        a.update(&[v]);
        assert!(a.event(Start, 8, 3, true).is_none());
        assert!(a.event(Start, 9, 3, true).is_some());
    }
}
