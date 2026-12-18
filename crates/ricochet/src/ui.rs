//! Where the tabs, search box and scrollbar are, and how they look.

use ricochet_render::{Rect, Shape};

use crate::screen::{Theme, mix};

/// Sizes before scaling.
const STRIP: f32 = 38.0;
const TAB_TOP: f32 = 6.0;
const TAB_WIDTH: f32 = 220.0;
const BUTTON: f32 = 32.0;
const GAP: f32 = 8.0;
const SEARCH_WIDTH: f32 = 360.0;
const SEARCH_HEIGHT: f32 = 36.0;

/// Symbols in Segoe MDL2 Assets.
const ADD: char = '\u{e710}';
const DOWN: char = '\u{e70d}';
const UP: char = '\u{e70e}';
const CLOSE: char = '\u{e8bb}';

/// What the mouse is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Target {
    #[default]
    Grid,
    /// An empty part of the strip.
    Strip,
    Tab(usize),
    CloseTab(usize),
    Add,
    Menu,
    SearchBox,
    Older,
    Newer,
    CloseSearch,
    Scrollbar,
}

/// How far the screen is scrolled, in lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Scroll {
    pub offset: usize,
    pub history: usize,
    pub rows: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub scale: f32,
    pub width: f32,
    pub height: f32,
    pub tabs: usize,
    pub active: usize,
    pub search: bool,
    pub scroll: Scroll,
}

pub struct Label<'a> {
    pub text: &'a str,
    /// What the prompt of the shell looks like.
    pub symbol: &'static str,
    /// The colour of the shell.
    pub color: u32,
}

/// The height of the strip in pixels.
pub fn strip_height(scale: f32) -> f32 {
    (STRIP * scale).round()
}

impl Layout {
    fn px(&self, size: f32) -> f32 {
        (size * self.scale).round()
    }

    fn tab(&self, index: usize) -> Rect {
        let room = self.width - self.px(GAP + BUTTON * 2.0 + GAP);
        let width = (room / self.tabs.max(1) as f32).min(self.px(TAB_WIDTH)).max(1.0).floor();
        let y = self.px(TAB_TOP);
        Rect {
            x: self.px(GAP) + index as f32 * width,
            y,
            width,
            height: strip_height(self.scale) - y,
        }
    }

    /// Narrow tabs keep their close button only while active, so that they can still be chosen.
    fn close_tab(&self, index: usize) -> Option<Rect> {
        let tab = self.tab(index);
        let size = self.px(22.0);
        let enough = if index == self.active { 48.0 } else { 90.0 };
        (tab.width >= self.px(enough)).then(|| Rect {
            x: tab.x + tab.width - size - self.px(5.0),
            y: tab.y + ((tab.height - size) / 2.0).round(),
            width: size,
            height: size,
        })
    }

    fn button(&self, position: usize) -> Rect {
        let last = self.tab(self.tabs.saturating_sub(1));
        let width = self.px(BUTTON);
        let height = self.px(26.0);
        Rect {
            x: last.x + last.width + self.px(4.0) + position as f32 * width,
            y: last.y + ((last.height - height) / 2.0).round(),
            width,
            height,
        }
    }

    /// Where the menu opens.
    pub fn menu_position(&self) -> (f32, f32) {
        let button = self.button(1);
        (button.x, button.y + button.height)
    }

    fn search(&self) -> Rect {
        let margin = self.px(18.0);
        let width = self.px(SEARCH_WIDTH).min(self.width - margin * 2.0).max(1.0);
        Rect {
            x: self.width - width - margin,
            y: strip_height(self.scale) + self.px(GAP),
            width,
            height: self.px(SEARCH_HEIGHT),
        }
    }

    /// The buttons in the search box, counted from the right.
    fn search_button(&self, from_right: usize) -> Rect {
        let (area, size, pad) = (self.search(), self.px(26.0), self.px(5.0));
        Rect {
            x: area.x + area.width - pad - (from_right + 1) as f32 * size,
            y: area.y + pad,
            width: size,
            height: size,
        }
    }

    /// The lane the scrollbar moves in. It lies in the margin beside the text.
    fn lane(&self) -> Rect {
        let (top, width) = (strip_height(self.scale), self.px(8.0));
        Rect { x: self.width - width, y: top, width, height: (self.height - top).max(1.0) }
    }

    fn thumb(&self) -> Option<Rect> {
        let Scroll { offset, history, rows } = self.scroll;
        if history == 0 {
            return None;
        }
        let lane = self.lane();
        let total = (history + rows) as f32;
        let height =
            (lane.height * rows as f32 / total).max(self.px(28.0)).min(lane.height).round();
        let free = lane.height - height;
        let y = lane.y + free * (history - offset.min(history)) as f32 / history as f32;
        Some(Rect { y: y.round(), height, ..lane })
    }

