//! Plan the visible parts of all cells before reserving their shared page-bottom notes.
use super::*;

#[derive(Default, Clone, Copy)]
struct CellSlice {
    lines: usize,
    height: f64,
    full: bool,
}

struct Group {
    lines: usize,
    height: f64,
    notes: f64,
}

impl Group {
    fn from_cell<T>(cell: &VecDeque<Line<T>>, start: usize, keep: bool) -> Self {
        let mut group = Self {
            lines: 0,
            height: 0.,
            notes: 0.,
        };
        let target = if keep { cell[start].keep_height } else { 0. };
        for line in cell.range(start..) {
            group.lines += 1;
            group.height += line.height();
            group.notes += line.notes.iter().map(|n| n.height).sum::<f64>();
            if group.height + 1e-7 >= target {
                break;
            }
        }
        group
    }
}

impl<T> Flow<'_, T> {
    fn cell_slices(&self, columns: &Columns<T>) -> Vec<CellSlice> {
        let mut slices = vec![CellSlice::default(); columns.len()];
        let mut height: f64 = 0.;
        let mut reserved = 0.;
        let mut continuing = false;
        let fresh = self.y <= self.setup.top && self.notes.is_empty();
        // Give the next band of each cell a chance to fit. Consuming an entire
        // left column first could crowd out a note on the first line to its right.
        while let Some((col, _)) = slices
            .iter()
            .enumerate()
            .filter(|(i, s)| !s.full && s.lines < columns[*i].len())
            .min_by(|(_, a), (_, b)| a.height.total_cmp(&b.height))
        {
            let cell = &columns[col];
            let slice = &mut slices[col];
            let mut group = Group::from_cell(cell, slice.lines, true);
            if group.lines > 1
                && fresh
                && slice.lines == 0
                && group.height + group.notes + 2. * PAD + NOTE_GAP > self.capacity()
            {
                group = Group::from_cell(cell, slice.lines, false);
            }
            let first_note = cell[slice.lines].notes.first();
            let spills = group.lines == 1
                && first_note.is_some()
                && group.height + group.notes + 2. * PAD + NOTE_GAP > self.capacity();
            // A long note can use continuation pages after the fragment border
            // is painted. Keep other annotated cells out of this fragment.
            let extra = if spills {
                first_note.unwrap().height
            } else {
                group.notes
            };
            let body_height = height.max(slice.height + group.height);
            let gap = if self.notes.is_empty() && reserved + extra > 0. {
                NOTE_GAP
            } else {
                0.
            };
            if (continuing && extra > 0.)
                || (spills && reserved > 0.)
                || body_height + 2. * PAD + reserved + extra + gap > self.room() + 1e-7
            {
                slice.full = true;
                continue;
            }
            slice.lines += group.lines;
            slice.height += group.height;
            height = body_height;
            reserved += extra;
            continuing |= spills;
        }
        slices
    }

    pub(super) fn footnoted_row(
        &mut self,
        mut columns: Columns<T>,
        widths: &[f64],
        total: f64,
        linked: bool,
    ) -> io::Result<()> {
        if !linked && total > self.room() && total <= self.capacity() {
            self.next()?;
        }
        while columns.iter().any(|col| !col.is_empty()) {
            let slices = self.cell_slices(&columns);
            let h = slices.iter().map(|s| s.height).fold(0., f64::max);
            if h == 0. {
                if self.y <= self.setup.top && self.notes.is_empty() {
                    return Err(invalid(crate::i18n::tr(
                        "表格引用行与脚注首行超过单页可排印区域",
                    )));
                }
                self.next()?;
                continue;
            }
            let mut x = self.setup.left;
            let mut notes = Vec::new();
            for ((col, slice), &width) in columns.iter_mut().zip(slices).zip(widths) {
                let mut top = self.y + PAD;
                for mut line in col.drain(..slice.lines) {
                    let at = top;
                    top += line.height();
                    notes.append(&mut line.notes);
                    self.mark(line.place(x + PAD, at));
                }
                self.mark(Mark::Cell {
                    x,
                    top: self.y,
                    width,
                    height: h + 2. * PAD,
                });
                x += width;
            }
            self.y += h + 2. * PAD;
            let page = self.in_section;
            self.append_notes(notes)?;
            if page == self.in_section && columns.iter().any(|c| !c.is_empty()) {
                self.next()?;
            }
        }
        Ok(())
    }
}
