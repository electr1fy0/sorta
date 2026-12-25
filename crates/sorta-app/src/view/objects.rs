//! Small drawn things for lists, in the style of the website: files that look like what they are, and an
//! object for each well-known folder. Files have colors of their own, the same in the light and dark looks.

use rune::{Color, Icon};
use sorta_core::i18n::tr;
use sorta_core::n;

/// One object, 28 points in a square.
macro_rules! object {
    ($name:ident, $id:literal, $view:literal, $($body:expr),+) => {
        pub static $name: Icon = Icon { name: $id, view: $view, body: concat!($($body),+) };
    };
}

/// A sheet of paper with a folded corner. Its edge shows on light and dark pages.
macro_rules! sheet {
    () => {
        r##"<path d="M5 4.500c0-1.400 1.100-2.500 2.500-2.500H17l6 6v15.500c0 1.400-1.100 2.500-2.500 2.500h-13c-1.400 0-2.500-1.100-2.500-2.500z" fill="#fbfaf7" stroke="#8b93a5" stroke-opacity=".55"/><path d="M17 2l6 6h-4c-1.100 0-2-.900-2-2z" fill="#d5d9e2"/>"##
    };
}

object!(
    PAGE,
    "sorta-file",
    28.0,
    sheet!(),
    r##"<path d="M9 12h10M9 16h10M9 20h6" fill="none" stroke="#b3b9c6" stroke-width="1.800" stroke-linecap="round"/>"##
);
object!(
    PDF,
    "sorta-file-pdf",
    28.0,
    sheet!(),
    r##"<rect x="8" y="10" width="9" height="5" rx="1.200" fill="#e5484d"/><path d="M9 18.500h10M9 22h7" fill="none" stroke="#b3b9c6" stroke-width="1.800" stroke-linecap="round"/>"##
);
object!(
    DOCUMENT,
    "sorta-file-document",
    28.0,
    sheet!(),
    r##"<path d="M9 11h7" fill="none" stroke="#1f6fe5" stroke-width="2.400" stroke-linecap="round"/><path d="M9 15.500h10M9 19h10M9 22.500h6" fill="none" stroke="#b3b9c6" stroke-width="1.600" stroke-linecap="round"/>"##
);
object!(
    TABLE,
    "sorta-file-table",
    28.0,
    sheet!(),
    r##"<rect x="8" y="11" width="12" height="11.500" rx="1.200" fill="#2f9e63"/><path d="M8 15h12M8 18.700h12M12.500 11v11.500" fill="none" stroke="#fbfaf7" stroke-width="1"/>"##
);
object!(
    CODE,
    "sorta-file-code",
    28.0,
    r##"<rect x="3" y="4" width="22" height="20" rx="3.500" fill="#2a2f3d" stroke="#8b93a5" stroke-opacity=".5"/>"##,
    r##"<path d="M11 11l-3.500 3 3.500 3M17 11l3.500 3-3.500 3" fill="none" stroke="#8dc0ff" stroke-width="1.800" stroke-linecap="round" stroke-linejoin="round"/>"##
);
object!(
    PICTURE,
    "sorta-file-picture",
    28.0,
    r##"<rect x="2.500" y="4" width="23" height="20" rx="2.500" fill="#fbfaf7" stroke="#8b93a5" stroke-opacity=".55"/><rect x="5" y="6.500" width="18" height="15" rx="1" fill="#9dc8ff"/>"##,
    r##"<circle cx="18" cy="11" r="2.200" fill="#ffd66b"/><path d="M5 21.500v-3l5-5.500 5 5.500 3-2.500 5 4.500v1z" fill="#3f8f6b"/>"##
);
object!(
    MUSIC,
    "sorta-file-music",
    28.0,
    r##"<rect x="2.500" y="4" width="23" height="20" rx="4" fill="#7a5af0"/>"##,
    r##"<path d="M7 12.500v3M10.500 9.500v9M14 7.500v13M17.500 10.500v7M21 12.500v3" fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round"/>"##
);
object!(
    FILM,
    "sorta-file-film",
    28.0,
    r##"<rect x="3" y="3.500" width="22" height="21" rx="3" fill="#33363f" stroke="#8b93a5" stroke-opacity=".5"/>"##,
    r##"<path d="M5 6h2v2.500H5zM5 11h2v2.500H5zM5 16h2v2.500H5zM5 20.500h2V22H5zM21 6h2v2.500h-2zM21 11h2v2.500h-2zM21 16h2v2.500h-2zM21 20.500h2V22h-2z" fill="#fff" fill-opacity=".8"/>"##,
    r##"<rect x="9" y="5.500" width="10" height="17" rx="1" fill="#f0a058"/><path d="M12 10.500v7l5.500-3.500z" fill="#fff"/>"##
);
object!(
    ARCHIVE,
    "sorta-file-archive",
    28.0,
    r##"<rect x="4" y="3" width="20" height="22" rx="3" fill="#e0b47a"/>"##,
    r##"<path d="M11.500 3h5v11h-5z" fill="#b98a4c"/><path d="M12 5h2v1.600h-2zM14 7.400h2V9h-2zM12 9.800h2v1.600h-2zM14 12.200h2v1.600h-2z" fill="#fff4dd"/>"##,
    r##"<rect x="11" y="14" width="6" height="7" rx="1.800" fill="#fff4dd" stroke="#8f6232" stroke-width=".800"/><rect x="13" y="17" width="2" height="2.500" rx=".700" fill="#8f6232"/>"##
);
object!(
    PROGRAM,
    "sorta-file-program",
    28.0,
    r##"<rect x="3" y="3" width="22" height="22" rx="5.500" fill="#2f74e8"/><path d="M4 8c.800-2.500 2.500-4 5-4h10c2.500 0 4.200 1.500 5 4" fill="none" stroke="#fff" stroke-opacity=".45"/>"##,
    r##"<path d="M14 8v9M10 13.500l4 4 4-4M9 21h10" fill="none" stroke="#fff" stroke-width="2.200" stroke-linecap="round" stroke-linejoin="round"/>"##
);

