//! Small drawn things for lists, in the style of the website: files that look like what they are, and an
//! object for each well-known folder. They have colors of their own, the same in the light and dark looks.

use rune::Icon;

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
object!(
    TRAY,
    "sorta-place-downloads",
    16.0,
    r##"<path d="M1.500 9h3.800l1 1.800h3.400l1-1.800h3.800v4c0 .800-.700 1.500-1.500 1.500H3c-.800 0-1.500-.700-1.500-1.500z" fill="#2f74e8"/>"##,
    r##"<path d="M8 1v6.500M5.200 5L8 7.800 10.800 5" fill="none" stroke="#5aa9ff" stroke-width="1.700" stroke-linecap="round" stroke-linejoin="round"/>"##
);
object!(
    LAMP,
    "sorta-place-desktop",
    16.0,
    r##"<path d="M3 14.500h7" stroke="#8f96a8" stroke-width="1.600" stroke-linecap="round"/><path d="M6.500 14L4 9l4.500-5" fill="none" stroke="#8f96a8" stroke-width="1.400" stroke-linecap="round" stroke-linejoin="round"/>"##,
    r##"<path d="M7.500 3.500l3-2.200c2.300.200 3.800 1.700 4.300 4.200l-2.300 3z" fill="#f0a030"/><circle cx="13" cy="8.800" r="1.400" fill="#ffd66b"/>"##
);
object!(
    PAPERS,
    "sorta-place-documents",
    16.0,
    r##"<rect x="5" y="1.500" width="9" height="11.500" rx="1.500" fill="#9fb4d6" transform="rotate(8 9 7)"/><rect x="2.500" y="2.500" width="9.500" height="12" rx="1.500" fill="#fbfaf7" stroke="#8b93a5" stroke-width=".800"/>"##,
    r##"<path d="M4.500 6h5.500M4.500 8.700h5.500M4.500 11.400h3.500" stroke="#8b93a5" stroke-width="1.100" stroke-linecap="round"/>"##
);
object!(
    PHOTO,
    "sorta-place-pictures",
    16.0,
    r##"<rect x="1.500" y="2.500" width="13" height="11" rx="1.800" fill="#fbfaf7" stroke="#8b93a5" stroke-width=".800"/><rect x="3" y="4" width="10" height="8" rx=".600" fill="#9dc8ff"/><circle cx="10.300" cy="6.300" r="1.300" fill="#ffd66b"/><path d="M3 12v-1.500L6 7.500l3 3 1.500-1.200L13 11.500v.500z" fill="#3f8f6b"/>"##
);
object!(
    DISC,
    "sorta-place-music",
    16.0,
    r##"<circle cx="8" cy="8" r="6.800" fill="#7a5af0"/><path d="M4 6.500a4.500 4.500 0 0 1 2.500-2.500" fill="none" stroke="#fff" stroke-opacity=".6" stroke-linecap="round"/><circle cx="8" cy="8" r="2.200" fill="#fbfaf7"/><circle cx="8" cy="8" r=".800" fill="#7a5af0"/>"##
);
object!(
    CLAPPER,
    "sorta-place-videos",
    16.0,
    r##"<rect x="1.500" y="6.500" width="13" height="8" rx="1.500" fill="#4a4f5e"/><path d="M1.500 5.500l12-3.500.800 2.700-12 3.500z" fill="#4a4f5e"/><path d="M4 4.800l2.500 1.500M7.500 3.800L10 5.300M11 2.800l2.500 1.500" stroke="#fff" stroke-width="1.100"/><path d="M6.500 8.500v4l3.500-2z" fill="#f0a058"/>"##
);
object!(
    SMALL_FOLDER,
    "sorta-place-folder",
    16.0,
    r##"<path d="M1.500 4c0-.900.700-1.600 1.600-1.600h3c.500 0 1 .200 1.300.600l1 1.100h4.500c.900 0 1.600.700 1.600 1.600V12h-13z" fill="#174a99"/><path d="M1.200 7c0-.600.500-1 1-1h11.600c.600 0 1 .400 1 1l-.4 5.500c-.100.800-.700 1.400-1.500 1.400H3.100c-.800 0-1.400-.600-1.500-1.400z" fill="#4292f5"/>"##
);

