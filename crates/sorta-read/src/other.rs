//! Tesseract, and `pdftoppm` from Poppler for scanned PDFs. Both are common packages.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Longer than any page takes. A broken file must not hold up a sort for ever.
const PATIENCE: Duration = Duration::from_secs(60);

/// More than any page takes, as text or drawn as a picture.
const MOST_OUTPUT: u64 = 256 * 1024 * 1024;

pub fn picture(path: &Path) -> Option<String> {
    let text = output(tesseract().arg(path).arg("stdout"), None)?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

pub fn pages(path: &Path, pages: u32) -> Option<String> {
    let mut text = String::new();
    for page in 1..=pages {
        let number = page.to_string();
        let mut render = Command::new("pdftoppm");
        render.args(["-r", "200", "-png", "-f", &number, "-l", &number]).arg(path);
        // There is nothing left to draw after the last page.
        let Some(picture) = output(&mut render, None).filter(|picture| !picture.is_empty()) else { break };
        let read = output(tesseract().args(["stdin", "stdout"]), Some(picture))?;
        text += &String::from_utf8_lossy(&read);
        text.push('\n');
    }
    (!text.is_empty()).then_some(text)
}

#[cfg(not(target_os = "macos"))]
pub fn missing() -> Option<&'static str> {
    let found = tesseract().arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status();
    let why = "To read text in pictures and scans, install Tesseract (the tesseract-ocr package)";
    (!found.is_ok_and(|status| status.success())).then_some(why)
}

fn tesseract() -> Command {
    let mut command = Command::new("tesseract");
    // Several files are read at once already.
    command.env("OMP_THREAD_LIMIT", "1");
    command
}

/// What a program prints, or `None` if it isn't there, fails or takes too long.
fn output(command: &mut Command, input: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
    let mut child = command.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let writer = child.stdin.take().zip(input);
    let writer = writer.map(|(mut to, data)| std::thread::spawn(move || std::io::Write::write_all(&mut to, &data)));
    let from = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        from.take(MOST_OUTPUT + 1).read_to_end(&mut out).map(|_| out)
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if start.elapsed() > PATIENCE {
            _ = child.kill();
            _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    if let Some(writer) = writer {
        _ = writer.join();
    }
    let out = reader.join().ok()?.ok()?;
    (status.success() && out.len() as u64 <= MOST_OUTPUT).then_some(out)
}