// A folder, for a line in a list that is one.
object!(
    FOLDER,
    "sorta-file-folder",
    28.0,
    r##"<path d="M3 7c0-1.700 1.300-3 3-3h5c1 0 1.800.400 2.400 1.100L15 7h7c1.700 0 3 1.300 3 3v10H3z" fill="#174a99"/><path d="M2.500 12c0-1.100.900-2 2-2h19c1.100 0 2 .900 2 2l-.700 9.500c-.100 1.400-1.200 2.500-2.700 2.500H5.900c-1.500 0-2.600-1.100-2.700-2.500z" fill="#4292f5"/>"##
);

// What happens to files, besides going into a folder.
object!(
    BIN,
    "sorta-bin",
    28.0,
    r##"<path d="M10.500 6V4.800c0-1 .800-1.800 1.800-1.800h3.400c1 0 1.800.800 1.800 1.800V6" fill="none" stroke="#8f96a8" stroke-width="1.800"/>"##,
    r##"<path d="M6 9h16l-1.200 14c-.100 1.400-1.300 2.500-2.700 2.500H9.900c-1.400 0-2.600-1.100-2.700-2.500z" fill="#8f96a8"/><path d="M11 12.500l.500 9.500M14 12.500V22M17 12.500l-.500 9.500" fill="none" stroke="#fbfaf7" stroke-width="1.500" stroke-linecap="round"/>"##,
    r##"<rect x="3.500" y="5.500" width="21" height="4" rx="1.800" fill="#b4bac8"/>"##
);
object!(
    TAG,
    "sorta-name-tag",
    28.0,
    r##"<path d="M3 8c0-1.400 1.100-2.500 2.500-2.500h12c.800 0 1.500.300 2 .900l5.700 6.300c.700.700.700 1.900 0 2.600l-5.700 6.300c-.500.600-1.200.900-2 .900h-12C4.100 22.500 3 21.400 3 20z" fill="#f0a030"/>"##,
    r##"<path d="M7 11.500h9M7 16.500h6" fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round"/><circle cx="20.500" cy="14" r="1.800" fill="#fff4dd"/>"##
);
// The objects of folders are outlines in the line of the kit's glyphs, and take the color of their line.
macro_rules! outline {
    ($name:ident, $id:literal, $body:literal) => {
        pub static $name: Icon = Icon {
            name: concat!("sorta-place-", $id),
            view: 16.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };
    };
}

