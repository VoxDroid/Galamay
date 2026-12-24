//! A desktop made up for the tests: which screen is number 1, which windows
//! are offered and how they are named, and what is said when something fails.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

#[derive(Clone)]
struct Glass {
    main: Option<bool>,
    colour: u8,
}

impl ShownScreen for Glass {
    fn main_screen(&self) -> Option<bool> {
        self.main
    }
    fn picture(&self) -> Result<RawImage, String> {
        Ok(one_pixel(self.colour))
    }
}

#[derive(Clone)]
struct Pane {
    number: Option<u32>,
    hidden: Option<bool>,
    name: Option<&'static str>,
    wide: Option<u32>,
    high: Option<u32>,
    program: Option<&'static str>,
}

impl ShownWindow for Pane {
    fn number(&self) -> Option<u32> {
        self.number
    }
    fn hidden(&self) -> Option<bool> {
        self.hidden
    }
    fn name(&self) -> Option<String> {
        self.name.map(str::to_owned)
    }
    fn wide(&self) -> Option<u32> {
        self.wide
    }
    fn high(&self) -> Option<u32> {
        self.high
    }
    fn program(&self) -> Option<String> {
        self.program.map(str::to_owned)
    }
    fn picture(&self) -> Result<RawImage, String> {
        Ok(one_pixel(u8::try_from(self.number.unwrap_or(0)).unwrap()))
    }
}

fn one_pixel(colour: u8) -> RawImage {
    RawImage {
        width: 1,
        height: 1,
        rgba: vec![colour, 0, 0, 255],
    }
}

/// `None` is a system that cannot list them.
struct Made {
    screens: Option<Vec<Glass>>,
    windows: Option<Vec<Pane>>,
}

impl Desktop for Made {
    type Screen = Glass;
    type Window = Pane;

    fn screens(&self) -> Result<Vec<Glass>, String> {
        words(self.screens.clone().ok_or("no screens to list"))
    }
    fn windows(&self) -> Result<Vec<Pane>, String> {
        words(self.windows.clone().ok_or("no windows to list"))
    }
}

fn pane(number: u32, program: &'static str, name: &'static str) -> Pane {
    Pane {
        number: Some(number),
        hidden: Some(false),
        name: Some(name),
        wide: Some(800),
        high: Some(600),
        program: Some(program),
    }
}

fn desktop(screens: Vec<Glass>, windows: Vec<Pane>) -> Screens<Made> {
    Screens(Made {
        screens: Some(screens),
        windows: Some(windows),
    })
}

#[test]
fn screen_one_is_the_main_one_and_the_others_keep_their_order() {
    let glass = |main, colour| Glass { main, colour };
    let d = desktop(
        vec![
            glass(Some(false), 1),
            glass(None, 2),
            glass(Some(true), 3),
            glass(Some(false), 4),
        ],
        Vec::new(),
    );
    assert_eq!(d.screen_count(), Ok(4));
    let colour = |n| d.capture_screen(n).unwrap().rgba[0];
    assert_eq!([colour(1), colour(2), colour(3), colour(4)], [3, 1, 2, 4]);
    assert_eq!(d.capture_screen(5).unwrap_err(), "there is no screen 5");
}

#[test]
fn only_windows_that_can_be_seen_are_offered_by_program_then_title() {
    let with = |change: fn(&mut Pane)| {
        let mut p = pane(90, "other", "left out");
        change(&mut p);
        p
    };
    let d = desktop(
        Vec::new(),
        vec![
            pane(2, "editor", "b.txt"),
            pane(1, "editor", "a.txt"),
            pane(3, "browser", "Bank\u{202e}\nsecond line"),
            with(|p| p.hidden = Some(true)),
            with(|p| p.hidden = None),
            with(|p| p.number = None),
            with(|p| p.name = None),
            with(|p| p.wide = Some(49)),
            with(|p| p.high = Some(49)),
            with(|p| p.wide = None),
            with(|p| p.high = None),
            Pane {
                number: Some(4),
                wide: Some(50),
                high: Some(50),
                program: None,
                ..pane(4, "", "no program")
            },
        ],
    );
    let listed: Vec<(u32, String, String)> = d
        .windows()
        .unwrap()
        .into_iter()
        .map(|w| (w.id, w.app, w.title))
        .collect();
    assert_eq!(
        listed,
        [
            (4, String::new(), "no program".to_owned()),
            (3, "browser".to_owned(), "Bank".to_owned()),
            (1, "editor".to_owned(), "a.txt".to_owned()),
            (2, "editor".to_owned(), "b.txt".to_owned()),
        ]
    );
    assert_eq!(d.capture_window(2).unwrap().rgba[0], 2);
    assert_eq!(d.capture_window(91).unwrap_err(), "that window is gone");
}

#[test]
fn a_system_that_cannot_list_says_why() {
    let d = Screens(Made {
        screens: None,
        windows: None,
    });
    assert_eq!(d.screen_count(), Err("no screens to list".to_owned()));
    assert_eq!(d.capture_screen(1).unwrap_err(), "no screens to list");
    assert_eq!(d.windows().unwrap_err(), "no windows to list");
    assert_eq!(d.capture_window(1).unwrap_err(), "no windows to list");
}

#[test]
fn a_captured_picture_keeps_its_size_and_pixels() {
    let mut img = image::RgbaImage::new(3, 2);
    img.put_pixel(2, 1, image::Rgba([9, 8, 7, 6]));
    let r = raw(img);
    assert_eq!((r.width, r.height, r.rgba.len()), (3, 2, 24));
    assert_eq!(&r.rgba[20..], &[9, 8, 7, 6]);
}
