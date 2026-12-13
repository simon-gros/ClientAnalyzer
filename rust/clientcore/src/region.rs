//! Anchored capture regions (port of screen-watcher's `Region`).
//!
//! A region is an offset from one anchor of the game window's client area
//! plus a fixed size, so it follows panels that are pinned to an edge when
//! the window is resized. Negative dx/dy on a right/bottom anchor measure
//! inward from that edge.

use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    TopCenter,
    BottomCenter,
    Center,
}

/// Client-relative rectangle in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Cell grid inside a region, relative to the region's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct Grid {
    pub x0: i32,
    pub y0: i32,
    pub cell_w: i32,
    pub cell_h: i32,
    pub cols: i32,
    pub rows: i32,
}

impl Grid {
    pub fn cells(&self) -> usize {
        (self.cols.max(0) * self.rows.max(0)) as usize
    }

    /// Cell `i` (row-major) relative to the region's top-left.
    pub fn cell(&self, i: usize) -> Rect {
        let (c, r) = (i as i32 % self.cols, i as i32 / self.cols);
        Rect { x: self.x0 + c * self.cell_w, y: self.y0 + r * self.cell_h, w: self.cell_w, h: self.cell_h }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct RegionSpec {
    #[serde(default)]
    pub anchor: Anchor,
    pub dx: i32,
    pub dy: i32,
    pub w: i32,
    pub h: i32,
    #[serde(default)]
    pub grid: Option<Grid>,
    /// Drop a grid read when any slot's frame lines are hidden (tooltip or
    /// interface on top). Needs a slot style with visible frame lines.
    #[serde(default)]
    pub slot_guard: bool,
    /// false = these offsets were not measured for the profile's client
    /// layout; rules using the region stay off unless explicitly allowed.
    #[serde(default = "yes")]
    pub calibrated: bool,
    /// How the region is read: "pixels" (default), "lines" (chat-like text,
    /// deduplicated across polls) or "text" (a readout OCR'd every poll).
    /// Normally inferred from the rules that use it.
    #[serde(default)]
    pub read: Option<String>,
    /// Follow the panel when the player moves it: "grid" (slot grid, needs
    /// `grid`) or "chat" (timestamped lines, needs a line-read region).
    #[serde(default)]
    pub locate: Option<String>,
}

fn yes() -> bool {
    true
}

fn floor_div(a: i32, b: i32) -> i32 {
    a.div_euclid(b)
}

/// Absolute client-relative box for a window of `win_w` x `win_h`, clamped
/// in-bounds - identical to screen-watcher, including floor division.
pub fn resolve(r: &RegionSpec, win_w: i32, win_h: i32) -> Rect {
    use Anchor::*;
    let y = match r.anchor {
        TopLeft | TopRight | TopCenter => r.dy,
        BottomLeft | BottomRight | BottomCenter => win_h + r.dy - r.h,
        Center => floor_div(win_h - r.h, 2) + r.dy,
    };
    let x = match r.anchor {
        TopLeft | BottomLeft => r.dx,
        TopRight | BottomRight => win_w + r.dx - r.w,
        TopCenter | BottomCenter | Center => floor_div(win_w - r.w, 2) + r.dx,
    };
    let w = r.w.min(win_w).max(1);
    let h = r.h.min(win_h).max(1);
    Rect { x: x.min(win_w - w).max(0), y: y.min(win_h - h).max(0), w, h }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg(anchor: Anchor, dx: i32, dy: i32, w: i32, h: i32) -> RegionSpec {
        RegionSpec { anchor, dx, dy, w, h, grid: None, slot_guard: false, calibrated: true, read: None, locate: None }
    }

    #[test]
    fn matches_screen_watcher_resolve() {
        use Anchor::*;
        // Hand-worked from screen-watcher's formula for its thieving regions.
        assert_eq!(resolve(&reg(BottomLeft, 5, -36, 600, 650), 3840, 2058), Rect { x: 5, y: 1372, w: 600, h: 650 });
        assert_eq!(resolve(&reg(BottomRight, -13, -38, 330, 560), 3840, 2058), Rect { x: 3497, y: 1460, w: 330, h: 560 });
        assert_eq!(resolve(&reg(BottomCenter, -29, -132, 825, 60), 3840, 2058), Rect { x: 1478, y: 1866, w: 825, h: 60 });
        assert_eq!(resolve(&reg(TopCenter, 0, 4, 110, 92), 3840, 2058), Rect { x: 1865, y: 4, w: 110, h: 92 });
    }

    #[test]
    fn clamps_and_floors() {
        use Anchor::*;
        assert_eq!(resolve(&reg(TopLeft, 50, 50, 900, 900), 800, 600), Rect { x: 0, y: 0, w: 800, h: 600 });
        assert_eq!(resolve(&reg(TopLeft, 790, 590, 20, 20), 800, 600), Rect { x: 780, y: 580, w: 20, h: 20 });
        assert_eq!(resolve(&reg(Center, -3, 0, 10, 10), 101, 101), Rect { x: 42, y: 45, w: 10, h: 10 });
    }

    #[test]
    fn grid_cells() {
        let g = Grid { x0: 11, y0: 10, cell_w: 86, cell_h: 63, cols: 4, rows: 7 };
        assert_eq!(g.cells(), 28);
        assert_eq!(g.cell(5), Rect { x: 11 + 86, y: 10 + 63, w: 86, h: 63 });
    }
}