outline!(PLAIN_FOLDER, "folder", r#"<path d="M1.5 3.5H6L7.5 5H14.5V13H1.5V3.5Z"/>"#);
outline!(TRAY, "downloads", r#"<path d="M8 1.5V8.5M5 5.8L8 8.8L11 5.8M1.5 9.5H5L6 11H10L11 9.5H14.5V14H1.5V9.5Z"/>"#);
outline!(SCREEN, "desktop", r#"<path d="M1.5 2.5H14.5V11.5H1.5V2.5ZM8 11.5V14M5 14.5H11"/>"#);
outline!(
    PAPERS,
    "documents",
    r#"<path d="M2.5 4.5H10.5V14.5H2.5V4.5ZM5.5 4.5V1.5H13.5V11.5H10.5M4.5 8H8.5M4.5 11H7"/>"#
);
outline!(
    PHOTO,
    "pictures",
    r#"<rect x="1.5" y="2.5" width="13" height="11" rx="1.5"/><circle cx="10.5" cy="6" r="1.3"/><path d="M2 12L6 8L9.5 11.5L11 10L13.5 12.5"/>"#
);
outline!(
    DISC,
    "music",
    r#"<circle cx="8" cy="8" r="6.5"/><circle cx="8" cy="8" r="2"/><path d="M4 7A4.2 4.2 0 0 1 7 4"/>"#
);
outline!(
    CLAPPER,
    "videos",
    r#"<path d="M1.5 6.5H14.5V14H1.5V6.5ZM1.5 6.5L1 3.8L13 1.2L13.6 3.9L1.5 6.5M4.5 3.1L6.5 5.4M9 2.1L11 4.4"/>"#
);
outline!(
    CAMERA,
    "camera",
    r#"<path d="M1.5 4.5H4.5L5.8 2.5H10.2L11.5 4.5H14.5V13.5H1.5V4.5Z"/><circle cx="8" cy="8.8" r="2.7"/>"#
);
outline!(
    BRIEFCASE,
    "work",
    r#"<rect x="1.5" y="4.5" width="13" height="9.5" rx="1.5"/><path d="M5.5 4.5V2.5H10.5V4.5M1.5 8.5H14.5M8 7.5V9.5"/>"#
);
outline!(CAP, "study", r#"<path d="M8 2.5L15 6L8 9.5L1 6L8 2.5ZM4 7.8V11.5C5 13 11 13 12 11.5V7.8M14.5 6.5V10.5"/>"#);
outline!(
    BOOK,
    "book",
    r#"<path d="M3 13V3C3 2.2 3.7 1.5 4.5 1.5H13V11.5H4.5C3.7 11.5 3 12.2 3 13C3 13.8 3.7 14.5 4.5 14.5H13V11.5"/>"#
);
outline!(
    CONSOLE,
    "code",
    r#"<rect x="1.5" y="2.5" width="13" height="11" rx="1.5"/><path d="M4 6L6.5 8L4 10M8.5 10.5H12"/>"#
);
outline!(
    FLASK,
    "lab",
    r#"<path d="M5.5 1.5H10.5M6.5 1.5V6L2.5 13C2.2 13.8 2.7 14.5 3.5 14.5H12.5C13.3 14.5 13.8 13.8 13.5 13L9.5 6V1.5M4.5 10H11.5"/>"#
);
outline!(
    NOTE,
    "money",
    r#"<rect x="1.5" y="4" width="13" height="8.5" rx="1"/><circle cx="8" cy="8.25" r="2"/><path d="M3.5 6.5H4.5M11.5 10H12.5"/>"#
);
outline!(
    GAMES,
    "games",
    r#"<path d="M4.5 4H11.5C13.5 4 14.6 6.2 14.9 9C15.2 11.4 14.5 12.7 13.3 12.7C12.1 12.7 11.5 11 10.3 11H5.7C4.5 11 3.9 12.7 2.7 12.7C1.5 12.7 0.8 11.4 1.1 9C1.4 6.2 2.5 4 4.5 4ZM5 6V9M3.5 7.5H6.5"/><circle cx="10.8" cy="6.8" r="1" fill="currentColor" stroke="none"/><circle cx="12" cy="8.5" r="1" fill="currentColor" stroke="none"/>"#
);
outline!(HOUSE, "home", r#"<path d="M1.5 7.5L8 1.5L14.5 7.5M3 6.5V14.5H13V6.5M6.5 14.5V10H9.5V14.5"/>"#);
outline!(
    BOX,
    "archive",
    r#"<rect x="1.5" y="2.5" width="13" height="3.5" rx="0.5"/><path d="M2.5 6V13.5H13.5V6M6 9H10"/>"#
);
outline!(
    GLOBE,
    "web",
    r#"<circle cx="8" cy="8" r="6.5"/><path d="M1.5 8H14.5M8 1.5C10 3.5 10.8 5.6 10.8 8C10.8 10.4 10 12.5 8 14.5C6 12.5 5.2 10.4 5.2 8C5.2 5.6 6 3.5 8 1.5Z"/>"#
);
outline!(
    WRENCH,
    "tools",
    r#"<path d="M10 1.8A3.8 3.8 0 0 0 6.5 7L1.8 11.7A1.7 1.7 0 0 0 4.3 14.2L9 9.5A3.8 3.8 0 0 0 14.2 6L11.8 8.2L9 7L7.8 4.2L10 1.8Z"/>"#
);
outline!(
    HEART,
    "heart",
    r#"<path d="M8 14C8 14 1.5 10.2 1.5 5.8C1.5 3.7 3 2.5 4.8 2.5C6.2 2.5 7.4 3.2 8 4.3C8.6 3.2 9.8 2.5 11.2 2.5C13 2.5 14.5 3.7 14.5 5.8C14.5 10.2 8 14 8 14Z"/>"#
);
outline!(
    STAR,
    "star",
    r#"<path d="M8 1.5L10 5.7L14.7 6.3L11.3 9.5L12.2 14.2L8 11.9L3.8 14.2L4.7 9.5L1.3 6.3L6 5.7L8 1.5Z"/>"#
);
outline!(
    PERSON,
    "person",
    r#"<circle cx="8" cy="5" r="3"/><path d="M2.5 14.5C2.5 11.2 5 9.8 8 9.8S13.5 11.2 13.5 14.5"/>"#
);
outline!(
    PEOPLE,
    "people",
    r#"<circle cx="6" cy="5.5" r="2.5"/><path d="M1.5 13.5C1.5 10.8 3.5 9.6 6 9.6S10.5 10.8 10.5 13.5M10.3 3.2A2.4 2.4 0 0 1 10.3 7.8M12 9.9C13.6 10.4 14.5 11.6 14.5 13.5"/>"#
);
outline!(MAIL, "mail", r#"<rect x="1.5" y="3" width="13" height="10" rx="1.5"/><path d="M2 4.5L8 9L14 4.5"/>"#);
outline!(
    CHAT,
    "chat",
    r#"<path d="M2.5 2.5H13.5C14 2.5 14.5 3 14.5 3.5V10.5C14.5 11 14 11.5 13.5 11.5H7L3.5 14.5V11.5H2.5C2 11.5 1.5 11 1.5 10.5V3.5C1.5 3 2 2.5 2.5 2.5Z"/>"#
);
outline!(PHONE, "phone", r#"<rect x="4" y="1.5" width="8" height="13" rx="1.8"/><path d="M7 12.3H9"/>"#);
outline!(
    CALENDAR,
    "calendar",
    r#"<rect x="2" y="3" width="12" height="11.5" rx="1.5"/><path d="M2 6.5H14M5 1.5V4M11 1.5V4"/>"#
);
outline!(CLOCK, "clock", r#"<circle cx="8" cy="8" r="6.5"/><path d="M8 4.5V8L10.5 9.5"/>"#);
outline!(
    CLOUD,
    "cloud",
    r#"<path d="M4.5 13H11.8C13.5 13 14.8 11.8 14.8 10.2C14.8 8.7 13.7 7.6 12.3 7.5C12 5.2 10.2 3.5 8 3.5C6.1 3.5 4.5 4.8 4.1 6.5C2.4 6.7 1.2 8 1.2 9.8C1.2 11.6 2.7 13 4.5 13Z"/>"#
);
outline!(
    LOCK,
    "lock",
    r#"<rect x="3" y="7" width="10" height="7.5" rx="1.5"/><path d="M5 7V4.5C5 2.8 6.3 1.5 8 1.5S11 2.8 11 4.5V7"/>"#
);
outline!(KEY, "key", r#"<circle cx="5" cy="11" r="3.2"/><path d="M7.3 8.7L14 2M11.5 4.5L13.5 6.5M9.5 6.5L11 8"/>"#);
outline!(CARD, "card", r#"<rect x="1.5" y="3.5" width="13" height="9" rx="1.5"/><path d="M1.5 6.5H14.5M4 10H7"/>"#);
outline!(
    RECEIPT,
    "receipt",
    r#"<path d="M3.5 1.5H12.5V14.5L11 13.4L9.5 14.5L8 13.4L6.5 14.5L5 13.4L3.5 14.5V1.5ZM6 5H10M6 8H10"/>"#
);
outline!(CHART, "chart", r#"<path d="M2 2V14H14M5 11V8M8.5 11V4.5M12 11V6.5"/>"#);
outline!(
    CART,
    "shopping",
    r#"<path d="M1 2H3L4.8 10.5H12.8L14.5 4.5H3.5"/><circle cx="5.8" cy="13.3" r="1"/><circle cx="11.8" cy="13.3" r="1"/>"#
);
outline!(
    GIFT,
    "gift",
    r#"<path d="M2.5 8V14.5H13.5V8M1.5 5H14.5V8H1.5V5ZM8 5V14.5M8 5C6 5 4.5 4.2 4.5 3S6.8 1.5 8 5C9.2 1.5 11.5 1.8 11.5 3S10 5 8 5"/>"#
);
outline!(PLANE, "travel", r#"<path d="M14.5 1.5L1.5 7L6.5 9.5L9 14.5L14.5 1.5ZM6.5 9.5L14.5 1.5"/>"#);
outline!(
    CAR,
    "car",
    r#"<path d="M2 12V8.5L3.5 4.5H12.5L14 8.5V12H2ZM2 8.5H14M4 12V13.5M12 12V13.5M4.5 10.3H5.5M10.5 10.3H11.5"/>"#
);
outline!(
    CUP,
    "food",
    r#"<path d="M2.5 6H11.5V10.5C11.5 12.7 9.7 14.5 7.5 14.5H6.5C4.3 14.5 2.5 12.7 2.5 10.5V6ZM11.5 7H12.5C13.6 7 14.5 7.9 14.5 9S13.6 11 12.5 11H11.3M5 1.5V3.5M8.5 1.5V3.5"/>"#
);
outline!(DUMBBELL, "fitness", r#"<path d="M4.5 4V12M11.5 4V12M2 6V10M14 6V10M4.5 8H11.5"/>"#);
outline!(MEDICAL, "health", r#"<path d="M6 1.5H10V6H14.5V10H10V14.5H6V10H1.5V6H6V1.5Z"/>"#);
outline!(LEAF, "nature", r#"<path d="M14 2C7 2 2.5 5 2.5 10C2.5 12 4 13.5 6 13.5C11 13.5 14 9 14 2ZM1.5 14.5L9 7"/>"#);
outline!(
    PAW,
    "pets",
    r#"<circle cx="3" cy="7" r="1.4"/><circle cx="6" cy="3.7" r="1.4"/><circle cx="10" cy="3.7" r="1.4"/><circle cx="13" cy="7" r="1.4"/><path d="M8 8C10 8 12 10.6 12 12.3C12 14.6 9.8 13.5 8 13.5S4 14.6 4 12.3C4 10.6 6 8 8 8Z"/>"#
);
outline!(
    PALETTE,
    "art",
    r#"<path d="M8 1.5C4.4 1.5 1.5 4.4 1.5 8S4.4 14.5 8 14.5C9.2 14.5 9.6 13.8 9.2 12.8C8.7 11.5 9.4 10.5 10.8 10.5H12C13.5 10.5 14.5 9.5 14.5 8C14.5 4.4 11.6 1.5 8 1.5Z"/><circle cx="5" cy="6" r="0.6"/><circle cx="8" cy="4.5" r="0.6"/><circle cx="11" cy="6" r="0.6"/><circle cx="4.8" cy="9.5" r="0.6"/>"#
);
outline!(
    PEN,
    "writing",
    r#"<path d="M2 14L3 10.5L11.5 2C12.2 1.3 13.3 1.3 14 2S14.7 3.8 14 4.5L5.5 13L2 14ZM10 3.5L12.5 6"/>"#
);
outline!(
    BULB,
    "ideas",
    r#"<path d="M5.8 11C5.8 9.5 3.5 8.5 3.5 5.9C3.5 3.5 5.5 1.5 8 1.5S12.5 3.5 12.5 5.9C12.5 8.5 10.2 9.5 10.2 11H5.8ZM6 13H10M7 14.8H9"/>"#
);
outline!(FLAG, "flag", r#"<path d="M3 14.5V2M3 2.5H13L10.5 5.8L13 9H3"/>"#);
outline!(BOOKMARK, "saved", r#"<path d="M4 1.5H12V14.5L8 11.5L4 14.5V1.5Z"/>"#);
outline!(
    DATABASE,
    "data",
    r#"<ellipse cx="8" cy="3.5" rx="5.5" ry="2"/><path d="M2.5 3.5V12.5C2.5 13.6 5 14.5 8 14.5S13.5 13.6 13.5 12.5V3.5M2.5 8C2.5 9.1 5 10 8 10S13.5 9.1 13.5 8"/>"#
);

/// What can be picked for a folder: the key that is saved, what it is called, how it looks, and the words that find
/// it in the search.
pub const CHOICES: &[(&str, &str, &Icon, &str)] = &[
    ("folder", n!("Folder"), &PLAIN_FOLDER, n!("folder, files, general")),
    ("downloads", n!("Downloads tray"), &TRAY, n!("downloads, inbox, installers")),
    ("desktop", n!("Screen"), &SCREEN, n!("desktop, computer, monitor")),
    ("documents", n!("Papers"), &PAPERS, n!("documents, papers, forms")),
    ("pictures", n!("Picture"), &PHOTO, n!("pictures, photos, images, screenshots")),
    ("music", n!("Record"), &DISC, n!("music, songs, audio")),
    ("videos", n!("Film"), &CLAPPER, n!("videos, movies, films")),
    ("camera", n!("Camera"), &CAMERA, n!("camera, photography, shoots")),
    ("work", n!("Briefcase"), &BRIEFCASE, n!("work, office, job, business")),
    ("study", n!("Graduation cap"), &CAP, n!("study, school, college, university")),
    ("book", n!("Book"), &BOOK, n!("books, reading, notes")),
    ("code", n!("Terminal"), &CONSOLE, n!("code, programming, projects, developer")),
    ("lab", n!("Flask"), &FLASK, n!("lab, science, research, experiments")),
    ("money", n!("Bank note"), &NOTE, n!("money, finance, cash, bank")),
    ("games", n!("Game controller"), &GAMES, n!("games, gaming, play")),
    ("home", n!("House"), &HOUSE, n!("home, house, family")),
    ("archive", n!("Box"), &BOX, n!("archive, backup, old, storage")),
    ("web", n!("Globe"), &GLOBE, n!("web, internet, sites, browser")),
    ("tools", n!("Wrench"), &WRENCH, n!("tools, utilities, settings, repair")),
    ("heart", n!("Heart"), &HEART, n!("heart, favorites, love")),
    ("star", n!("Star"), &STAR, n!("star, important, favorites")),
    ("person", n!("Person"), &PERSON, n!("person, personal, me, profile")),
    ("people", n!("People"), &PEOPLE, n!("people, team, friends, clients, family")),
    ("mail", n!("Envelope"), &MAIL, n!("mail, email, letters")),
    ("chat", n!("Speech bubble"), &CHAT, n!("chat, messages, talk")),
    ("phone", n!("Phone"), &PHONE, n!("phone, mobile, device")),
    ("calendar", n!("Calendar"), &CALENDAR, n!("calendar, events, dates, meetings")),
    ("clock", n!("Clock"), &CLOCK, n!("clock, time, later, history")),
    ("cloud", n!("Cloud"), &CLOUD, n!("cloud, sync, drive, online")),
    ("lock", n!("Lock"), &LOCK, n!("lock, private, secure, secret")),
    ("key", n!("Door key"), &KEY, n!("key, passwords, licenses, keys")),
    ("card", n!("Payment card"), &CARD, n!("card, bank, payments, credit")),
    ("receipt", n!("Receipt"), &RECEIPT, n!("receipts, invoices, bills, taxes")),
    ("chart", n!("Chart"), &CHART, n!("chart, reports, statistics, sales")),
    ("shopping", n!("Shopping cart"), &CART, n!("shopping, orders, store, purchases")),
    ("gift", n!("Gift"), &GIFT, n!("gift, birthday, presents, party")),
    ("travel", n!("Aeroplane"), &PLANE, n!("travel, trips, flights, holidays")),
    ("car", n!("Car"), &CAR, n!("car, vehicle, driving, insurance")),
    ("food", n!("Cup"), &CUP, n!("food, coffee, recipes, cooking")),
    ("fitness", n!("Dumbbell"), &DUMBBELL, n!("fitness, gym, sport, training")),
    ("health", n!("Medical cross"), &MEDICAL, n!("health, medical, doctor")),
    ("nature", n!("Leaf"), &LEAF, n!("nature, garden, plants, outdoors")),
    ("pets", n!("Paw"), &PAW, n!("pets, dog, cat, animals")),
    ("art", n!("Palette"), &PALETTE, n!("art, design, drawing, creative")),
    ("writing", n!("Pencil"), &PEN, n!("writing, drafts, journal, edit")),
    ("ideas", n!("Light bulb"), &BULB, n!("ideas, inspiration, tips")),
    ("flag", n!("Flag"), &FLAG, n!("flag, priority, todo, goals")),
    ("saved", n!("Bookmark"), &BOOKMARK, n!("bookmark, saved, later, reference")),
    ("data", n!("Database"), &DATABASE, n!("data, database, server, datasets")),
];

/// Whether an icon is found by what was typed, in the app's language or in English. Accents don't have to be typed.
pub fn found(typed: &str, called: &'static str, words: &'static str) -> bool {
    let plain = |text: &str| -> String {
        let bare = |c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'î' | 'ï' => 'i',
            'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        };
        text.to_lowercase().chars().map(bare).collect()
    };
    let all = plain(&[called, words, tr(called), tr(words)].join(", "));
    plain(typed).split_whitespace().all(|part| all.contains(part))
}

/// The line colors that can be picked for it. Without one, it is drawn like the other icons of the sidebar.
pub const COLORS: &[(&str, &str, u32)] = &[
    ("blue", n!("Blue"), 0x3b8bf0),
    ("green", n!("Green"), 0x2f9e63),
    ("orange", n!("Orange"), 0xe08a1e),
    ("red", n!("Red"), 0xe5484d),
    ("purple", n!("Purple"), 0x8a6cf5),
];

/// The picked color, if it is one that there is.
pub fn color(picked: Option<&str>) -> Option<Color> {
    let picked = picked?;
    COLORS.iter().find(|(key, ..)| *key == picked).map(|&(.., color)| Color::srgb(color))
}

/// The object of a folder: the one that was picked for it, or else the one that its name suggests.
pub fn of(name: &str, picked: Option<&str>) -> &'static Icon {
    let picked = picked.and_then(|picked| CHOICES.iter().find(|(key, ..)| *key == picked));
    picked.map_or_else(|| place(name), |&(_, _, icon, _)| icon)
}

/// The object of a folder, by the name that systems give it.
pub fn place(name: &str) -> &'static Icon {
    match name.to_lowercase().as_str() {
        "downloads" => &TRAY,
        "desktop" => &SCREEN,
        "documents" => &PAPERS,
        "pictures" | "photos" | "screenshots" => &PHOTO,
        "music" => &DISC,
        "movies" | "videos" => &CLAPPER,
        _ => &PLAIN_FOLDER,
    }
}

/// What a file with this ending, without its dot and in small letters, looks like.
pub fn file(ending: &str) -> &'static Icon {
    match ending {
        "app" | "dmg" | "pkg" | "exe" | "msi" | "deb" | "rpm" | "appimage" | "iso" | "apk" => &PROGRAM,
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "bmp" | "tif" | "tiff" | "svg" | "ico" | "avif"
        | "raw" | "dng" | "cr2" | "nef" | "arw" | "psd" | "ai" | "sketch" | "fig" => &PICTURE,
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "aiff" | "wma" => &MUSIC,
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "wmv" => &FILM,
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" => &ARCHIVE,
        "xls" | "xlsx" | "csv" | "tsv" | "numbers" | "ods" => &TABLE,
        "pdf" => &PDF,
        "doc" | "docx" | "txt" | "md" | "rtf" | "pages" | "odt" | "epub" | "ppt" | "pptx" | "key" => &DOCUMENT,
        "rs" | "js" | "ts" | "py" | "go" | "c" | "cpp" | "h" | "java" | "swift" | "sh" | "html" | "css" | "json"
        | "yaml" | "yml" | "toml" | "xml" | "sql" => &CODE,
        _ => &PAGE,
    }
}