object!(
    GREEN,
    "sorta-place-folder-green",
    16.0,
    r##"<path d="M1.500 4c0-.900.700-1.600 1.600-1.600h3c.500 0 1 .200 1.300.600l1 1.100h4.500c.900 0 1.600.700 1.600 1.600V12h-13z" fill="#1f6b43"/><path d="M1.200 7c0-.600.500-1 1-1h11.600c.600 0 1 .400 1 1l-.4 5.500c-.100.800-.700 1.400-1.500 1.400H3.100c-.800 0-1.400-.600-1.500-1.400z" fill="#3fae72"/>"##
);
object!(
    ORANGE,
    "sorta-place-folder-orange",
    16.0,
    r##"<path d="M1.500 4c0-.900.700-1.600 1.600-1.600h3c.500 0 1 .200 1.300.600l1 1.100h4.500c.900 0 1.600.700 1.600 1.600V12h-13z" fill="#a5601a"/><path d="M1.200 7c0-.600.500-1 1-1h11.600c.600 0 1 .400 1 1l-.4 5.500c-.100.800-.700 1.400-1.500 1.400H3.100c-.800 0-1.400-.600-1.500-1.400z" fill="#f0a030"/>"##
);
object!(
    RED,
    "sorta-place-folder-red",
    16.0,
    r##"<path d="M1.500 4c0-.900.700-1.600 1.600-1.600h3c.500 0 1 .200 1.300.600l1 1.100h4.500c.900 0 1.600.700 1.600 1.600V12h-13z" fill="#9c2f33"/><path d="M1.200 7c0-.600.500-1 1-1h11.600c.600 0 1 .400 1 1l-.4 5.500c-.100.800-.700 1.400-1.500 1.400H3.100c-.800 0-1.400-.600-1.500-1.400z" fill="#ec6064"/>"##
);
object!(
    PURPLE,
    "sorta-place-folder-purple",
    16.0,
    r##"<path d="M1.500 4c0-.900.700-1.600 1.600-1.600h3c.500 0 1 .200 1.300.600l1 1.100h4.500c.900 0 1.600.700 1.600 1.600V12h-13z" fill="#4c35a8"/><path d="M1.200 7c0-.600.500-1 1-1h11.600c.600 0 1 .400 1 1l-.4 5.500c-.100.800-.700 1.400-1.500 1.400H3.100c-.800 0-1.400-.600-1.500-1.400z" fill="#8a6cf5"/>"##
);
object!(
    BRIEFCASE,
    "sorta-place-work",
    16.0,
    r##"<path d="M5.500 4.500V3c0-.600.400-1 1-1h3c.600 0 1 .400 1 1v1.500" fill="none" stroke="#8f6232" stroke-width="1.400"/><rect x="1.500" y="4.500" width="13" height="9.500" rx="1.800" fill="#c98b4b"/><path d="M1.500 8.500h13" stroke="#8f6232" stroke-width="1"/><rect x="6.800" y="7.300" width="2.400" height="2.600" rx=".600" fill="#fff4dd"/>"##
);
object!(
    BOOK,
    "sorta-place-book",
    16.0,
    r##"<path d="M3 2.800c0-.700.600-1.300 1.300-1.300H13v11.200H4.300c-.7 0-1.3.6-1.3 1.300z" fill="#2f74e8"/><path d="M3 14c0-.700.600-1.300 1.300-1.300H13v1.800H4.300c-.7 0-1.3-.200-1.3-.5z" fill="#fbfaf7" stroke="#8b93a5" stroke-width=".600"/><path d="M5.800 4.800h4.500" stroke="#fff" stroke-width="1.200" stroke-linecap="round"/>"##
);
object!(
    CAP,
    "sorta-place-study",
    16.0,
    r##"<path d="M8 2.500L15.500 6 8 9.500.500 6z" fill="#8b93a5"/><path d="M4 8.300V11c0 1.200 1.800 2.200 4 2.200s4-1 4-2.200V8.300L8 10.2z" fill="#6b7385"/><path d="M13.5 7v4" stroke="#f0a030" stroke-width="1.100" stroke-linecap="round"/>"##
);
object!(
    CONSOLE,
    "sorta-place-code",
    16.0,
    r##"<rect x="1" y="2.500" width="14" height="11" rx="2.500" fill="#2a2f3d" stroke="#8b93a5" stroke-opacity=".6" stroke-width=".800"/><path d="M4 6l2.500 2L4 10M8.500 10.500H12" fill="none" stroke="#8dc0ff" stroke-width="1.400" stroke-linecap="round" stroke-linejoin="round"/>"##
);
object!(
    FLASK,
    "sorta-place-lab",
    16.0,
    r##"<path d="M5.500 1.800h5M6.500 2v4L2.800 12.500c-.6 1 .100 2 1.200 2h8c1.100 0 1.800-1 1.200-2L9.500 6V2" fill="none" stroke="#9fb4d6" stroke-width="1.200" stroke-linecap="round" stroke-linejoin="round"/><path d="M5 9.500h6l1.900 3.300c.300.600-.100 1.100-.7 1.100H3.800c-.6 0-1-.500-.7-1.100z" fill="#3fae72"/>"##
);
object!(
    HEART,
    "sorta-place-heart",
    16.0,
    r##"<path d="M8 14S1.500 10.200 1.500 5.800C1.500 3.700 3 2.300 4.900 2.300c1.300 0 2.500.7 3.100 1.800.600-1.100 1.800-1.800 3.100-1.800 1.900 0 3.400 1.400 3.4 3.5C14.500 10.200 8 14 8 14z" fill="#ec6064"/>"##
);
object!(
    STAR,
    "sorta-place-star",
    16.0,
    r##"<path d="M8 1.300l2 4.300 4.700.6-3.4 3.200.9 4.700L8 11.800l-4.2 2.3.9-4.7L1.300 6.2 6 5.6z" fill="#f5b93d" stroke="#f5b93d" stroke-linejoin="round"/>"##
);
object!(
    NOTE,
    "sorta-place-money",
    16.0,
    r##"<rect x="1" y="4" width="14" height="8.500" rx="1.500" fill="#3fae72"/><circle cx="8" cy="8.250" r="2.300" fill="#d9f2e3"/><path d="M3.200 6.200h1M11.8 10.3h1" stroke="#d9f2e3" stroke-width="1.300" stroke-linecap="round"/>"##
);
object!(
    GAMES,
    "sorta-place-games",
    16.0,
    r##"<path d="M4.500 4h7c2.200 0 3.3 2.200 3.6 5 .3 2.4-.4 3.7-1.700 3.7-1.200 0-1.8-1.700-3-1.7H5.6c-1.200 0-1.8 1.7-3 1.7C1.300 12.700.600 11.4.9 9c.3-2.800 1.4-5 3.6-5z" fill="#8a6cf5"/><path d="M4.800 6v3M3.300 7.500h3" stroke="#fff" stroke-width="1.100" stroke-linecap="round"/><circle cx="11" cy="6.700" r=".900" fill="#fff"/><circle cx="12.200" cy="8.500" r=".900" fill="#fff"/>"##
);
object!(
    CAMERA,
    "sorta-place-camera",
    16.0,
    r##"<path d="M5 3.500l1-1.500h4l1 1.5z" fill="#6b7385"/><rect x="1" y="3.500" width="14" height="10" rx="2" fill="#8b93a5"/><circle cx="8" cy="8.500" r="3.200" fill="#2a2f3d" stroke="#fbfaf7" stroke-width="1"/><circle cx="12.600" cy="5.600" r=".800" fill="#f0a030"/>"##
);