    /// How far below the top of the thumb `y` is, or the middle of it when outside.
    pub fn grab(&self, y: f32) -> f32 {
        let Some(thumb) = self.thumb() else { return 0.0 };
        if (thumb.y..thumb.y + thumb.height).contains(&y) {
            y - thumb.y
        } else {
            thumb.height / 2.0
        }
    }

    /// The scroll offset that puts the thumb `grab` pixels above `y`.
    pub fn offset_at(&self, y: f32, grab: f32) -> usize {
        let (Some(thumb), lane) = (self.thumb(), self.lane()) else { return 0 };
        let free = (lane.height - thumb.height).max(1.0);
        let from_top = ((y - grab - lane.y) / free).clamp(0.0, 1.0);
        ((1.0 - from_top) * self.scroll.history as f32).round() as usize
    }

    pub fn hit(&self, x: f32, y: f32) -> Target {
        if y < strip_height(self.scale) {
            for i in 0..self.tabs {
                if self.close_tab(i).is_some_and(|r| r.contains(x, y)) {
                    return Target::CloseTab(i);
                }
                // Up to the edge of the window, which is the easiest place to hit.
                let tab = self.tab(i);
                if (tab.x..tab.x + tab.width).contains(&x) {
                    return Target::Tab(i);
                }
            }
            return match () {
                () if self.button(0).contains(x, y) => Target::Add,
                () if self.button(1).contains(x, y) => Target::Menu,
                () => Target::Strip,
            };
        }
        if self.search && self.search().contains(x, y) {
            return match () {
                () if self.search_button(0).contains(x, y) => Target::CloseSearch,
                () if self.search_button(1).contains(x, y) => Target::Newer,
                () if self.search_button(2).contains(x, y) => Target::Older,
                () => Target::SearchBox,
            };
        }
        if self.thumb().is_some() && self.lane().contains(x, y) {
            return Target::Scrollbar;
        }
        Target::Grid
    }

