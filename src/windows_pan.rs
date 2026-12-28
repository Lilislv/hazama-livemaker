//! Win32 sends high-resolution wheels in fractions of a 120-unit detent.
use super::{App, View};
use hazama_livemaker::vm::PanSurface;

type Point = (i32, i32);
const DRAG_THRESHOLD: i32 = 5;
const PAGE_THRESHOLD: i32 = 46;

#[derive(Default)]
pub(super) struct PanInput {
    drag: Option<Drag>,
    manual: Option<PanSurface>,
    remainder: [i32; 2],
}

struct Drag {
    surface: PanSurface,
    start: Point,
    last: Point,
    moved: bool,
    paged: bool,
}

impl PanInput {
    pub(super) fn captured(&self) -> bool {
        self.drag.is_some()
    }
    pub(super) fn manual(&self) -> Option<PanSurface> {
        self.drag.as_ref().map(|d| d.surface).or(self.manual)
    }

    fn set_surface(&mut self, surface: PanSurface) {
        if self.manual != Some(surface) {
            self.remainder = [0; 2];
        }
        self.manual = Some(surface);
    }

    fn wheel(&mut self, surface: PanSurface, horizontal: bool, delta: i32) -> i32 {
        self.set_surface(surface);
        let unit = if surface == PanSurface::Thumbnails {
            1
        } else if horizontal {
            90
        } else {
            72
        };
        let fraction = &mut self.remainder[usize::from(horizontal)];
        *fraction += delta * unit;
        let steps = *fraction / 120;
        *fraction %= 120;
        steps
    }
}

impl App {
    fn pan_target(&self) -> Option<PanSurface> {
        if self.transition.is_some() || self.error.is_some() {
            return None;
        }
        self.title.vm.pan_surface().filter(|s| {
            *s == PanSurface::History || matches!(self.view, View::Menu | View::Navigator)
        })
    }

    pub(super) fn begin_pan(&mut self, p: Point) -> bool {
        let Some(surface) = self.pan_target() else {
            return false;
        };
        // Actual mouse-down handlers (e.g. movable pieces) take precedence.
        self.pan.drag = Some(Drag {
            surface,
            start: p,
            last: p,
            moved: false,
            paged: false,
        });
        true
    }

    fn pan_content(&mut self, surface: PanSurface, (dx, dy): Point) -> Result<(), String> {
        if self.pan_target() != Some(surface) {
            return Ok(());
        }
        if surface == PanSurface::Thumbnails {
            let right = if dx != 0 { dx > 0 } else { dy > 0 };
            let names = if right {
                ["サムネイル矢印右", "サムネイル矢印下"]
            } else {
                ["サムネイル矢印左", "サムネイル矢印上"]
            };
            if let Some(action) = names.into_iter().find_map(|name| self.title.button(name)) {
                self.title.run_hover(&action, true)?;
                self.title.run_click(&action)?;
            }
        } else {
            self.title.vm.pan_by(surface, dx, dy)?;
        }
        self.stale = true;
        Ok(())
    }

    /// The starting point stays fixed until the threshold is crossed, so a
    /// small wobble over a scenario or a toolbar button remains an ordinary click.
    pub(super) fn drag_pan(&mut self, p: Point) -> Result<bool, String> {
        let Some(drag) = self.pan.drag.as_mut() else {
            return Ok(false);
        };
        let sx = drag.start.0 - p.0;
        let sy = drag.start.1 - p.1;
        if !drag.moved && sx.abs().max(sy.abs()) < DRAG_THRESHOLD {
            return Ok(false);
        }
        let first = !drag.moved;
        drag.moved = true;
        let surface = drag.surface;
        let delta = if surface == PanSurface::Thumbnails {
            if drag.paged || sx.abs().max(sy.abs()) < PAGE_THRESHOLD {
                return Ok(true);
            }
            drag.paged = true;
            if sx.abs() > sy.abs() {
                (sx, 0)
            } else {
                (0, sy)
            }
        } else {
            (drag.last.0 - p.0, drag.last.1 - p.1)
        };
        drag.last = p;
        if first || surface == PanSurface::Thumbnails {
            self.pan.set_surface(surface);
            self.hover(None)?;
        }
        if delta != (0, 0) {
            self.pan_content(surface, delta)?;
        }
        Ok(true)
    }

    pub(super) fn finish_pan(&mut self, p: Option<Point>) -> Result<bool, String> {
        if let Some(p) = p {
            self.drag_pan(p)?;
        }
        Ok(self.pan.drag.take().is_some_and(|d| d.moved || p.is_none()))
    }

    pub(super) fn wheel_pan(&mut self, horizontal: bool, delta: i32) -> Result<bool, String> {
        let Some(surface) = self.pan_target() else {
            return Ok(false);
        };
        let steps = self.pan.wheel(surface, horizontal, delta);
        if steps != 0 {
            self.hover(None)?;
            self.pan_content(surface, if horizontal { (steps, 0) } else { (0, steps) })?;
            if let Some(d) = &mut self.pan.drag {
                d.moved = true;
                d.paged = surface == PanSurface::Thumbnails;
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_wheel_steps_preserve_distance_and_independent_axes() {
        let mut pan = PanInput::default();
        let s = PanSurface::Navigator;
        for delta in [1, 3, 15, 30, 40, 120] {
            let mut distance = [0, 0];
            for _ in 0..120 / delta {
                distance[0] += pan.wheel(s, true, delta);
                distance[1] += pan.wheel(s, false, -delta);
            }
            assert_eq!(distance, [90, -72]);
        }
        assert_eq!(pan.wheel(PanSurface::Thumbnails, false, 60), 0);
        assert_eq!(pan.wheel(PanSurface::Thumbnails, false, 60), 1);
    }
}