/// What can be picked for a folder: the key that is saved, what it is called, and how it looks.
pub const CHOICES: &[(&str, &str, &Icon)] = &[
    ("folder", "Blue folder", &SMALL_FOLDER),
    ("green", "Green folder", &GREEN),
    ("orange", "Orange folder", &ORANGE),
    ("red", "Red folder", &RED),
    ("purple", "Purple folder", &PURPLE),
    ("downloads", "Downloads tray", &TRAY),
    ("desktop", "Lamp", &LAMP),
    ("documents", "Papers", &PAPERS),
    ("pictures", "Picture", &PHOTO),
    ("music", "Record", &DISC),
    ("videos", "Film", &CLAPPER),
    ("camera", "Camera", &CAMERA),
    ("work", "Briefcase", &BRIEFCASE),
    ("study", "Graduation cap", &CAP),
    ("book", "Book", &BOOK),
    ("code", "Terminal", &CONSOLE),
    ("lab", "Flask", &FLASK),
    ("money", "Bank note", &NOTE),
    ("games", "Game controller", &GAMES),
    ("heart", "Heart", &HEART),
    ("star", "Star", &STAR),
];

/// The object of a folder: the one that was picked for it, or else the one that its name suggests.
pub fn of(name: &str, picked: Option<&str>) -> &'static Icon {
    let picked = picked.and_then(|picked| CHOICES.iter().find(|(key, ..)| *key == picked));
    picked.map_or_else(|| place(name), |(.., icon)| icon)
}

/// The object of a folder, by the name that systems give it.
pub fn place(name: &str) -> &'static Icon {
    match name.to_lowercase().as_str() {
        "downloads" => &TRAY,
        "desktop" => &LAMP,
        "documents" => &PAPERS,
        "pictures" | "photos" | "screenshots" => &PHOTO,
        "music" => &DISC,
        "movies" | "videos" => &CLAPPER,
        _ => &SMALL_FOLDER,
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
