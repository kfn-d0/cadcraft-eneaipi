//! Pointer dwell timing, independent of the window and repaint rate.

use egui::Pos2;

use super::Handle;

pub(super) const DELAY: f64 = 0.4;
const SLOP: f32 = 3.0;

#[derive(Default)]
pub(super) struct GripHover {
    candidate: Option<((Handle, usize), Pos2, f64)>,
    pub open: bool,
}

impl GripHover {
    /// `blocked` includes commands, Escape, navigation and held pointer buttons. Once open,
    /// the caller may retain the candidate while the pointer travels into the menu.
    pub fn update(&mut self, grip: Option<(Handle, usize)>, time: f64, pointer: Option<Pos2>, blocked: bool) -> bool {
        let Some((g, p)) = grip.zip(pointer).filter(|_| !blocked) else {
            *self = Self::default();
            return false;
        };
        match self.candidate {
            Some((old, anchor, since)) if old == g && p.distance(anchor) <= SLOP => {
                self.open = time - since >= DELAY;
            }
            _ => {
                self.candidate = Some((g, p, time));
                self.open = false;
            }
        }
        self.open
    }

    pub fn anchor(&self) -> Option<Pos2> {
        self.candidate.map(|(_, p, _)| p)
    }

    pub fn remaining(&self, time: f64) -> Option<std::time::Duration> {
        self.candidate.map(|(_, _, since)| std::time::Duration::from_secs_f64((DELAY - (time - since)).max(0.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRIP: Option<(Handle, usize)> = Some((Handle(1), 0));

    #[test]
    fn resting_opens_only_after_the_delay() {
        let mut hover = GripHover::default();
        assert!(!hover.update(GRIP, 0.0, Some(Pos2::ZERO), false));
        assert!(!hover.update(GRIP, DELAY / 2.0, Some(Pos2::ZERO), false));
        assert!(hover.update(GRIP, DELAY * 1.1, Some(Pos2::ZERO), false));
    }

    #[test]
    fn moving_never_rests() {
        let mut hover = GripHover::default();
        for step in 0..20 {
            let p = Pos2::new(step as f32 * (SLOP + 1.0), 0.0);
            assert!(!hover.update(GRIP, f64::from(step) * DELAY / 2.0, Some(p), false));
        }
    }

    #[test]
    fn leaving_or_interrupting_closes_and_restarts_the_delay() {
        // No grip: pointer left (or the object became hidden). Blocked: a command started,
        // Escape was pressed, or the view/pointer buttons changed.
        for (grip, blocked) in [(None, false), (GRIP, true)] {
            let mut hover = GripHover::default();
            hover.update(GRIP, 0.0, Some(Pos2::ZERO), false);
            assert!(hover.update(GRIP, DELAY * 2.0, Some(Pos2::ZERO), false));
            assert!(!hover.update(grip, DELAY * 3.0, Some(Pos2::ZERO), blocked));
            assert!(!hover.update(GRIP, DELAY * 4.0, Some(Pos2::ZERO), false));
        }
    }
}
