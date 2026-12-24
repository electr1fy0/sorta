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
        let reading = read_in(text, lang, true);
        let said = say(&reading, text);
        assert!(reading.unknown.is_empty() && reading.said.trash, "{lang:?}: {said}");
        assert!(said.contains("OlderThan=30 days") && said.contains("Type=.pdf"), "{lang:?}: {said}");
    }
}
