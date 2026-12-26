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
    flag(said.compress, "compress");
    flag(said.leave, "leave");
    out.extend(said.folder.as_ref().map(|folder| format!("to={folder}")));
    out.extend(said.split.map(|split| format!("split={split:?}")));
    out.extend(said.copy_to.as_ref().map(|folder| format!("copy={folder}")));
    out.extend(said.convert.map(|format| format!("convert={}", format.ending())));
    out.extend(said.tags.as_ref().map(|tags| format!("tag={tags}")));
    out.extend(said.untags.as_ref().map(|tags| format!("untag={tags}")));
    out.extend(said.rename.as_ref().map(|name| format!("rename={name}")));
    out.extend(said.replace.as_ref().map(|(old, new)| format!("replace={old}>{new}")));
    out.extend(said.case.map(|case| format!("case={}", case.as_str())));
    out.extend(reading.unknown.iter().map(|range| format!("?{}", &text[range.clone()])));
    out.join("; ")
}

/// The parts are in the order of the text, apart from each other, and say everything that the rule does.
fn parts_fit(reading: &Reading, text: &str) {
    let mut end = 0;
    for part in &reading.parts {
        assert!(part.at.start >= end && text.get(part.at.clone()).is_some(), "{text}: {:?}", reading.parts);
        if let Some(value) = &part.value {
            assert!(part.at.start <= value.start && value.end <= part.at.end, "{text}: {part:?}");
            assert!(text.get(value.clone()).is_some(), "{text}: {part:?}");
        }
        end = part.at.end;
    }
    let said = &reading.said;
    let has = |wanted: fn(&What) -> bool| reading.parts.iter().any(|part| wanted(&part.what));
    assert_eq!(said.trash, has(|what| *what == What::Trash), "{text}");
    assert_eq!(said.folder.is_some(), has(|what| matches!(what, What::MoveTo(_))), "{text}");
    assert_eq!(said.copy_to.is_some(), has(|what| matches!(what, What::CopyTo(_))), "{text}");
    assert_eq!(said.rename.is_some(), has(|what| matches!(what, What::RenameTo(_))), "{text}");
    for (ask, _) in &said.lines {
        let said = |part: &Part| matches!(&part.what, What::Files(other, _) if other == ask);
        assert!(reading.parts.iter().any(said), "{text}: {ask:?} {:?}", reading.parts);
    }
}

