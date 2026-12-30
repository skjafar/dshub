//! A dashboard as cards on a sheet. The sheet has the width of the terminal
//! and can be longer than it. The places do not depend on the values.
use crate::text::{clean, width, wrap};
use dshub_core::model::*;

/// The most rows of a table. A Profile from a file can have more.
const ROWS: usize = 500;
/// The deepest container in a container.
const DEPTH: usize = 8;
/// The rows of the drawing of a small plot, in a container and in its own card.
const PLOT: [u16; 2] = [5, 8];

/// A place on the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place {
    pub x: u16,
    pub y: usize,
    pub width: u16,
    pub height: u16,
}
#[derive(Debug, Clone)]
pub struct Card {
    pub title: String,
    pub place: Place,
}
/// A widget with no children.
#[derive(Debug, Clone)]
pub struct Item {
    pub widget: Widget,
    /// It has a card of its own, and the card shows its label.
    pub own: bool,
    pub place: Place,
}
impl Item {
    /// The first line has the label, or a caption for the latest value.
    pub fn head(&self) -> u16 {
        let shown = !self.widget.label.trim().is_empty();
        u16::from(shown || self.own && self.widget.kind == WidgetKind::MiniPlot)
    }
    /// The row of the first entry in a table.
    pub fn first_row(&self) -> u16 {
        self.head() + u16::from(self.widget.show_header)
    }
}
/// A widget, or a part of it, that the user can select and use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Control {
    pub item: usize,
    /// The row of a table, or the direction of a jog pad.
    pub part: usize,
    pub place: Place,
}

#[derive(Debug, Clone, Default)]
pub struct Sheet {
    /// The Profile, the dashboard and the width that it is for.
    pub key: Option<(usize, usize, u16)>,
    pub cards: Vec<Card>,
    pub items: Vec<Item>,
    pub controls: Vec<Control>,
    pub height: usize,
}

/// The state of the Dashboard view.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub dashboard: usize,
    /// The first row of the sheet on the screen.
    pub top: usize,
    /// The selected control. At first there is none, so Enter does nothing.
    pub selected: Option<usize>,
    pub sheet: Sheet,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Move {
    Up,
    Down,
    Left,
    Right,
}

/// The widgets in the sequence in which a person reads the canvas.
fn ordered(widgets: &[Widget]) -> Vec<&Widget> {
    let mut all: Vec<&Widget> = widgets.iter().collect();
    if widgets.iter().any(|w| w.position.is_none()) {
        return all;
    }
    let place = |w: &Widget| w.position.unwrap_or_default();
    all.sort_by(|a, b| place(a)[1].total_cmp(&place(b)[1]));
    let mut out = vec![];
    while let Some(first) = all.first() {
        // Widgets that start in the upper half of the first one are beside it.
        let limit = place(first)[1] + (first.height / 2.).max(1.);
        let end = all.iter().position(|w| place(w)[1] >= limit);
        let mut row: Vec<_> = all.drain(..end.unwrap_or(all.len()).max(1)).collect();
        row.sort_by(|a, b| place(a)[0].total_cmp(&place(b)[0]));
        out.append(&mut row);
    }
    out
}

/// The columns of the bits of a status word, and the width of one bit.
pub fn bit_columns(named: bool, columns: u16) -> (u16, u16) {
    if named {
        let n = (columns / 18).clamp(1, 4);
        (n, columns / n)
    } else {
        (8, 5)
    }
}
pub fn bit_count(w: &Widget) -> u16 {
    match w.bit_count {
        8 | 16 => w.bit_count.into(),
        _ => 32,
    }
}
/// The rows of the jog pad that have a direction.
pub fn pad_rows(w: &Widget) -> Vec<usize> {
    let used = |r: &usize| w.directions.iter().any(|d| d.direction.cell().1 == *r);
    (0..3).filter(used).collect()
}
/// The width of one direction of the jog pad.
pub fn pad_width(columns: u16) -> u16 {
    (columns / 3).min(14)
}