    /// `search` is the text and the result count.
    pub fn draw(
        &self,
        theme: &Theme,
        labels: &[Label],
        search: Option<(&str, &str)>,
        hover: Target,
        shapes: &mut Vec<Shape>,
    ) {
        let blend = |amount| mix(theme.background, theme.foreground, amount);
        let (quiet, raised, hovered) = (blend(0.62), blend(0.09), blend(0.18));
        let strip = strip_color(theme);
        let fill = |rect, radius, color| Shape::Fill { rect, radius, color };
        let radius = self.px(5.0);
        let icon = |rect: Rect, icon, on: Target, shapes: &mut Vec<Shape>| {
            let lit = hover == on;
            if lit {
                shapes.push(fill(rect, self.px(4.0), hovered));
            }
            let color = if lit { theme.foreground } else { quiet };
            shapes.push(Shape::Icon { rect, icon, color });
        };

        let top = strip_height(self.scale);
        let whole = Rect { x: 0.0, y: 0.0, width: self.width, height: top };
        shapes.push(fill(whole, 0.0, strip));

        for (i, label) in labels.iter().enumerate() {
            let tab = self.tab(i);
            let active = i == self.active;
            let over = matches!(hover, Target::Tab(n) | Target::CloseTab(n) if n == i);
            if active {
                // Open at the bottom, so that the tab and its screen are one surface.
                shapes.push(fill(tab, radius, theme.background));
                let foot = Rect { y: tab.y + tab.height - radius, height: radius, ..tab };
                shapes.push(fill(foot, 0.0, theme.background));
            } else if over {
                let inset = self.px(3.0);
                let height = tab.height - inset * 2.0;
                shapes.push(fill(Rect { y: tab.y + inset, height, ..tab }, radius, raised));
            }
            let (width, height) = (self.px(22.0), self.px(18.0));
            let badge = Rect {
                x: tab.x + self.px(8.0),
                y: tab.y + ((tab.height - height) / 2.0).round(),
                width,
                height,
            };
            let under = if active { theme.background } else { strip };
            // The colours are made for dark themes and too pale to read on a light one.
            let color = mix(label.color, 0, if theme.is_light() { 0.35 } else { 0.0 });
            let ink = if active { color } else { mix(under, color, 0.75) };
            shapes.push(fill(badge, self.px(4.0), mix(under, color, 0.18)));
            shapes.push(Shape::Badge { rect: badge, text: label.symbol, color: ink });
            let close = self.close_tab(i);
            let x = badge.x + badge.width + self.px(8.0);
            let right = close.map_or(tab.x + tab.width, |c| c.x) - self.px(4.0);
            if right > x + self.px(12.0) {
                shapes.push(Shape::Label {
                    rect: Rect { x, width: right - x, ..tab },
                    text: label.text.to_owned(),
                    color: if active { theme.foreground } else { quiet },
                });
            }
            if let Some(close) = close.filter(|_| active || over) {
                icon(close, CLOSE, Target::CloseTab(i), shapes);
            }
        }
        icon(self.button(0), ADD, Target::Add, shapes);
        icon(self.button(1), DOWN, Target::Menu, shapes);

        if let Some(thumb) = self.thumb() {
            let width = self.px(if hover == Target::Scrollbar { 6.0 } else { 3.0 });
            let x = thumb.x + thumb.width - width - self.px(1.0);
            let shade = blend(if hover == Target::Scrollbar { 0.55 } else { 0.3 });
            shapes.push(fill(Rect { x, width, ..thumb }, width / 2.0, shade));
        }

        if let Some((text, count)) = search {
            let area = self.search();
            let line = self.px(1.0).max(1.0);
            let edge = Rect {
                x: area.x - line,
                y: area.y - line,
                width: area.width + line * 2.0,
                height: area.height + line * 2.0,
            };
            shapes.push(fill(edge, radius, hovered));
            shapes.push(fill(area, radius, raised));
            let buttons = self.search_button(2).x;
            let count_width = self.px(82.0);
            let x = area.x + self.px(12.0);
            let room = buttons - count_width - x;
            let (shown, color) = if text.is_empty() {
                ("Find in this tab".to_owned(), quiet)
            } else {
                // The end of a long search is what is being typed.
                let fits = (room / self.px(7.0)).max(4.0) as usize;
                let skip = text.chars().count().saturating_sub(fits);
                (text.chars().skip(skip).chain(['\u{258f}']).collect(), theme.foreground)
            };
            let rect = Rect { x, width: room.max(1.0), ..area };
            shapes.push(Shape::Label { rect, text: shown, color });
            let rect = Rect { x: buttons - count_width, width: count_width, ..area };
            shapes.push(Shape::Label { rect, text: count.to_owned(), color: quiet });
            icon(self.search_button(2), UP, Target::Older, shapes);
            icon(self.search_button(1), DOWN, Target::Newer, shapes);
            icon(self.search_button(0), CLOSE, Target::CloseSearch, shapes);
        }
    }
}

pub fn strip_color(theme: &Theme) -> u32 {
    mix(theme.background, 0, if theme.is_light() { 0.1 } else { 0.45 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(tabs: usize, width: f32) -> Layout {
        let scroll = Scroll { offset: 0, history: 300, rows: 30 };
        Layout { scale: 1.0, width, height: 640.0, tabs, active: 0, search: true, scroll }
    }

    #[test]
    fn everything_can_be_hit() {
        for (tabs, width) in [(1, 320.0), (3, 1000.0), (40, 1000.0)] {
            let l = layout(tabs, width);
            let middle = |r: Rect| l.hit(r.x + r.width / 2.0, r.y + r.height / 2.0);
            for i in 1..tabs {
                let tab = l.tab(i);
                assert_eq!(l.hit(tab.x + 1.0, 0.0), Target::Tab(i));
                assert!(l.close_tab(i).is_none_or(|r| middle(r) == Target::CloseTab(i)));
            }
            assert_eq!(middle(l.button(0)), Target::Add);
            assert_eq!(middle(l.button(1)), Target::Menu);
            assert!(l.button(1).x + l.button(1).width <= width);
            assert_eq!(middle(l.search_button(0)), Target::CloseSearch);
            assert_eq!(middle(l.search_button(2)), Target::Older);
            assert_eq!(l.hit(width - 1.0, 600.0), Target::Scrollbar);
            assert_eq!(l.hit(20.0, 600.0), Target::Grid);
        }
    }

    #[test]
    fn dragging_the_scrollbar() {
        let mut l = layout(1, 1000.0);
        for offset in [0, 150, 300] {
            l.scroll.offset = offset;
            let thumb = l.thumb().unwrap();
            let y = thumb.y + 5.0;
            assert!(l.offset_at(y, l.grab(y)).abs_diff(offset) <= 1, "stays where it was grabbed");
        }
        assert_eq!(l.offset_at(-50.0, 0.0), 300);
        assert_eq!(l.offset_at(9999.0, 0.0), 0);
    }
}
