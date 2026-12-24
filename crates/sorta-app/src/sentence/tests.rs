use super::*;

/// The reading in a few words, to compare many of them.
fn say(reading: &Reading, text: &str) -> String {
    let said = &reading.said;
    let mut out: Vec<String> = said.lines.iter().map(|(ask, text)| format!("{ask:?}={text}")).collect();
    let mut flag = |on: bool, word: &str| out.extend(on.then(|| word.to_owned()));
    flag(said.any, "any");
    flag(said.folders, "folders");
    flag(said.subfolders == Some(true), "deep");
    flag(said.subfolders == Some(false), "shallow");
    flag(said.trash, "trash");
    flag(said.clean, "clean");
    out.extend(said.folder.as_ref().map(|folder| format!("to={folder}")));
    out.extend(said.split.map(|split| format!("split={split:?}")));
    out.extend(said.copy_to.as_ref().map(|folder| format!("copy={folder}")));
    out.extend(said.tags.as_ref().map(|tags| format!("tag={tags}")));
    out.extend(said.rename.as_ref().map(|name| format!("rename={name}")));
    out.extend(said.replace.as_ref().map(|(old, new)| format!("replace={old}>{new}")));
    out.extend(said.case.map(|case| format!("case={}", case.as_str())));
    out.extend(reading.unknown.iter().map(|range| format!("?{}", &text[range.clone()])));
    out.join("; ")
}