impl Sheet {
    pub fn new(key: (usize, usize, u16), profile: &Profile) -> Self {
        let mut sheet = Sheet {
            key: Some(key),
            ..Default::default()
        };
        let columns = match key.2 {
            160.. => 3,
            100.. => 2,
            _ => 1,
        };
        let one = key.2 / columns;
        let mut ends = vec![0; columns as usize];
        let widgets = profile.dashboards.get(key.1);
        let widgets = widgets.map_or(vec![], |d| ordered(&d.widgets));
        let mut rest = widgets.as_slice();
        while let Some(first) = rest.first() {
            // Loose text and values share a card.
            let loose = |w: &&Widget| w.kind.frameless();
            let count = rest.iter().take_while(|w| loose(w)).count().max(1);
            let (these, more) = rest.split_at(count);
            rest = more;
            let column = (0..ends.len()).min_by_key(|c| ends[*c]).unwrap_or(0);
            let mut place = Place {
                x: column as u16 * one,
                y: ends[column],
                width: one,
                height: 0,
            };
            let start = sheet.cards.len();
            let own = !first.kind.frameless() && first.kind != WidgetKind::Container;
            let title = match first.kind {
                kind if kind.frameless() => "",
                kind if own && first.label.trim().is_empty() => kind.title(),
                _ => &first.label,
            };
            sheet.cards.push(Card {
                title: clean(title.trim()),
                place,
            });
            let (x, y, inner) = (place.x + 2, place.y + 1, one.saturating_sub(4));
            let end = if first.kind == WidgetKind::Container {
                sheet.fill(&ordered(&first.children), profile, x, y, inner, 0)
            } else if own {
                let mut w = (*first).clone();
                w.label.clear();
                sheet.add(w, true, profile, x, y, inner)
            } else {
                sheet.fill(these, profile, x, y, inner, 0)
            };
            let height = (end + 1 - place.y).min(u16::MAX.into());
            place.height = height as u16;
            sheet.cards[start].place = place;
            ends[column] = place.y + height;
        }
        sheet.height = ends.into_iter().max().unwrap_or(0);
        sheet
    }
    /// Puts widgets one below the other. Buttons share a line.
    fn fill(
        &mut self,
        widgets: &[&Widget],
        profile: &Profile,
        x: u16,
        mut y: usize,
        columns: u16,
        depth: usize,
    ) -> usize {
        // The used part of a line with buttons.
        let mut used = 0;
        for w in widgets {
            if w.kind == WidgetKind::Button {
                // The brackets, and the result.
                let wanted = width(&clean(&w.label)).min(200) as u16 + 6;
                let wanted = wanted.min(columns);
                // A stop button is alone, so that no other key is near.
                let danger = w.style == ButtonStyle::Danger;
                if used > 0 && (danger || used + wanted > columns) {
                    y += 1;
                    used = 0;
                }
                self.add((*w).clone(), false, profile, x + used, y, wanted);
                used += wanted + 1;
                if danger {
                    y += 1;
                    used = 0;
                }
                continue;
            }
            if used > 0 {
                y += 1;
                used = 0;
            }
            let mut single = (*w).clone();
            single.children.clear();
            if w.kind != WidgetKind::Container {
                y = self.add(single, false, profile, x, y, columns);
            } else if depth < DEPTH {
                if !w.label.trim().is_empty() {
                    y = self.add(single, false, profile, x, y, columns);
                }
                y = self.fill(&ordered(&w.children), profile, x, y, columns, depth + 1);
            }
        }
        y + usize::from(used > 0)
    }
    /// Adds one widget and its controls. Returns the row below it.
    fn add(
        &mut self,
        mut widget: Widget,
        own: bool,
        profile: &Profile,
        x: u16,
        y: usize,
        columns: u16,
    ) -> usize {
        widget.rows.truncate(ROWS);
        let mut item = Item {
            widget,
            own,
            place: Place {
                x,
                y,
                width: columns,
                height: 0,
            },
        };
        let w = &item.widget;
        let rows = w.rows.len() as u16;
        let height = match w.kind {
            WidgetKind::Label => wrap(&clean(&w.label), columns.into()).len().min(ROWS) as u16,
            WidgetKind::ValueRead => 1 + u16::from(w.scaled && w.show_raw),
            WidgetKind::Gauge | WidgetKind::ProgressBar => 2,
            WidgetKind::StatusMatrix => {
                let named = w.binding.as_ref();
                let named = named.and_then(|b| profile.metadata(b.space, &b.name));
                let named = named.is_some_and(|m| !m.bits.is_empty());
                item.head() + bit_count(w).div_ceil(bit_columns(named, columns).0)
            }
            WidgetKind::DirectionalControl => item.head() + pad_rows(w).len().max(1) as u16,
            WidgetKind::DataTable | WidgetKind::AlarmList => item.first_row() + rows.max(1),
            WidgetKind::DeviceInfo => item.head() + 4,
            WidgetKind::MiniPlot => item.head() + PLOT[usize::from(own)],
            _ => 1,
        };
        item.place.height = height;
        let index = self.items.len();
        let mut control = |part: usize, x: u16, row: u16, width: u16| {
            self.controls.push(Control {
                item: index,
                part,
                place: Place {
                    x,
                    y: y + usize::from(row),
                    width,
                    height: 1,
                },
            });
        };
        match w.kind {
            WidgetKind::Button if w.command.is_some() || w.binding.is_some() => {
                control(0, x, 0, columns);
            }
            WidgetKind::Dropdown | WidgetKind::ValueWrite if w.binding.is_some() => {
                control(0, x, 0, columns);
            }
            WidgetKind::DataTable => {
                for (i, b) in w.rows.iter().enumerate() {
                    let entry = profile.entry_at(b.space, b.address);
                    if b.space != Space::SysRegister && entry.is_some_and(|e| e.writable) {
                        control(i, x, item.first_row() + i as u16, columns);
                    }
                }
            }
            WidgetKind::DirectionalControl => {
                let rows = pad_rows(w);
                for (i, d) in w.directions.iter().enumerate() {
                    let (column, row) = d.direction.cell();
                    let row = rows.iter().position(|r| *r == row).unwrap_or(0) as u16;
                    let one = pad_width(columns);
                    control(i, x + column as u16 * one, item.head() + row, one);
                }
            }
            _ => {}
        }
        self.items.push(item);
        y + usize::from(height)
    }
    /// The nearest control in a direction.
    pub fn step(&self, from: usize, to: Move) -> Option<usize> {
        let here = self.controls.get(from)?.place;
        let apart = |a: usize, a_size: usize, b: usize, b_size: usize| {
            b.saturating_sub(a + a_size)
                .max(a.saturating_sub(b + b_size))
        };
        let score = |c: &Control| {
            let p = c.place;
            let (x, here_x) = (usize::from(p.x), usize::from(here.x));
            let across = apart(here_x, here.width.into(), x, p.width.into());
            let down = p.y.abs_diff(here.y);
            let right = here_x + usize::from(here.width);
            let left = x + usize::from(p.width);
            match to {
                Move::Down => (p.y > here.y).then_some(down * 2 + across),
                Move::Up => (p.y < here.y).then_some(down * 2 + across),
                Move::Right => (x >= right).then_some(across + down * 4),
                Move::Left => (left <= here_x).then_some(across + down * 4),
            }
        };
        let all = self.controls.iter().enumerate();
        let all = all.filter_map(|(i, c)| Some((score(c)?, i)));
        Some(all.min()?.1)
    }
}
