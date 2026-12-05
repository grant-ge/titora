//! Worksheet coordinates stay absolute on either side of a frozen boundary.
use super::{COLUMNS, ROWS};
use gpui::{Bounds, Pixels, Point, ScrollDelta, point};
use std::cell::Cell;
use titora_core::{FrozenPane, SheetVisibility, VisibleAxis, Workbook};

pub(super) const ROW_HEIGHT: f32 = 28.;
pub(super) const COLUMN_WIDTH: f32 = 112.;
pub(super) const LABEL_WIDTH: f32 = 52.;

#[derive(Default)]
pub(super) struct Surface {
    pub bounds: Cell<Bounds<Pixels>>,
    pub plain_scroll: gpui::ScrollHandle,
    pub visibility: std::cell::RefCell<SheetVisibility>,
    remainder: Cell<Point<f32>>,
    pub preview_origin: Cell<Option<(usize, usize)>>,
}

impl Surface {
    pub fn axes(
        &self,
        pane: Option<FrozenPane>,
        origin: (usize, usize),
        limit: (usize, usize),
    ) -> (MappedAxis, MappedAxis) {
        let visible = self.visibility.borrow();
        let size = self.bounds.get().size;
        let slots = |available: f32, header: f32, unit: f32, fallback| {
            if available <= 0. || (pane.is_none() && !visible.has_hidden()) {
                fallback
            } else {
                ((available - header) / unit).floor().max(1.) as usize
            }
        };
        (
            MappedAxis::new(
                visible.rows.clone(),
                pane.map_or(0, |p| p.rows),
                origin.0,
                slots(size.height.into(), ROW_HEIGHT, ROW_HEIGHT, ROWS),
                limit.0,
            ),
            MappedAxis::new(
                visible.columns.clone(),
                pane.map_or(0, |p| p.columns),
                origin.1,
                slots(size.width.into(), LABEL_WIDTH, COLUMN_WIDTH, COLUMNS),
                limit.1,
            ),
        )
    }

    pub fn reveal(
        &self,
        pane: Option<FrozenPane>,
        origin: (usize, usize),
        cell: (usize, usize),
    ) -> (usize, usize) {
        let (rows, cols) = self.axes(pane, origin, (Workbook::MAX_ROWS, Workbook::MAX_COLUMNS));
        (rows.reveal(cell.0), cols.reveal(cell.1))
    }

    pub fn reset(&self) {
        self.remainder.set(Point::default());
        self.preview_origin.set(None);
    }

    pub fn scroll(
        &self,
        pane: Option<FrozenPane>,
        origin: (usize, usize),
        limit: (usize, usize),
        delta: ScrollDelta,
        shift: bool,
    ) -> (usize, usize) {
        let (dr, dc) = self.wheel(delta, shift);
        let (rows, cols) = self.axes(pane, origin, limit);
        (rows.shift(dr), cols.shift(dc))
    }

    fn wheel(&self, delta: ScrollDelta, shift: bool) -> (isize, isize) {
        let mut cells = match delta {
            ScrollDelta::Lines(p) => p,
            ScrollDelta::Pixels(p) => {
                point(f32::from(p.x) / COLUMN_WIDTH, f32::from(p.y) / ROW_HEIGHT)
            }
        };
        if shift && cells.x == 0. {
            cells.x = cells.y;
            cells.y = 0.;
        }
        let movement = self.remainder.get() - cells;
        self.remainder
            .set(point(movement.x.fract(), movement.y.fract()));
        (movement.y as isize, movement.x as isize)
    }
}