fn check(lang: Lang, cases: &[(&str, &str)]) {
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(text, wanted)| {
            let got = say(&read_in(text, lang, true), text);
            (got != *wanted).then(|| format!("{text:?}\n   wanted {wanted}\n   got    {got}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

#[test]
fn english() {
    check(
        Lang::English,
        &[
            ("screenshots older than 30 days to Trash", "Name=screenshot, screen shot; OlderThan=30 days; trash"),
            ("screenshots older than a month to trash", "Name=screenshot, screen shot; OlderThan=1 month; trash"),
            ("pdf from amazon.com to Bills", "Type=.pdf; From=amazon.com; to=Bills"),
            ("move last week's PDFs to Work", "NewerThan=1 week; Type=.pdf; to=Work"),
            ("PDFs from last week to Work", "Type=.pdf; NewerThan=1 week; to=Work"),
            ("trash screenshots older than 30 days", "Name=screenshot, screen shot; OlderThan=30 days; trash"),
            ("delete installers older than two weeks", "Type=installers; OlderThan=2 weeks; trash"),
            ("Delete duplicates", "ExtraCopy=; trash"),
            ("images and videos to Media by month", "Type=images, videos; to=Media; split=Month"),
            ("pdf or docx to Papers", "Type=.pdf, .docx; to=Papers"),
            ("all .psd files to Design", "Type=.psd; to=Design"),
            ("photos larger than 5 MB to ~/Pictures/Big", "Type=images; LargerThan=5 MB; to=~/Pictures/Big"),
            ("videos over 1GB to Trash", "Type=videos; LargerThan=1 GB; trash"),
            ("files smaller than 10kb to trash", "SmallerThan=10 KB; trash"),
            ("zips not opened in 3 months to Trash", "Type=archives; Unused=3 months; trash"),
            ("downloads I haven't opened in a year to Old", "Unused=1 year; to=Old; ?downloads"),
            ("files older than a year to Archive by year", "OlderThan=1 year; to=Archive; split=Year"),
            ("documents mentioning invoice to Invoices", "Type=documents; Text=invoice; to=Invoices"),
            ("pdfs with invoice in the name to Bills", "Type=.pdf; Name=invoice; to=Bills"),
            ("files named invoice or receipt to Bills", "Name=invoice, receipt; to=Bills"),
            ("invoice pdfs to Bills", "Type=.pdf; to=Bills; ?invoice"),
            ("pdfs named \"to do\" to Lists", "Type=.pdf; Name=to do; to=Lists"),
            ("\"tax return\" to Tax", "Name=tax return; to=Tax"),
            ("everything to Sorted", "Every=; to=Sorted"),
            ("images except gif to Pictures", "Type=images; NotType=.gif; to=Pictures"),
            ("pdfs not from gmail.com to Other", "Type=.pdf; NotFrom=gmail.com; to=Other"),
            ("pdfs not named draft to Final", "Type=.pdf; NotName=draft; to=Final"),
            ("pdfs but not draft to Final", "Type=.pdf; NotName=draft; to=Final"),
            ("screenshots to Old Screenshots", "Name=screenshot, screen shot; to=Old Screenshots"),
            ("pdf to PDFs", "Type=.pdf; to=PDFs"),
            ("images to Photos from 2025", "Type=images; to=Photos from 2025"),
            ("pdfs to My Tax Papers older than 1 year", "Type=.pdf; OlderThan=1 year; to=My Tax Papers"),
            ("from github.com to Code", "From=github.com; to=Code"),
            ("from github to Code", "From=github; to=Code"),
            ("amazon.com pdfs to Bills", "From=amazon.com; Type=.pdf; to=Bills"),
            ("pdfs in the last 7 days to Recent", "Type=.pdf; NewerThan=7 days; to=Recent"),
            ("screenshots 30 days old to Trash", "Name=screenshot, screen shot; OlderThan=30 days; trash"),
            ("images to Pictures and keep a copy in ~/Backup", "Type=images; to=Pictures; copy=~/Backup"),
            ("pdfs to Bills and tag them Red", "Type=.pdf; to=Bills; tag=Red"),
            ("tag pdfs older than a week Old", "Type=.pdf; OlderThan=1 week; ?tag"),
            ("rename photos to date name", "Type=images; rename={date} {name}"),
            ("photos rename to {date} {name}", "Type=images; rename={date} {name}"),
            ("images rename to date name", "Type=images; rename={date} {name}"),
            ("screenshots clean up the names", "Name=screenshot, screen shot; clean"),
            ("pdfs replace IMG_ with Scan_", "Type=.pdf; replace=IMG_>Scan_"),
            ("pdfs lowercase", "Type=.pdf; case=lower"),
            ("images to Pictures including subfolders", "Type=images; deep; to=Pictures"),
            ("empty folders to Trash", "Empty=; folders; trash"),
            ("folders that are older than a year to Archive", "OlderThan=1 year; folders; to=Archive"),
            ("folders named old to Archive", "Name=old; folders; to=Archive"),
            ("pdfs or older than a year to Trash", "Type=.pdf; OlderThan=1 year; any; trash"),
            ("pdf -> Papers", "Type=.pdf; to=Papers"),
            ("Move all PDF files into the folder Papers.", "Type=.pdf; to=Papers"),
            ("files starting with IMG to Camera", "Starts=IMG; to=Camera"),
            ("files ending with final to Done", "Ends=final; to=Done"),
            ("move my screenshots to the Screenshots folder", "Name=screenshot, screen shot; to=Screenshots"),
            ("put photos into Pictures", "Type=images; to=Pictures"),
            ("send all invoices to Bills", "to=Bills; ?invoices"),
            ("I want to delete videos I haven't opened in 6 months", "Type=videos; Unused=6 months; trash"),
            ("throw away zip files older than 1 month", "Type=.zip; OlderThan=1 month; trash"),
            ("move dmg and exe files to Installers", "Type=.dmg, .exe; to=Installers"),
            ("pdfs, docx and txt to Text", "Type=.pdf, .docx, .txt; to=Text"),
            ("pdfs from amazon.com or flipkart.com to Orders", "Type=.pdf; From=amazon.com, flipkart.com; to=Orders"),
            (
                "pdfs from amazon.com, older than 1 month, to Orders",
                "Type=.pdf; From=amazon.com; OlderThan=1 month; to=Orders",
            ),
            ("from https://www.figma.com to Design", "From=www.figma.com; to=Design"),
            ("images to Archive/2025", "Type=images; to=Archive/2025"),
            ("images to Pictures/{year}", "Type=images; to=Pictures/{year}"),
            ("music to ~/Music and tag it Blue", "Type=music; to=~/Music; tag=Blue"),
            ("pdfs that say account statement to Bank", "Type=.pdf; Text=account statement; to=Bank"),
            ("files with IMG in the name larger than 2 MB to Camera", "Name=IMG; LargerThan=2 MB; to=Camera"),
            ("pictures 100mb or larger to Big", "Type=images; LargerThan=100 MB; to=Big"),
            ("pdfs less than 2 days old to New", "Type=.pdf; NewerThan=2 days; to=New"),
            ("pdfs newer than 3 hours to New", "Type=.pdf; NewerThan=3 hours; to=New"),
            ("documents to Docs in a folder for each month", "Type=documents; to=Docs; split=Month"),
            ("screenshots to Shots monthly", "Name=screenshot, screen shot; to=Shots; split=Month"),
            ("copies to trash", "ExtraCopy=; trash"),
            ("pdfs copy to ~/Dropbox/Scans", "Type=.pdf; copy=~/Dropbox/Scans"),
            ("videos to \u{201c}Older than you\u{201d}", "Type=videos; to=Older than you"),
            ("images rename to {date} {name} and clean up the names", "Type=images; clean; rename={date} {name}"),
            ("videos not older than a week to Fresh", "Type=videos; NewerThan=1 week; to=Fresh"),
            ("files without draft in the name to Final", "NotName=draft; to=Final"),
            ("pdfs without invoice to Other", "Type=.pdf; NotName=invoice; to=Other"),
            ("everything older than 2 years to Old Stuff", "Every=; OlderThan=2 years; to=Old Stuff"),
            ("pdfs to Bills and Receipts", "Type=.pdf; to=Bills and Receipts"),
            ("pdfs to Bills, then lowercase", "Type=.pdf; to=Bills; case=lower"),
            ("folders that are mostly images to Albums", "Mostly=images; folders; to=Albums"),
            // Nothing is made up.
            ("pdfs to", "Type=.pdf; ?to"),
            ("pdfs older than to Old", "Type=.pdf; to=Old; ?older than"),
            ("pdfs that are purple to Art", "Type=.pdf; to=Art; ?purple"),
            ("big videos to Trash", "Type=videos; trash; ?big"),
            ("pdfs older than 30 to Old", "Type=.pdf; to=Old; ?older than 30"),
        ],
    );
}

#[test]
fn what_is_a_sentence() {
    let sentence = |text: &str| read_in(text, Lang::English, true).is_sentence();
    for text in ["screenshots", "all pdfs", "pdf to Bills", "to Bills", "trash", "images older than a week"] {
        assert!(sentence(text), "{text}");
    }
    // These are what someone types to find one thing to ask about.
    for text in ["pdf", "invoice", "older than 30 days", "amazon.com", "imag", "report.pdf", "annual report", ""] {
        assert!(!sentence(text), "{text}: {:?}", read_in(text, Lang::English, true));
    }
}

#[test]
fn nothing_is_applied_in_part() {
    // Dropping what doesn't fit would leave a rule that takes far more.
    for text in ["folders from amazon.com to Old", "pdfs to Trash and lowercase", "folders to A and keep a copy in B"] {
        let reading = read_in(text, Lang::English, true);
        assert_eq!(reading.said, Said::default(), "{text}");
        assert!(!reading.unknown.is_empty(), "{text}");
    }
    let reading = read_in("pdfs tagged Red to Trash", Lang::English, false);
    assert!(reading.said.lines.iter().all(|(ask, _)| *ask != Ask::Tagged));
    assert!(!reading.unknown.is_empty());
}

#[test]
fn what_is_being_typed() {
    let typed = |text: &str| unfinished(text).map(|(slot, at)| (slot, text[at..].to_owned()));
    let is = |slot: Slot, words: &str| Some((slot, words.to_owned()));
    assert_eq!(typed("pdfs to Bi"), is(Slot::Folder, "Bi"));
    assert_eq!(typed("pdfs to Old S"), is(Slot::Folder, "Old S"));
    assert_eq!(typed("pdfs from am"), is(Slot::Site, "am"));
    assert_eq!(typed("from amazon.com to Wo"), is(Slot::Folder, "Wo"));
    assert_eq!(typed("pdfs to "), None);
    assert_eq!(typed("tomato"), None);
}

#[test]
fn what_is_understood_is_lit() {
    let lit = |text: &str| {
        let reading = read_in(text, Lang::English, true);
        reading.lit.iter().map(|range| text[range.clone()].to_owned()).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(lit("move PDFs to Work"), "move PDFs to Work");
    assert_eq!(lit("gently move PDFs to Work and tag them Red"), "move PDFs to Work and tag them Red");
}

#[test]
fn every_prefix_of_a_sentence_reads() {
    // Someone types it letter by letter, in any of the languages.
    for lang in Lang::ALL {
        for text in [
            "move PDFs from amazon.com older than 2 weeks to \u{201c}Bills\u{201d} and tag them Red",
            "スクリーンショットを30日より古いものはゴミ箱へ。截图移到废纸篓，İstanbul'a →",
            "replace a with b with c in {date} .. , , \"x",
        ] {
            for (end, _) in text.char_indices() {
                let reading = read_in(&text[..end], lang, true);
                for range in reading.lit.iter().chain(&reading.unknown) {
                    assert!(text[..end].get(range.clone()).is_some(), "{lang:?} {:?} {range:?}", &text[..end]);
                }
            }
        }
    }
}
