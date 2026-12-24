//! The screens and windows of a desktop the system can list: which screen is
//! number 1, which windows are offered to the user and how they are named.
//!
//! What gives the screens and windows is an argument ([`Desktop`]), so all of
//! this runs on every system with a desktop made up for a test. The real one
//! is in [`super::real`], for Windows only.

use super::report::plain;
use super::{RawImage, ScreenSource, WindowChoice};

/// A window smaller than this on a side is not offered.
const SMALLEST_SIDE: u32 = 50;

/// A screen as the system gives it.
pub(super) trait ShownScreen {
    /// Whether it is the main one; `None` when the system does not say.
    fn main_screen(&self) -> Option<bool>;
    /// A picture of it.
    fn picture(&self) -> Result<RawImage, String>;
}

/// A window as the system gives it. `None` where the system does not say.
pub(super) trait ShownWindow {
    fn number(&self) -> Option<u32>;
    fn hidden(&self) -> Option<bool>;
    fn name(&self) -> Option<String>;
    fn wide(&self) -> Option<u32>;
    fn high(&self) -> Option<u32>;
    fn program(&self) -> Option<String>;
    fn picture(&self) -> Result<RawImage, String>;
}

/// What lists the screens and windows.
pub(super) trait Desktop: Send + Sync {
    type Screen: ShownScreen;
    type Window: ShownWindow;
    fn screens(&self) -> Result<Vec<Self::Screen>, String>;
    fn windows(&self) -> Result<Vec<Self::Window>, String>;
}

/// The system's answer, with a failure as its own words.
pub(super) fn words<T>(r: Result<T, impl std::fmt::Display>) -> Result<T, String> {
    r.map_err(|e| e.to_string())
}

/// A picture as the capture gives it.
pub(super) fn raw(img: image::RgbaImage) -> RawImage {
    RawImage {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    }
}

/// Text from the system made safe to show: one line, cut and escaped.
fn shown(s: &str, max: usize) -> String {
    let p = plain(s, max);
    crate::extras::escape_for_display(&p)
}

/// The screens and windows of a desktop.
pub(super) struct Screens<D>(pub D);

impl<D: Desktop> ScreenSource for Screens<D> {
    fn screen_count(&self) -> Result<u32, String> {
        let n = self.0.screens()?.len();
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }

    fn capture_screen(&self, n: u32) -> Result<RawImage, String> {
        let mut screens = self.0.screens()?;
        // Screen 1 is the main one, then the others in the system's order.
        screens.sort_by_key(|m| !m.main_screen().unwrap_or(false));
        screens
            .get((n as usize).saturating_sub(1))
            .ok_or_else(|| format!("there is no screen {n}"))?
            .picture()
    }

    fn windows(&self) -> Result<Vec<WindowChoice>, String> {
        let mut out = Vec::new();
        for w in self.0.windows()? {
            if w.hidden().unwrap_or(true) {
                continue;
            }
            let (Some(id), Some(title)) = (w.number(), w.name()) else {
                continue;
            };
            if w.wide().unwrap_or(0) < SMALLEST_SIDE || w.high().unwrap_or(0) < SMALLEST_SIDE {
                continue;
            }
            out.push(WindowChoice {
                id,
                title: shown(&title, 120),
                app: shown(&w.program().unwrap_or_default(), 60),
            });
        }
        out.sort_by(|a, b| a.app.cmp(&b.app).then_with(|| a.title.cmp(&b.title)));
        Ok(out)
    }

    fn capture_window(&self, id: u32) -> Result<RawImage, String> {
        self.0
            .windows()?
            .into_iter()
            .find(|w| w.number() == Some(id))
            .ok_or_else(|| "that window is gone".to_owned())?
            .picture()
    }
}

#[cfg(test)]
mod tests;