#[derive(Clone)]
pub(super) struct MappedAxis {
    visible: VisibleAxis,
    ranks: Axis,
}
impl MappedAxis {
    fn new(visible: VisibleAxis, fixed: usize, first: usize, slots: usize, limit: usize) -> Self {
        let ranks = Axis::new(
            visible.count_through(fixed),
            visible.count_through(first.saturating_sub(1)) + 1,
            slots,
            visible.count_through(limit),
        );
        Self { visible, ranks }
    }
    pub fn first(&self) -> usize {
        self.visible.coordinate(self.ranks.first).unwrap_or(1)
    }
    pub fn fixed(&self) -> usize {
        self.visible.coordinate(self.ranks.fixed).unwrap_or(0)
    }
    pub fn has_next_page(&self) -> bool {
        self.ranks.first + self.ranks.body <= self.ranks.limit
    }
    pub fn page(&self, direction: isize) -> usize {
        self.shift(direction * self.ranks.body as isize)
    }
    fn shift(&self, delta: isize) -> usize {
        self.visible
            .coordinate(self.ranks.shift(delta))
            .unwrap_or(1)
    }
    pub fn reveal(&self, cell: usize) -> usize {
        let rank = self.visible.count_through(cell).max(1);
        self.visible
            .coordinate(self.ranks.reveal(rank))
            .unwrap_or(1)
    }
    pub fn advance(&self, cell: usize, delta: isize) -> usize {
        let rank = self
            .visible
            .count_through(cell)
            .saturating_add_signed(delta)
            .clamp(1, self.ranks.limit);
        self.visible.coordinate(rank).unwrap_or(cell)
    }
    pub fn cells(&self, partial: bool) -> impl Iterator<Item = usize> + '_ {
        self.ranks
            .cells(partial)
            .filter_map(|i| self.visible.coordinate(i))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Axis {
    pub fixed: usize,
    pub first: usize,
    pub body: usize,
    pub limit: usize,
}

impl Axis {
    fn new(fixed: usize, first: usize, slots: usize, limit: usize) -> Self {
        let limit = limit.max(1);
        // When the frozen band fills this pane, allow this axis to scroll as a whole.
        let fixed = if fixed < slots && fixed < limit {
            fixed
        } else {
            0
        };
        Self {
            fixed,
            first: first.clamp(fixed + 1, limit),
            body: slots - fixed,
            limit,
        }
    }
    pub fn reveal(self, cell: usize) -> usize {
        if cell <= self.fixed {
            self.first
        } else {
            self.first
                .clamp(cell.saturating_sub(self.body - 1).max(self.fixed + 1), cell)
        }
    }
    pub fn shift(self, amount: isize) -> usize {
        self.first
            .saturating_add_signed(amount)
            .clamp(self.fixed + 1, self.limit)
    }
    pub fn cells(self, partial: bool) -> impl Iterator<Item = usize> {
        (1..=self.fixed).chain(
            self.first
                ..=self
                    .limit
                    .min(self.first + self.body - 1 + usize::from(partial)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn scrolling_preserves_fixed_cells_and_reveals_body_cells() {
        let axis = Axis::new(2, 8, 5, 18);
        assert_eq!(axis.cells(false).collect::<Vec<_>>(), [1, 2, 8, 9, 10]);
        assert_eq!(axis.reveal(1), 8);
        assert_eq!(axis.reveal(7), 7);
        assert_eq!(axis.reveal(12), 10);
        assert_eq!(axis.shift(-30), 3);
        assert_eq!(axis.shift(30), 18);
        let narrow = Axis::new(2, 8, 2, 18);
        assert_eq!(narrow.reveal(1), 1);
        assert_eq!(narrow.cells(true).collect::<Vec<_>>(), [8, 9, 10]);
    }

    #[test]
    fn trackpad_motion_accumulates_and_shift_wheel_moves_horizontally() {
        let surface = Surface::default();
        let delta = ScrollDelta::Pixels(point(px(-56.), px(-14.)));
        assert_eq!(surface.wheel(delta, false), (0, 0));
        assert_eq!(surface.wheel(delta, false), (1, 1));
        assert_eq!(
            surface.wheel(ScrollDelta::Lines(point(0., 2.)), true),
            (0, -2)
        );
        surface.wheel(delta, false);
        surface.reset();
        assert_eq!(surface.wheel(delta, false), (0, 0));
    }
}
