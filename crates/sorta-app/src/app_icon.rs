//! Which of its icons Sorta shows while it runs: in the Dock on a Mac, and on its windows and the taskbar on Windows.
//! The one that Finder and Explorer show is part of the installed program and stays as it is.

use rune::{AppIcon, Icon};
use sorta_core::n;

/// An icon that can be picked: the key that is saved, what it is called, and how it looks.
pub struct Choice {
    pub key: &'static str,
    pub name: &'static str,
    pub drawing: Icon,
    /// None for the one that Sorta is installed with.
    picture: Option<&'static [u8]>,
}

#[cfg(target_os = "macos")]
macro_rules! picture {
    ($key:literal) => {
        include_bytes!(concat!("../../../assets/icons/", $key, "-mac.png"))
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! picture {
    ($key:literal) => {
        include_bytes!(concat!("../../../assets/icons/", $key, "-window.png"))
    };
}

macro_rules! choice {
    ($key:literal, $name:expr) => {
        Choice {
            key: $key,
            name: $name,
            drawing: Icon {
                name: concat!("sorta-app-", $key),
                view: 1024.0,
                body: include_str!(concat!("../../../assets/icons/", $key, ".svg")),
            },
            picture: Some(picture!($key)),
        }
    };
}

pub static CHOICES: [Choice; 5] = [
    Choice {
        key: "blue",
        name: n!("Blue icon"),
        drawing: Icon { name: "sorta-app-blue", view: 1024.0, body: include_str!("../../../assets/icon.svg") },
        picture: None,
    },
    choice!("dark", n!("Dark icon")),
    choice!("paper", n!("Paper icon")),
    choice!("colorful", n!("Colorful icon")),
    choice!("manila", n!("Manila icon")),
];

/// The picked icon, or the one that Sorta is installed with.
pub fn of(picked: Option<&str>) -> &'static Choice {
    CHOICES.iter().find(|choice| Some(choice.key) == picked).unwrap_or(&CHOICES[0])
}

/// Linux takes the icon from the installed program, whatever a window says. Pictures of the app show the choice.
pub fn is_offered() -> bool {
    cfg!(any(target_os = "macos", windows, test)) || rune::is_headless()
}

/// Shows the picked icon. On Windows only the windows that open after this have it.
pub fn show(picked: Option<&str>) {
    let icon = of(picked).picture.map_or(AppIcon::Bundle, |picture| AppIcon::Image(picture.to_vec()));
    rune::set_app_icon_choice(icon).ok();
}

/// Shows it again after the app has come back to the Dock, which starts over with the installed one.
pub fn show_again(picked: Option<String>) {
    if !cfg!(target_os = "macos") || picked.is_none() {
        return;
    }
    // The Dock takes a moment to put the app there, and ignores what it is told before that.
    std::thread::spawn(move || {
        for wait in [100, 400, 1000] {
            std::thread::sleep(std::time::Duration::from_millis(wait));
            show(picked.as_deref());
        }
    });
}