fn check(lang: Lang, cases: &[(&str, &str)]) {
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(text, wanted)| {
            let reading = read_in(text, lang, true, &[]);
            parts_fit(&reading, text);
            let got = say(&reading, text);
            (got != *wanted).then(|| format!("{text:?}\n   wanted {wanted}\n   got    {got}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

/// The folders of a sidebar, and two inside them.
fn sidebar() -> Vec<Place> {
    let place = |names: &[&str], saved| Place { names: names.iter().map(|name| (*name).to_owned()).collect(), saved };
    vec![
        place(&["Downloads", "~/Downloads"], true),
        place(&["Desktop"], true),
        place(&["Work"], true),
        place(&["Documents"], true),
        place(&["Receipts", "Downloads/Receipts"], false),
        place(&["Pictures"], true),
    ]
}

/// The same, with the folders to look in, the way the bar reads it.
fn say_bar(text: &str, lang: Lang) -> String {
    let places = sidebar();
    let mut reading = read_in(text, lang, true, &places);
    reading.look_in_names(text);
    let mut out: Vec<String> = Vec::new();
    let names = |all: &[usize]| all.iter().map(|i| places[*i].names[0].clone()).collect::<Vec<_>>().join("+");
    for (word, found) in [("in", &reading.places), ("not in", &reading.not_places), ("inside", &reading.inside)] {
        out.extend((!found.is_empty()).then(|| format!("{word}:{}", names(found))));
    }
    out.extend(reading.no_place.as_ref().map(|name| format!("no:{name}")));
    out.push(say(&reading, text));
    out.join("; ")
}

fn check_bar(lang: Lang, cases: &[(&str, &str)]) {
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(text, wanted)| {
            let got = say_bar(text, lang);
            (got != *wanted).then(|| format!("{text:?}\n   wanted {wanted}\n   got    {got}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

#[test]
fn everyday_words_say_which_folder_to_look_in() {
    check_bar(
        Lang::English,
        &[
            ("PDFs in Downloads to Work", "in:Downloads; Type=.pdf; to=Work"),
            ("In Downloads, documents to Work", "in:Downloads; Type=documents; to=Work"),
            ("move all the pdfs from my downloads folder to work", "in:Downloads; Type=.pdf; to=work"),
            ("move pdfs from downloads to work", "in:Downloads; Type=.pdf; to=work"),
            ("put PDFs in Work", "Type=.pdf; to=Work"),
            ("put the PDFs from Downloads in Work", "in:Downloads; Type=.pdf; to=Work"),
            ("screenshots on my desktop to trash", "in:Desktop; Name=screenshot, screen shot; trash"),
            ("clean up my desktop", "in:Desktop; ?clean up"),
            ("delete everything in Downloads older than 6 months", "in:Downloads; Every=; OlderThan=6 months; trash"),
            ("downloads older than a year to trash", "in:Downloads; OlderThan=1 year; trash"),
            ("old downloads to trash", "trash; ?old downloads"),
            ("big files in downloads", "in:Downloads; ?big"),
            ("show me videos over 500 mb", "Type=videos; LargerThan=500 MB"),
            ("find invoices from last year", "NewerThan=1 year; Name=invoices, invoice"),
            ("invoices in Downloads to Work", "in:Downloads; Name=invoices, invoice; to=Work"),
            ("where is my resume", "Name=resume"),
            ("today's screenshots", "NewerThan=1 day; Name=screenshot, screen shot"),
            ("word documents in documents", "in:Documents; Type=.docx, .doc, .pages, .odt"),
            (
                "excel files older than a year to Archive",
                "Type=.xlsx, .xls, .csv, .numbers, .ods; OlderThan=1 year; to=Archive",
            ),
            ("group pictures by year in Pictures", "Type=images; to=Pictures; split=Year"),
            ("copy pdfs in Downloads to Backup", "in:Downloads; Type=.pdf; copy=Backup"),
            ("get rid of duplicate photos", "ExtraCopy=; Type=images; trash"),
            ("delete empty folders in downloads", "in:Downloads; Empty=; folders; trash"),
            ("everything in Receipts to Work", "in:Receipts; Every=; to=Work"),
            ("pdfs in Downloads/Receipts to Work", "in:Receipts; Type=.pdf; to=Work"),
            ("pdfs in Downloads and Desktop to Work", "in:Downloads+Desktop; Type=.pdf; to=Work"),
            ("pdfs everywhere to Work", "Type=.pdf; to=Work"),
            ("pdfs except in Work to Documents", "not in:Work; Type=.pdf; to=Documents"),
            ("pdfs not in Downloads to Work", "not in:Downloads; Type=.pdf; to=Work"),
            ("pdfs in Recipts to Work", "no:Recipts; Type=.pdf; Name=Recipts, Recipt; to=Work; ?in"),
            ("pdfs from amazon to Work", "Type=.pdf; From=amazon; to=Work"),
            ("move pdfs to Receipts on my desktop", "in:Desktop; Type=.pdf; to=Receipts"),
            (
                "move pdfs in Downloads to Receipts on my desktop",
                "in:Downloads; inside:Desktop; Type=.pdf; to=Receipts",
            ),
            ("files that i haven't opened in 6 months in downloads to trash", "in:Downloads; Unused=6 months; trash"),
            ("anything with invoice in it to Bills", "Every=; Text=invoice; to=Bills"),
            ("take all images out of Downloads and put them in Pictures", "in:Downloads; Type=images; to=Pictures"),
            ("photos of vacation", "Type=images; Name=vacation"),
            ("my vacation photos to Pictures", "Type=images; Name=vacation; to=Pictures"),
            ("pdfs into a folder called Taxes", "Type=.pdf; to=Taxes"),
            ("don't move pdfs to Work", "Type=.pdf; to=Work; ?don't"),
            ("pdfs or invoices to Work", "Type=.pdf; to=Work; ?invoices"),
            ("delete downloads", "in:Downloads; trash"),
            ("In Downloads, pdfs on my desktop to Work", "in:Desktop; Type=.pdf; to=Work"),
            ("In Downloads, pdfs everywhere to Work", "Type=.pdf; to=Work"),
            ("in Downloads, in Desktop, pdfs", "in:Downloads+Desktop; Type=.pdf"),
            ("photos to Pictures in Recipes", "Type=images; Name=Recipes, Recipe; to=Pictures; ?in"),
            ("pdfs to my Work folder", "Type=.pdf; to=Work"),
        ],
    );
    check_bar(
        Lang::German,
        &[
            ("PDFs in Downloads nach Work", "in:Downloads; Type=.pdf; to=Work"),
            ("verschiebe alle PDFs aus dem Ordner Downloads nach Work", "in:Downloads; Type=.pdf; to=Work"),
            (
                "lösche Bildschirmfotos auf dem Schreibtisch älter als 30 Tage",
                "in:Desktop; Name=screenshot, screen shot, bildschirmfoto; OlderThan=30 days; trash",
            ),
            ("Rechnungen in Downloads nach Work", "in:Downloads; Name=Rechnungen, Rechnung; to=Work"),
            ("lege PDFs in Work", "Type=.pdf; to=Work"),
            ("PDFs außer in Work nach Documents", "not in:Work; Type=.pdf; to=Documents"),
            ("kopiere PDFs nach Backup", "Type=.pdf; copy=Backup"),
            ("PDFs überall nach Work", "Type=.pdf; to=Work"),
        ],
    );
    check_bar(
        Lang::Spanish,
        &[
            ("mueve todos los PDF de la carpeta Descargas a Work", "in:Downloads; Type=.pdf; to=Work"),
            (
                "borra las capturas de pantalla del escritorio",
                "in:Desktop; Name=screenshot, screen shot, captura de pantalla; trash",
            ),
            ("facturas en Descargas a Work", "in:Downloads; Name=facturas, factura; to=Work"),
            ("pon los PDF en Work", "Type=.pdf; to=Work"),
            ("copia los PDF a Backup", "Type=.pdf; copy=Backup"),
            ("PDF en Descargas y Escritorio a Work", "in:Downloads+Desktop; Type=.pdf; to=Work"),
        ],
    );
    check_bar(
        Lang::French,
        &[
            ("déplace tous les PDF du dossier Téléchargements vers Work", "in:Downloads; Type=.pdf; to=Work"),
            (
                "supprime les captures d'écran du bureau",
                "in:Desktop; Name=screenshot, screen shot, capture d’écran; trash",
            ),
            ("factures dans Téléchargements vers Work", "in:Downloads; Name=factures, facture; to=Work"),
            ("mets les PDF dans Work", "Type=.pdf; to=Work"),
            ("vidéos de plus de 1 Go dans Téléchargements", "in:Downloads; Type=videos; LargerThan=1 GB"),
            ("copie les PDF vers Backup", "Type=.pdf; copy=Backup"),
        ],
    );
    check_bar(
        Lang::Portuguese,
        &[
            ("mova todos os PDFs da pasta Downloads para Work", "in:Downloads; Type=.pdf; to=Work"),
            (
                "apague as capturas de tela da área de trabalho",
                "in:Desktop; Name=screenshot, screen shot, captura de tela, captura de ecrã; trash",
            ),
            ("faturas em Downloads para Work", "in:Downloads; Name=faturas, fatura; to=Work"),
            ("coloque os PDFs em Work", "Type=.pdf; to=Work"),
            ("copie os PDFs para Backup", "Type=.pdf; copy=Backup"),
        ],
    );
    check_bar(
        Lang::Hindi,
        &[
            ("Downloads में PDF को Work में ले जाएँ", "in:Downloads; Type=.pdf; to=Work"),
            ("डाउनलोड से PDF को Work में डाल दो", "in:Downloads; Type=.pdf; to=Work"),
            ("डेस्कटॉप के स्क्रीनशॉट हटाओ", "in:Desktop; Name=screenshot, screen shot, स्क्रीनशॉट; trash"),
            ("इस महीने की फ़ोटो", "NewerThan=1 month; Type=images"),
            ("PDF को Backup में कॉपी करें", "Type=.pdf; copy=Backup"),
        ],
    );
    check_bar(
        Lang::Japanese,
        &[
            ("DownloadsのPDFをWorkに移動", "in:Downloads; Type=.pdf; to=Work"),
            ("ダウンロードフォルダのPDFをWorkに移動して", "in:Downloads; Type=.pdf; to=Work"),
            (
                "デスクトップのスクリーンショットをゴミ箱に入れて",
                "in:Desktop; Name=screenshot, screen shot, スクリーンショット; trash",
            ),
            ("Downloadsの請求書をWorkに移動", "in:Downloads; Name=請求書; to=Work"),
            ("すべてのフォルダのPDFをWorkに移動", "Type=.pdf; to=Work"),
        ],
    );
    check_bar(
        Lang::Chinese,
        &[
            ("Downloads里的PDF移到Work", "in:Downloads; Type=.pdf; to=Work"),
            ("把下载里的PDF移到Work", "in:Downloads; Type=.pdf; to=Work"),
            ("桌面上的截图放进废纸篓", "in:Desktop; Name=screenshot, screen shot, 截屏, 屏幕截图; trash"),
            ("Downloads里的发票移到Work", "in:Downloads; Name=发票; to=Work"),
            ("把PDF放到Work里", "Type=.pdf; to=Work"),
            ("所有文件夹里的PDF移到Work", "Type=.pdf; to=Work"),
        ],
    );
}

/// The bar starts with the open folder on it, in the app's language.
#[test]
fn what_the_bar_starts_with_is_understood_in_every_language() {
    let places = sidebar();
    for lang in Lang::ALL {
        let starts = lang.say("In {folder}, ").replace("{folder}", "Downloads");
        for (rest, lines) in [("", 0), ("PDF", 1), ("PDFs older than a year to Work", 2)] {
            let text = format!("{starts}{rest}");
            let reading = read_in(&text, lang, true, &places);
            assert!(reading.places == [0] && reading.unknown.is_empty(), "{lang:?} {text:?}: {reading:?}");
            assert_eq!(reading.said.lines.len(), lines, "{lang:?} {text:?}");
        }
    }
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
fn pictures_are_converted() {
    check(
        Lang::English,
        &[
            ("convert heic to jpg", "Type=.heic; convert=jpg"),
            ("convert heic files to jpeg and move them to Pictures", "Type=.heic; to=Pictures; convert=jpg"),
            (
                "move screenshots to Shots and convert them to JPG",
                "Name=screenshot, screen shot; to=Shots; convert=jpg",
            ),
            ("turn my webp files into png", "Type=.webp; convert=png"),
        ],
    );
    check(Lang::Spanish, &[("convertir heic a jpg", "Type=.heic; convert=jpg")]);
    check(Lang::German, &[("heic in jpg umwandeln", "Type=.heic; convert=jpg")]);
    check(Lang::French, &[("convertir les heic en jpg", "Type=.heic; convert=jpg")]);
    check(Lang::Portuguese, &[("converter heic para jpg", "Type=.heic; convert=jpg")]);
    check(Lang::Hindi, &[("heic को jpg में बदलें", "Type=.heic; convert=jpg")]);
    check(Lang::Japanese, &[("heicをjpgに変換", "Type=.heic; convert=jpg")]);
    check(Lang::Chinese, &[("把heic转成jpg", "Type=.heic; convert=jpg")]);
}

#[test]
fn files_are_compressed_left_alone_and_untagged() {
    check(
        Lang::English,
        &[
            ("compress pdfs older than a year into Old", "Type=.pdf; OlderThan=1 year; compress; to=Old"),
            ("zip up screenshots into Shots", "Name=screenshot, screen shot; compress; to=Shots"),
            ("leave pdfs newer than 3 days alone", "Type=.pdf; NewerThan=3 days; leave"),
            ("screenshots stay where they are", "Name=screenshot, screen shot; leave"),
            ("don't touch screenshots", "Name=screenshot, screen shot; leave"),
            ("remove the tag Urgent from pdfs", "Type=.pdf; untag=Urgent"),
            ("move zips to Archives", "Type=archives; to=Archives"),
        ],
    );
    check(Lang::Spanish, &[("comprimir los PDF en Viejo", "Type=.pdf; compress; to=Viejo")]);
    check(Lang::German, &[("PDFs in Alt komprimieren", "Type=.pdf; compress; to=Alt")]);
    check(Lang::French, &[("compresser les pdf dans Ancien", "Type=.pdf; compress; to=Ancien")]);
    check(Lang::Portuguese, &[("compactar pdf em Antigos", "Type=.pdf; compress; to=Antigos")]);
    check(Lang::Hindi, &[("pdf को Old में कंप्रेस करें", "Type=.pdf; compress; to=Old")]);
    check(Lang::Japanese, &[("pdfをOldに圧縮", "Type=.pdf; compress; to=Old")]);
    check(Lang::Chinese, &[("把pdf压缩到Old", "Type=.pdf; compress; to=Old")]);
    check(Lang::German, &[("PDFs liegen lassen", "Type=.pdf; leave")]);
    check(Lang::Spanish, &[("dejar los PDF donde están", "Type=.pdf; leave")]);
    check(Lang::French, &[("laisser les pdf en place", "Type=.pdf; leave")]);
    check(Lang::Japanese, &[("pdfはそのまま", "Type=.pdf; leave")]);
    check(Lang::Chinese, &[("pdf保持不动", "Type=.pdf; leave")]);
}

#[test]
fn what_is_a_sentence() {
    let sentence = |text: &str| read_in(text, Lang::English, true, &[]).is_sentence();
    for text in ["screenshots", "all pdfs", "pdf to Bills", "to Bills", "trash", "images older than a week"] {
        assert!(sentence(text), "{text}");
    }
    // These are what someone types to find one thing to ask about.
    for text in ["pdf", "invoice", "older than 30 days", "amazon.com", "imag", "report.pdf", "annual report", ""] {
        assert!(!sentence(text), "{text}: {:?}", read_in(text, Lang::English, true, &[]));
    }
}

#[test]
fn nothing_is_applied_in_part() {
    // Dropping what doesn't fit would leave a rule that takes far more.
    for text in ["folders from amazon.com to Old", "pdfs to Trash and lowercase", "folders to A and keep a copy in B"] {
        let reading = read_in(text, Lang::English, true, &[]);
        assert_eq!(reading.said, Said::default(), "{text}");
        assert!(!reading.unknown.is_empty(), "{text}");
    }
    let reading = read_in("pdfs tagged Red to Trash", Lang::English, false, &[]);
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
        let reading = read_in(text, Lang::English, true, &[]);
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
                let reading = read_in(&text[..end], lang, true, &[]);
                for range in reading.lit.iter().chain(&reading.unknown) {
                    assert!(text[..end].get(range.clone()).is_some(), "{lang:?} {:?} {range:?}", &text[..end]);
                }
            }
        }
    }
}

#[test]
fn german() {
    check(
        Lang::German,
        &[
            ("PDFs der letzten Woche nach Arbeit verschieben", "Type=.pdf; NewerThan=1 week; to=Arbeit"),
            (
                "Bildschirmfotos älter als 30 Tage in den Papierkorb",
                "Name=screenshot, screen shot, bildschirmfoto; OlderThan=30 days; trash",
            ),
            ("PDFs von amazon.de nach Rechnungen", "Type=.pdf; From=amazon.de; to=Rechnungen"),
            ("Bilder und Videos nach Medien nach Monat", "Type=images, videos; to=Medien; split=Month"),
            ("Videos größer als 1 GB löschen", "Type=videos; LargerThan=1 GB; trash"),
            ("Dateien mit Rechnung im Namen nach Rechnungen", "Name=Rechnung; to=Rechnungen"),
            (
                "Dokumente, die ich seit einem Jahr nicht geöffnet habe, nach Alt",
                "Type=documents; Unused=1 year; to=Alt",
            ),
            ("alle PDFs in den Ordner Papiere", "Type=.pdf; to=Papiere"),
            ("Bilder außer gif nach Fotos", "Type=images; NotType=.gif; to=Fotos"),
            ("PDFs, die älter als zwei Wochen sind, nach Archiv", "Type=.pdf; OlderThan=2 weeks; to=Archiv"),
            ("leere Ordner löschen", "Empty=; folders; trash"),
            ("Duplikate in den Papierkorb", "ExtraCopy=; trash"),
        ],
    );
}

#[test]
fn spanish() {
    check(
        Lang::Spanish,
        &[
            ("Mover los PDF de la semana pasada a Trabajo", "Type=.pdf; NewerThan=1 week; to=Trabajo"),
            (
                "capturas de pantalla de más de 30 días de antigüedad a la papelera",
                "Name=screenshot, screen shot, captura de pantalla; OlderThan=30 days; trash",
            ),
            ("pdf desde amazon.es a Facturas", "Type=.pdf; From=amazon.es; to=Facturas"),
            ("imágenes y vídeos a Medios por mes", "Type=images, videos; to=Medios; split=Month"),
            ("eliminar vídeos de más de 1 GB", "Type=videos; LargerThan=1 GB; trash"),
            ("archivos con factura en el nombre a Facturas", "Name=factura; to=Facturas"),
            ("documentos sin abrir desde hace un año a Viejo", "Type=documents; Unused=1 year; to=Viejo"),
            ("imágenes excepto gif a Fotos", "Type=images; NotType=.gif; to=Fotos"),
            ("pdf más antiguos que dos semanas a Archivo", "Type=.pdf; OlderThan=2 weeks; to=Archivo"),
            ("borrar duplicados", "ExtraCopy=; trash"),
            ("carpetas vacías a la papelera", "Empty=; folders; trash"),
        ],
    );
}

#[test]
fn french() {
    check(
        Lang::French,
        &[
            ("Déplacer les PDF de la semaine dernière vers Travail", "Type=.pdf; NewerThan=1 week; to=Travail"),
            (
                "captures d’écran plus anciennes que 30 jours à la corbeille",
                "Name=screenshot, screen shot, capture d’écran; OlderThan=30 days; trash",
            ),
            ("pdf depuis amazon.fr vers Factures", "Type=.pdf; From=amazon.fr; to=Factures"),
            ("images et vidéos vers Médias par mois", "Type=images, videos; to=Médias; split=Month"),
            ("supprimer les vidéos de plus de 1 GB", "Type=videos; LargerThan=1 GB; trash"),
            ("fichiers avec facture dans le nom vers Factures", "Name=facture; to=Factures"),
            ("documents inutilisés depuis un an dans Vieux", "Type=documents; Unused=1 year; to=Vieux"),
            ("images sauf gif vers Photos", "Type=images; NotType=.gif; to=Photos"),
            ("supprimer les doublons", "ExtraCopy=; trash"),
            ("dossiers vides à la corbeille", "Empty=; folders; trash"),
        ],
    );
}

#[test]
fn portuguese() {
    check(
        Lang::Portuguese,
        &[
            ("Mover os PDFs da semana passada para Trabalho", "Type=.pdf; NewerThan=1 week; to=Trabalho"),
            (
                "capturas de tela mais antigas que 30 dias para a lixeira",
                "Name=screenshot, screen shot, captura de tela, captura de ecrã; OlderThan=30 days; trash",
            ),
            ("pdf baixados de amazon.com para Contas", "Type=.pdf; From=amazon.com; to=Contas"),
            ("imagens e vídeos para Mídia por mês", "Type=images, videos; to=Mídia; split=Month"),
            ("apagar vídeos maiores que 1 GB", "Type=videos; LargerThan=1 GB; trash"),
            ("arquivos com fatura no nome para Faturas", "Name=fatura; to=Faturas"),
            ("documentos não abertos há um ano para Antigos", "Type=documents; Unused=1 year; to=Antigos"),
            ("imagens exceto gif para Fotos", "Type=images; NotType=.gif; to=Fotos"),
            ("excluir duplicados", "ExtraCopy=; trash"),
            ("pastas vazias para a lixeira", "Empty=; folders; trash"),
        ],
    );
}

#[test]
fn hindi() {
    check(
        Lang::Hindi,
        &[
            ("पिछले हफ़्ते की PDF Work में ले जाएँ", "NewerThan=1 week; Type=.pdf; to=Work"),
            ("30 दिन से पुराने स्क्रीनशॉट ट्रैश में डालें", "OlderThan=30 days; Name=screenshot, screen shot, स्क्रीनशॉट; trash"),
            ("amazon.in से PDF Bills में डालें", "From=amazon.in; Type=.pdf; to=Bills"),
            ("तस्वीरें और वीडियो Media में ले जाएँ महीने के हिसाब से", "Type=images, videos; to=Media; split=Month"),
            ("1 GB से बड़े वीडियो हटाएँ", "LargerThan=1 GB; Type=videos; trash"),
            ("नाम में invoice वाली फ़ाइलें Bills में ले जाएँ", "Name=invoice; to=Bills"),
            ("एक साल से नहीं खोले दस्तावेज़ पुराना में रखें", "Unused=1 year; Type=documents; to=पुराना"),
            ("gif के अलावा तस्वीरें Photos में", "NotType=.gif; Type=images; to=Photos"),
            ("डुप्लिकेट हटाएँ", "ExtraCopy=; trash"),
            ("खाली फ़ोल्डर ट्रैश में डालें", "Empty=; folders; trash"),
        ],
    );
}

#[test]
fn japanese() {
    check(
        Lang::Japanese,
        &[
            ("先週のPDFをWorkに移動", "NewerThan=1 week; Type=.pdf; to=Work"),
            (
                "30日より古いスクリーンショットをゴミ箱へ",
                "OlderThan=30 days; Name=screenshot, screen shot, スクリーンショット; trash",
            ),
            ("amazon.co.jpからのPDFを請求書に移動", "From=amazon.co.jp; Type=.pdf; to=請求書"),
            ("画像と動画をメディアに月ごとに移動", "Type=images, videos; to=メディア; split=Month"),
            ("1 GBより大きい動画を削除", "LargerThan=1 GB; Type=videos; trash"),
            ("名前に請求書を含むファイルを書類箱へ移動", "Name=請求書; to=書類箱"),
            ("1年開いていない書類を古いものに移動", "Unused=1 year; Type=documents; to=古いもの"),
            ("gif以外の画像を写真箱に移動", "NotType=.gif; Type=images; to=写真箱"),
            ("重複を削除", "ExtraCopy=; trash"),
            ("空のフォルダをゴミ箱に入れる", "Empty=; folders; trash"),
            ("PDFを私の資料に移動", "Type=.pdf; to=私の資料"),
        ],
    );
}

#[test]
fn chinese() {
    check(
        Lang::Chinese,
        &[
            ("把上周的 PDF 移到 Work", "NewerThan=1 week; Type=.pdf; to=Work"),
            ("把超过30天的截图移到废纸篓", "OlderThan=30 days; Name=screenshot, screen shot, 截屏, 屏幕截图; trash"),
            ("来自amazon.cn的PDF移到账单", "From=amazon.cn; Type=.pdf; to=账单"),
            ("把图片和视频按月移到媒体", "Type=images, videos; to=媒体; split=Month"),
            ("删除大于1 GB的视频", "LargerThan=1 GB; Type=videos; trash"),
            ("名称包含发票的文件移到账单", "Name=发票; to=账单"),
            ("一年没打开的文档移到旧资料", "Unused=1 year; Type=documents; to=旧资料"),
            ("除了gif的图片移到照片库", "NotType=.gif; Type=images; to=照片库"),
            ("删除重复文件", "ExtraCopy=; trash"),
            ("空文件夹移到废纸篓", "Empty=; folders; trash"),
        ],
    );
}

#[test]
fn the_hint_in_the_box_is_understood() {
    for (lang, text) in [
        (Lang::English, "pdfs older than 30 days to Trash"),
        (Lang::Spanish, "pdf de más de 30 días a la papelera"),
        (Lang::German, "PDFs älter als 30 Tage in den Papierkorb"),
        (Lang::French, "pdf de plus de 30 jours à la corbeille"),
        (Lang::Portuguese, "pdf com mais de 30 dias para a lixeira"),
        (Lang::Hindi, "30 दिन से पुरानी pdf ट्रैश में डालें"),
        (Lang::Japanese, "30日より古いpdfをゴミ箱へ"),
        (Lang::Chinese, "超过30天的pdf移到废纸篓"),
    ] {
        let reading = read_in(text, lang, true, &[]);
        let said = say(&reading, text);
        assert!(reading.unknown.is_empty() && reading.said.trash, "{lang:?}: {said}");
        assert!(said.contains("OlderThan=30 days") && said.contains("Type=.pdf"), "{lang:?}: {said}");
    }
}

#[test]
fn each_part_says_what_it_became() {
    let parts = |text: &str| {
        let reading = read_in(text, Lang::English, true, &[]);
        let say = |part: &Part| {
            let value = part.value.clone().map(|value| &text[value]).unwrap_or("-");
            format!("{}|{value}|{:?}", &text[part.at.clone()], part.what)
        };
        reading.parts.iter().map(say).collect::<Vec<_>>()
    };
    assert_eq!(
        parts("screenshots older than 30 days to Trash"),
        [
            "screenshots|-|Files(Name, \"screenshot, screen shot\")",
            "older than 30 days|30 days|Files(OlderThan, \"30 days\")",
            "to Trash|-|Trash",
        ]
    );
    assert_eq!(
        parts("pdfs not from gmail.com to My Papers by month"),
        [
            "pdfs|pdfs|Files(Type, \".pdf\")",
            "not from gmail.com|gmail.com|Files(NotFrom, \"gmail.com\")",
            "to My Papers|My Papers|MoveTo(\"My Papers\")",
            "by month|-|Split(Month)",
        ]
    );
}

#[test]
fn what_is_left_out_can_be_a_list() {
    // Anything that slips out of such a list would go to the Trash.
    check(
        Lang::English,
        &[
            ("delete everything except pdfs and images", "Every=; NotType=.pdf, images; trash"),
            ("delete files that are not pdfs or images", "NotType=.pdf, images; trash"),
            (
                "delete everything except pdfs, images and invoices",
                "Every=; NotType=.pdf, images; NotName=invoice; trash",
            ),
            ("delete everything except my invoices and my pdfs", "Every=; NotName=invoice; NotType=.pdf; trash"),
            ("delete files not older than a week or bigger than 5 MB", "NewerThan=1 week; SmallerThan=5 MB; trash"),
            ("delete pdfs but keep invoices", "Type=.pdf; NotName=invoice; trash"),
            // Here the list ends before the next thing to do, or before the files that it is about.
            ("everything except pdfs and move images to Old", "Every=; NotType=.pdf; Type=images; to=Old"),
            ("not drafts, invoices to Bills", "NotName=draft; to=Bills; ?invoices"),
        ],
    );
    check(Lang::Spanish, &[("borra todo excepto facturas y pdf", "Every=; NotName=factura; NotType=.pdf; trash")]);
    check(Lang::German, &[("lösche alles außer pdf und bilder", "Every=; NotType=.pdf, images; trash")]);
    check(Lang::French, &[("supprime tout sauf les pdf et les images", "Every=; NotType=.pdf, images; trash")]);
    check(Lang::Portuguese, &[("apague arquivos que não sejam pdf ou imagens", "NotType=.pdf, images; trash")]);
    check(Lang::Hindi, &[("तस्वीरें और pdf को छोड़कर सब कुछ हटाएँ", "NotType=images, .pdf; Every=; trash")]);
    check(
        Lang::Japanese,
        &[
            ("画像とPDF以外を削除", "NotType=images, .pdf; trash"),
            ("画像、PDF以外を削除", "NotType=images, .pdf; trash"),
            ("画像、PNG以外を削除", "Type=images; NotType=.png; trash"),
        ],
    );
    check(Lang::Chinese, &[("删除不是图片或PDF的文件", "NotType=images, .pdf; trash")]);
}

#[test]
fn all_of_it_or_one_of_it_but_never_both() {
    let mixed = "delete pdfs older than a month or bigger than 1 GB";
    check(
        Lang::English,
        &[
            // A rule can't say this, and either way of reading it would take files that nobody meant.
            (mixed, &format!("?{mixed}")),
            (
                "everything older than a year or bigger than 1 GB to trash",
                "OlderThan=1 year; LargerThan=1 GB; any; trash",
            ),
            (
                "files older than a year or not opened in a month to Old",
                "OlderThan=1 year; Unused=1 month; any; to=Old",
            ),
            ("files named tax or named bill to Bills", "Name=tax, bill; to=Bills"),
            ("screenshots and pdfs to Work", "Name=screenshot, screen shot; Type=.pdf; any; to=Work"),
            ("files older than 2 weeks but newer than a month to Old", "OlderThan=2 weeks; NewerThan=1 month; to=Old"),
            ("everything but older than a week to Old", "Every=; NewerThan=1 week; to=Old"),
        ],
    );
}

#[test]
fn a_thousand_is_not_one() {
    check(
        Lang::English,
        &[
            ("files bigger than 1,000 MB to Big", "LargerThan=1 GB; to=Big"),
            ("files bigger than 1.5 GB to Big", "LargerThan=1500 MB; to=Big"),
            ("files bigger than 0.125 GB to Big", "LargerThan=125 MB; to=Big"),
        ],
    );
    check(Lang::German, &[("bilder größer als 1.000 MB in den Papierkorb", "Type=images; LargerThan=1 GB; trash")]);
}

#[test]
fn the_trash_folder_is_the_trash() {
    check(
        Lang::English,
        &[("move pdfs to the Trash folder", "Type=.pdf; trash"), ("pdfs to trash folder", "Type=.pdf; trash")],
    );
}

#[test]
fn keep_leaves_files_where_they_are() {
    check(
        Lang::English,
        &[
            ("trash files, keep pdfs", "NotType=.pdf; trash"),
            ("trash pdfs, keep invoices", "Type=.pdf; NotName=invoice; trash"),
            ("keep pdfs, trash the rest", "NotType=.pdf; Every=; trash"),
            ("keep the pdfs and trash everything else", "NotType=.pdf; Every=; trash"),
            ("trash everything else but keep pdfs", "Every=; NotType=.pdf; trash"),
            ("keep pdfs but trash the rest", "NotType=.pdf; Every=; trash"),
        ],
    );
    check_bar(Lang::English, &[("keep pdfs in Work", "Type=.pdf; to=Work")]);
    check(Lang::German, &[("lösche alles, behalte pdfs", "Every=; NotType=.pdf; trash")]);
    check(
        Lang::Chinese,
        &[
            ("删除pdf，发票除外", "Type=.pdf; NotName=发票; trash"),
            ("删除发票以外的pdf", "NotName=发票; Type=.pdf; trash"),
        ],
    );
}

#[test]
fn what_no_rule_can_say_is_refused() {
    // Each of these trashed or moved files that the words leave alone.
    let refused = [
        (Lang::English, "do not trash pdfs"),
        (Lang::English, "please do not delete any pdfs"),
        (Lang::English, "do not trash anything"),
        (Lang::English, "do not move pdfs to Work"),
        (Lang::English, "delete everything except duplicates"),
        (Lang::English, "trash pdfs except the newest"),
        (Lang::English, "trash pdfs except the latest ones"),
        (Lang::English, "trash pdfs except old ones"),
        (Lang::English, "trash pdfs except the big ones"),
        (Lang::English, "trash all but the newest pdfs"),
        (Lang::English, "trash pdfs older than 1 year and 6 months"),
        (Lang::English, "trash pdfs larger than 1 MB and 500 KB"),
        (Lang::English, "trash pdfs older than 2 weeks and 3 days"),
        (Lang::English, "trash pdfs modified today"),
        (Lang::English, "make pdf names lowercase"),
        (Lang::English, "trash pdfs save invoices"),
        (Lang::English, "trash pdfs from yesterday"),
        (Lang::English, "trash pdfs from last year"),
        (Lang::English, "trash pdfs from last month"),
        (Lang::English, "trash pdfs since yesterday"),
        (Lang::German, "pdfs von letzter woche löschen"),
        (Lang::English, "rename pdfs to include the date"),
        (Lang::English, "rename pdfs to have the date first"),
        (Lang::English, "move pdfs to \"Old stuff\" and rename them by date"),
        (Lang::German, "pdfs nicht löschen"),
        (Lang::German, "pdfs außer den neuesten löschen"),
        (Lang::Spanish, "no borrar pdfs"),
        (Lang::Spanish, "no mover los pdfs a Work"),
        (Lang::Spanish, "borrar pdfs excepto los más recientes"),
        (Lang::French, "ne pas supprimer les pdfs"),
        (Lang::Portuguese, "não apagar pdfs"),
        (Lang::Chinese, "不要删除pdf"),
        (Lang::Japanese, "PDFを削除しないで"),
        (Lang::Japanese, "PDFをゴミ箱に入れない"),
        (Lang::Hindi, "PDF मत हटाओ"),
    ];
    let taken: Vec<String> = refused
        .iter()
        .filter_map(|(lang, text)| {
            let mut reading = read_in(text, *lang, true, &[]);
            reading.look_in_names(text);
            reading.unknown.is_empty().then(|| format!("{text:?}: {}", say(&reading, text)))
        })
        .collect();
    assert!(taken.is_empty(), "{}", taken.join("\n"));
}

#[test]
fn what_is_left_alone_is_said_in_many_ways() {
    for text in [
        "trash pdfs but not in subfolders",
        "trash pdfs, not the ones in subfolders",
        "trash pdfs excluding subfolders",
        "trash pdfs ignore subfolders",
        "trash pdfs not including subfolders",
        "trash pdfs but not from subfolders",
        "trash pdfs except in subfolders",
        "trash pdfs no subfolders",
        "trash pdfs outside subfolders",
    ] {
        check(Lang::English, &[(text, "Type=.pdf; shallow; trash")]);
    }
    check(
        Lang::English,
        &[
            ("trash pdfs except invoices and drafts", "Type=.pdf; NotName=invoice; NotName=draft; trash"),
            ("trash pdfs other than invoices", "Type=.pdf; NotName=invoice; trash"),
            ("trash pdfs that aren't invoices", "Type=.pdf; NotName=invoice; trash"),
            ("trash pdfs not from today", "Type=.pdf; OlderThan=1 day; trash"),
            ("trash pdfs not from the last week", "Type=.pdf; OlderThan=1 week; trash"),
            ("rename pdfs to lowercase", "Type=.pdf; case=lower"),
            ("rename pdfs to title case", "Type=.pdf; case=title"),
            ("move pdfs to Work please", "Type=.pdf; to=Work"),
            ("move pdfs to Work now", "Type=.pdf; to=Work"),
            ("move pdfs to Work if older than a week", "Type=.pdf; OlderThan=1 week; to=Work"),
            ("move pdfs to Work when older than a week", "Type=.pdf; OlderThan=1 week; to=Work"),
            ("move pdfs to the Bin folder", "Type=.pdf; to=Bin"),
            ("move pdfs to the bin", "Type=.pdf; trash"),
            ("trash pdfs without 'invoice'", "Type=.pdf; NotName=invoice; trash"),
            ("move pdfs to 'Old stuff'", "Type=.pdf; to=Old stuff"),
            ("move today's pdfs to Work", "NewerThan=1 day; Type=.pdf; to=Work"),
        ],
    );
    check_bar(
        Lang::English,
        &[
            ("trash pdfs except in Receipts", "not in:Receipts; Type=.pdf; trash"),
            ("trash pdfs from Receipts", "in:Receipts; Type=.pdf; trash"),
        ],
    );
}

#[test]
fn a_word_for_leaving_alone_still_rules_out_next_to_the_trash() {
    let reading = read_in("borrar todo, dejar los pdfs", Lang::Spanish, true, &[]);
    assert!(reading.unknown.is_empty(), "{:?}", reading.unknown);
    assert!(say(&reading, "borrar todo, dejar los pdfs").contains("NotType=.pdf"));
}

#[test]
fn what_a_rule_cannot_turn_around_is_not_guessed() {
    for text in ["trash PDFs except not opened for 2 weeks", "trash PDFs except not named invoice"] {
        let reading = read_in(text, Lang::English, true, &[]);
        assert!(!reading.unknown.is_empty(), "{text}: {}", say(&reading, text));
    }
}

#[test]
fn half_is_never_six() {
    for (lang, text) in [
        (Lang::Chinese, "把半年前的PDF移到废纸篓"),
        (Lang::Chinese, "把半天前的PDF移到废纸篓"),
        (Lang::Chinese, "把半个月前的PDF移到废纸篓"),
        (Lang::Japanese, "半年以上前のPDFをゴミ箱へ"),
        (Lang::Japanese, "半日より古いPDFをゴミ箱へ"),
    ] {
        let reading = read_in(text, lang, true, &[]);
        let said = say(&reading, text);
        println!("{text}: {said}");
        assert!(
            !said.contains("=6 days") && !said.contains("=6 years") && !said.contains("=6 hours"),
            "{text}: {said}"
        );
    }
}

#[test]
fn old_audit_leftovers_in_other_languages() {
    check_bar(
        Lang::Spanish,
        &[("pasa los pdf a Trabajo", "Type=.pdf; to=Trabajo"), ("pasa de heic a jpg", "Type=.heic; convert=jpg; ?de")],
    );
    check(Lang::Chinese, &[("将PDF移到和平", "Type=.pdf; to=和平"), ("删除上个星期的文件", "?上个星期的")]);
    check(
        Lang::Japanese,
        &[
            ("とまとに移動", "to=とまと"),
            ("かぞくに移動", "to=かぞく"),
            ("PDFをとまとに移動", "Type=.pdf; to=とまと"),
            ("PDFをもやもやフォルダに移動", "Type=.pdf; to=もやもや"),
        ],
    );
    check(
        Lang::Hindi,
        &[("PDF को Work में ले जाएं।", "Type=.pdf; to=Work"), ("पिछले हफ़्ते की फ़ाइलें ट्रैश में डालें", "?पिछले हफ़्ते की")],
    );
}

#[test]
fn sizes_are_read_with_both_separators_and_as_french_writes_them() {
    check(
        Lang::English,
        &[
            ("PDFs over 1,234.5 MB to Big", "Type=.pdf; LargerThan=1234500 KB; to=Big"),
            ("PDFs over 1.234,5 MB to Big", "Type=.pdf; LargerThan=1234500 KB; to=Big"),
            ("files mentioning \"cat or dog\" to Work", "Text=cat or dog; to=Work"),
            ("PDFs from HTTPS://github.com to Work", "Type=.pdf; From=github.com; to=Work"),
        ],
    );
    check(
        Lang::French,
        &[
            ("les pdf de plus de 1 To vers Gros", "Type=.pdf; LargerThan=1 TB; to=Gros"),
            ("les pdf de plus de 10 mo vers Gros", "Type=.pdf; LargerThan=10 MB; to=Gros"),
        ],
    );
}

#[test]
fn everything_keeps_what_narrows_it() {
    // `the rest`, said after what is kept, once trashed the kept files too.
    for text in [
        "keep PDFs and trash the rest",
        "keep the PDFs, trash everything else",
        "trash everything else but keep PDFs",
        "trash everything except PDFs",
        "trash PDFs older than a year, everything",
        "older than a year, trash everything",
        "keep invoices and trash everything",
    ] {
        let rule = read_in(text, Lang::English, true, &[]).said.rule().unwrap();
        let catch_all = format!("{:?}", rule.words).contains("CatchAll");
        let narrowed = !rule.words.is_empty() && !catch_all || rule.only_if != Default::default();
        assert!(narrowed, "{text}: {rule:?}");
    }
}

#[test]
fn quotes_and_lists_inside_a_phrase() {
    // The quotes once stayed in the word, and `or` in it, so that nothing was left out and all went.
    check(
        Lang::English,
        &[
            ("trash pdfs without \u{201c}invoice\u{201d} in the name", "Type=.pdf; NotName=invoice; trash"),
            ("trash pdfs without invoice or receipt in the name", "Type=.pdf; NotName=invoice, receipt; trash"),
            ("trash pdfs without 'invoice' or 'tax' in the name", "Type=.pdf; NotName=invoice, tax; trash"),
            ("trash pdfs with \"invoice\" in the name", "Type=.pdf; Name=invoice; trash"),
            ("trash pdfs without \"paid\" or \"open\" inside", "Type=.pdf; NotText=paid, open; trash"),
            ("trash pdfs with salt and pepper inside", "Type=.pdf; Text=salt and pepper; trash"),
            ("move pdfs into the \"Old\" folder", "Type=.pdf; to=Old"),
        ],
    );
    // Words about names are not the folder that `except Work` leaves out.
    let named = [("trash pdfs not named work", "Type=.pdf; NotName=work; trash")];
    check_bar(Lang::English, &named);
    check_bar(Lang::English, &[("trash pdfs without work in the name", "Type=.pdf; NotName=work; trash")]);
}

#[test]
fn what_is_left_out_between_two_halves_in_other_languages() {
    check(
        Lang::Spanish,
        &[
            ("borrar pdfs sin factura ni recibo en el nombre", "Type=.pdf; NotName=factura, recibo; trash"),
            ("borrar pdfs sin la palabra factura en el nombre", "Type=.pdf; NotName=factura; trash"),
        ],
    );
    check(Lang::French, &[("supprimer les PDF sans « facture » dans le nom", "Type=.pdf; NotName=facture; trash")]);
}

#[test]
fn a_word_left_out_is_never_one_that_says_what_to_leave() {
    // Each of these trashed the files that it was about to leave, or every file.
    check(
        Lang::Spanish,
        &[
            ("borrar pdfs sin abrir", "Type=.pdf; trash; ?abrir"),
            ("borrar todo menos lo de hoy", "Every=; OlderThan=1 day; trash"),
        ],
    );
    check(
        Lang::French,
        &[
            ("supprimer tout sauf ceux d'aujourd'hui", "Every=; OlderThan=1 day; trash"),
            ("supprimer les PDF de plus d'un an", "Type=.pdf; OlderThan=1 year; trash"),
            ("supprimer tout à l'exception des PDF", "Every=; NotType=.pdf; trash"),
            ("supprime pas les PDF", "Type=.pdf; trash; ?pas"),
            ("supprimer les vidéos de plus de 1 000 Mo", "Type=videos; LargerThan=1 GB; trash"),
        ],
    );
    check(
        Lang::German,
        &[
            ("lösche nicht die PDFs", "Type=.pdf; trash; ?nicht"),
            ("lösche alles bis auf PDFs", "Every=; NotType=.pdf; trash"),
            ("lösche alles außer was heute heruntergeladen wurde", "Every=; OlderThan=1 day; trash"),
        ],
    );
    check(
        Lang::Portuguese,
        &[
            ("apagar vídeos de pelo menos 2 GB", "Type=videos; LargerThan=2 GB; trash"),
            ("apagar vídeos pelo menos 2 GB", "Type=videos; LargerThan=2 GB; trash"),
            ("apagar os arquivos que não são imagens", "NotType=images; trash"),
            ("apagar PDFs sem usar", "Type=.pdf; trash; ?usar"),
            ("mover PDFs para Contas de Casa", "Type=.pdf; to=Contas de Casa"),
            ("mover PDFs para Férias de Verão", "Type=.pdf; to=Férias de Verão"),
        ],
    );
}

#[test]
fn a_count_is_not_a_name() {
    // `all but 3 files` once trashed every file without a 3 in its name.
    check(
        Lang::English,
        &[
            ("trash all but 3 files", "trash; ?3"),
            ("trash all pdfs except 2", "Type=.pdf; trash; ?2"),
            ("keep 3 pdfs and trash the rest", "Type=.pdf; Every=; trash; ?3"),
            ("trash pdfs except 2024", "Type=.pdf; NotName=2024; trash"),
        ],
    );
    check_bar(Lang::English, &[("trash all but one pdf", "Type=.pdf; trash; ?one")]);
}

#[test]
fn a_name_is_not_cut_at_a_particle() {
    // Each of these lost the start of the name, and `はがき` became every file with `き` in its name.
    check(
        Lang::Japanese,
        &[
            ("PDFをのりものに移動", "Type=.pdf; to=のりもの"),
            ("PDFをはがきに移動", "Type=.pdf; to=はがき"),
            ("PDFをがっこうに移動", "Type=.pdf; to=がっこう"),
            ("PDFをえいがに移動", "Type=.pdf; to=えいが"),
            ("PDFはのりものに移動", "Type=.pdf; to=のりもの"),
            ("PDFを家族写真に移動", "Type=.pdf; to=家族写真"),
            ("PDFを旅行の写真に移動", "Type=.pdf; to=旅行の写真"),
            ("PDFを音楽の思い出に移動", "Type=.pdf; to=音楽の思い出"),
            ("はがきを含むPDFを削除", "Name=はがき; Type=.pdf; trash"),
            ("がっこう以外のPDFを削除", "NotName=がっこう; Type=.pdf; trash"),
            ("はがきという名前のファイルを削除", "Name=はがき; trash"),
            ("画像とPDF以外を削除", "NotType=images, .pdf; trash"),
        ],
    );
    // The first of two closing words can be a part of the name.
    check(
        Lang::Chinese,
        &[
            ("删除名称包含目的的PDF", "Name=目的; Type=.pdf; trash"),
            ("删除名称包含目的地的PDF", "Name=目的地; Type=.pdf; trash"),
            ("把PDF移到高中", "Type=.pdf; to=高中"),
            ("把PDF移到账单中", "Type=.pdf; to=账单"),
        ],
    );
    // A folder that is there is meant whole.
    let place = |name: &str| Place { names: vec![name.to_owned()], saved: false };
    let places = [place("邻里"), place("公司别墅"), place("削除済み")];
    for (lang, text, wanted) in [
        (Lang::Chinese, "把PDF移到邻里", "Type=.pdf; to=邻里"),
        (Lang::Chinese, "把PDF移到公司别墅", "Type=.pdf; to=公司别墅"),
        (Lang::Japanese, "PDFを削除済みに移動", "Type=.pdf; to=削除済み"),
    ] {
        assert_eq!(say(&read_in(text, lang, true, &places), text), wanted, "{text}");
    }
}

#[test]
fn what_is_kept_or_left_out_never_goes_to_the_trash() {
    // `把PDF留下，其他删掉` trashed the PDFs.
    for text in ["把PDF留下，其他删掉", "PDF保留，其他删除", "把PDF留下其他全部删掉"] {
        let reading = read_in(text, Lang::Chinese, true, &[]);
        assert!(!reading.unknown.is_empty(), "{text}: {}", say(&reading, text));
    }
    check(
        Lang::Chinese,
        &[
            ("保留PDF，删除其他", "NotType=.pdf; Every=; trash"),
            ("除了发票外删除所有PDF", "NotName=发票; Type=.pdf; trash"),
            ("除了发票以外删除所有PDF", "NotName=发票; Type=.pdf; trash"),
            ("删除超过30天的PDF；发票除外", "OlderThan=30 days; Type=.pdf; NotName=发票; trash"),
            ("删除PDF（发票除外）", "Type=.pdf; NotName=发票; trash"),
            ("删除名称不含发票和合同的PDF", "NotName=发票; NotName=合同; Type=.pdf; trash"),
        ],
    );
    check(
        Lang::Japanese,
        &[
            ("PDFを削除。請求書は除く", "Type=.pdf; NotName=請求書; trash"),
            ("請求書ではないPDFを削除", "NotName=請求書; Type=.pdf; trash"),
        ],
    );
    check(
        Lang::Hindi,
        &[
            ("बिल छोड़कर सभी PDF हटाएँ", "NotName=बिल; Type=.pdf; trash"),
            ("बिल के सिवा सभी PDF हटाएँ", "NotName=बिल; Type=.pdf; trash"),
        ],
    );
    let text = "PDF ना हटाओ";
    assert!(!read_in(text, Lang::Hindi, true, &[]).unknown.is_empty(), "{text}");
}

#[test]
fn numbers_in_other_scripts_are_read_whole() {
    check(
        Lang::Chinese,
        &[
            ("删除超过三十天的PDF", "OlderThan=30 days; Type=.pdf; trash"),
            ("删除一百天前的PDF", "OlderThan=100 days; Type=.pdf; trash"),
            ("删除超过３０天的ＰＤＦ", "OlderThan=30 days; Type=.pdf; trash"),
            ("删除大于一百MB的PDF", "LargerThan=100 MB; Type=.pdf; trash"),
            ("删除大于100兆的视频", "LargerThan=100 MB; Type=videos; trash"),
        ],
    );
    check(
        Lang::Japanese,
        &[
            ("十五日より古いPDFを削除", "OlderThan=15 days; Type=.pdf; trash"),
            ("１．５ＧＢより大きい動画を削除", "LargerThan=1500 MB; Type=videos; trash"),
        ],
    );
    check(
        Lang::Hindi,
        &[
            ("३० दिन से पुरानी PDF हटाएँ", "OlderThan=30 days; Type=.pdf; trash"),
            ("तीस दिन से पुरानी PDF हटाएँ", "OlderThan=30 days; Type=.pdf; trash"),
            ("१०० एमबी से बड़े वीडियो हटाएँ", "LargerThan=100 MB; Type=videos; trash"),
        ],
    );
}

#[test]
fn a_folder_said_before_the_files_or_before_thanks_is_only_its_name() {
    // The files that followed were part of the name, so every file of that age went there.
    check(
        Lang::Spanish,
        &[
            ("mover a Trabajo todas las fotos", "Type=images; to=Trabajo"),
            ("mover pdfs a Trabajo por favor", "Type=.pdf; to=Trabajo"),
            ("mover pdfs a Trabajo, gracias", "Type=.pdf; to=Trabajo"),
            ("mover pdfs a Trabajo si tienen más de un año", "Type=.pdf; OlderThan=1 year; to=Trabajo"),
            ("mover pdfs a Copia de documentos", "Type=.pdf; to=Copia de documentos"),
        ],
    );
    check(
        Lang::German,
        &[
            ("nach Archiv alle PDFs älter als ein Jahr", "Type=.pdf; OlderThan=1 year; to=Archiv"),
            ("verschiebe nach Archiv bitte alle PDFs", "Type=.pdf; to=Archiv"),
            ("in den Ordner Archiv alle Bilder verschieben", "Type=images; to=Archiv"),
            ("verschiebe PDFs nach Arbeit bitte", "Type=.pdf; to=Arbeit"),
        ],
    );
    check(Lang::French, &[("déplacer les PDF vers Travail s’il vous plaît", "Type=.pdf; to=Travail")]);
    check(Lang::Portuguese, &[("mover para Trabalho todos os PDFs", "Type=.pdf; to=Trabalho")]);
    check(Lang::English, &[("move to Archive all the pdfs", "Type=.pdf; to=Archive")]);
}

#[test]
fn what_follows_except_is_a_name_only_if_it_can_be_one() {
    // `need` was left out as a name, so that all that was needed went.
    check(
        Lang::English,
        &[
            ("trash pdfs except what I need", "Type=.pdf; trash; ?need"),
            ("trash pdfs except files I made", "Type=.pdf; trash; ?made"),
            ("trash files about a week old", "OlderThan=1 week; trash; ?about"),
        ],
    );
    check_bar(
        Lang::English,
        &[
            // And never the other way round, as a name to look for.
            ("trash pdfs except ones I use", "Type=.pdf; trash; ?use"),
            ("trash non pdfs", "Type=.pdf; trash; ?non"),
            ("undo trash pdfs", "Type=.pdf; trash; ?undo"),
            ("should I delete pdfs?", "Type=.pdf; trash; ?should"),
        ],
    );
}

#[test]
fn what_is_kept_goes_on_after_and() {
    // Today's files are kept too, and were the ones that went to the Trash.
    check(Lang::Spanish, &[("borrar todo excepto pdfs y lo de hoy", "Every=; NotType=.pdf; OlderThan=1 day; trash")]);
    check(
        Lang::German,
        &[("lösche alles außer PDFs und alles von heute", "Every=; NotType=.pdf; OlderThan=1 day; trash")],
    );
}

#[test]
fn of_two_ages_or_sizes_the_narrower_counts() {
    // The last one once counted, which took files that were a month old and not a year.
    check(
        Lang::English,
        &[
            ("trash pdfs older than a year but not from last month", "Type=.pdf; OlderThan=1 year; trash"),
            ("trash pdfs older than a month, older than a year", "Type=.pdf; OlderThan=1 year; trash"),
            ("trash pdfs newer than a week and newer than a year", "Type=.pdf; NewerThan=1 week; trash"),
            ("trash pdfs over 1 GB and over 500 KB", "Type=.pdf; LargerThan=1 GB; trash"),
            ("trash pdfs under 1 MB and under 2 GB", "Type=.pdf; SmallerThan=1 MB; trash"),
        ],
    );
}

#[test]
fn a_kind_of_file_is_not_a_website() {
    check(
        Lang::English,
        &[
            ("trash pdfs not from photos", "Type=.pdf, images; trash; ?from"),
            ("remove red from pdfs", "Type=.pdf; trash; ?red from"),
            ("move pdfs from github to Old", "Type=.pdf; From=github; to=Old"),
        ],
    );
}
