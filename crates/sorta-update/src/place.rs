//! Where the app is installed, and how to replace it there.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use semver::Version;
use sorta_core::Result;

use crate::{Release, Step, failed, run};

/// An installed app that can be replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum App {
    /// `Sorta.app`
    Mac(PathBuf),
    /// The folder that install.sh unpacks an AppImage to
    Unpacked(PathBuf),
    /// One file
    AppImage(PathBuf),
    /// The folder of the setup program
    Windows(PathBuf),
}

impl App {
    pub fn path(&self) -> &Path {
        match self {
            App::Mac(path) | App::Unpacked(path) | App::AppImage(path) | App::Windows(path) => path,
        }
    }

    pub fn program(&self) -> PathBuf {
        match self {
            App::Mac(path) => path.join("Contents/MacOS/sorta-app"),
            App::Unpacked(path) => path.join("usr/bin/sorta-app"),
            App::AppImage(path) => path.clone(),
            App::Windows(path) => path.join("sorta-app.exe"),
        }
    }

    /// The `sorta` command inside.
    pub fn command(&self) -> Option<PathBuf> {
        match self {
            App::Mac(path) => Some(path.join("Contents/Resources/bin/sorta")),
            App::Unpacked(path) => Some(path.join("usr/share/sorta-app/bin/sorta")),
            App::AppImage(_) => None,
            App::Windows(path) => Some(path.join("bin").join("sorta.exe")),
        }
    }

    /// The app this process is.
    pub fn running() -> Option<Self> {
        let program = std::env::current_exe().ok()?.canonicalize().ok()?;
        if cfg!(target_os = "linux")
            && let Some(image) = std::env::var_os("APPIMAGE").map(PathBuf::from)
            && std::env::var_os("APPDIR").is_some_and(|dir| program.starts_with(dir))
        {
            return image.is_file().then_some(App::AppImage(image));
        }
        Self::around(&program)
    }

    /// The app that a `sorta` command came with.
    pub fn of_command(program: &Path) -> Option<Self> {
        Self::around(program).or_else(|| {
            // A copy, in the folder where the app and the install scripts put one.
            let home = std::env::home_dir()?;
            let dir = if cfg!(windows) {
                PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Microsoft").join("WindowsApps")
            } else {
                home.join(".local/bin")
            };
            if program.parent()?.canonicalize().ok()? != dir.canonicalize().ok()? {
                return None;
            }
            Self::usual(&home).into_iter().find(|app| app.program().is_file())
        })
    }

    /// The places the install scripts use.
    fn usual(home: &Path) -> Vec<Self> {
        if cfg!(target_os = "macos") {
            return vec![App::Mac("/Applications/Sorta.app".into()), App::Mac(home.join("Applications/Sorta.app"))];
        }
        if cfg!(windows) {
            return registered().map(App::Windows).into_iter().collect();
        }
        let data = std::env::var_os("XDG_DATA_HOME").filter(|dir| !dir.is_empty()).map(PathBuf::from);
        vec![App::Unpacked(data.unwrap_or_else(|| home.join(".local/share")).join("sorta-app"))]
    }

    /// The app that has this program inside. The path has no links in it.
    fn around(program: &Path) -> Option<Self> {
        if cfg!(windows) {
            let root = registered()?;
            return program.starts_with(root.canonicalize().ok()?).then_some(App::Windows(root));
        }
        let mut dirs = program.ancestors().skip(1);
        if !cfg!(target_os = "macos") {
            return dirs.find(|dir| dir.join("AppRun").is_file()).map(|dir| App::Unpacked(dir.into()));
        }
        // Only Sorta's own app: the command can be inside another one, which an update must not replace.
        let app = dirs.find(|dir| dir.extension().is_some_and(|extension| extension == "app"))?;
        if !app.join("Contents/MacOS/sorta-app").is_file() {
            return None;
        }
        // A Mac runs a new download from a copy that can't be changed, and a disk image can't either.
        let fixed = app.starts_with("/Volumes") || app.components().any(|part| part.as_os_str() == "AppTranslocation");
        (!fixed).then(|| App::Mac(app.into()))
    }

    /// The version on disk now. The one that runs may be older.
    pub fn version(&self) -> Option<Version> {
        version_of(&self.command()?).ok()
    }

    /// A folder on the same disk, so that a rename can replace the app. `purpose` keeps the app and
    /// the command out of each other's way.
    pub fn workspace(&self, purpose: &str) -> PathBuf {
        let name = self.path().file_name().unwrap_or_default().to_string_lossy();
        self.path().with_file_name(format!(".{name}.update-{purpose}"))
    }

    /// Downloads a version into `workspace` and gets it ready to replace the app.
    pub fn stage(&self, release: &Release, workspace: &Path, progress: &mut dyn FnMut(Step)) -> Result<PathBuf> {
        std::fs::remove_dir_all(workspace).ok();
        std::fs::create_dir(workspace).map_err(|e| failed(format!("{}: {e}", workspace.display())))?;
        let result = self.unpack(release, workspace, progress);
        if result.is_err() {
            std::fs::remove_dir_all(workspace).ok();
        }
        result
    }

    fn unpack(&self, release: &Release, workspace: &Path, progress: &mut dyn FnMut(Step)) -> Result<PathBuf> {
        let arch = std::env::consts::ARCH;
        let mut download = |name: String| {
            let file = workspace.join(&name);
            let done = release.download(&name, &file, progress).map(|()| file);
            // What is left is unpacking and checking, and on Windows the setup.
            progress(Step::Installing);
            done
        };
        let new = match self {
            App::Mac(_) => {
                let image = download(format!("sorta-app-macos-{arch}.dmg"))?;
                let new = workspace.join("Sorta.app");
                copy_from_image(&image, &workspace.join("disk"), &new)?;
                std::fs::remove_file(&image).ok();
                run(Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(&new))?;
                App::Mac(new)
            }
            App::Unpacked(_) => {
                let image = download(format!("sorta-app-linux-{arch}.AppImage"))?;
                make_executable(&image)?;
                run(Command::new(&image).arg("--appimage-extract").current_dir(workspace))?;
                std::fs::remove_file(&image).ok();
                let new = workspace.join("squashfs-root");
                run(Command::new("chmod").args(["-R", "u+rwX,go+rX"]).arg(&new))?;
                App::Unpacked(new)
            }
            App::AppImage(_) => {
                let image = download(format!("sorta-app-linux-{arch}.AppImage"))?;
                make_executable(&image)?;
                App::AppImage(image)
            }
            App::Windows(_) => return download(format!("sorta-app-windows-{arch}-setup.exe")),
        };
        if !new.program().is_file() {
            return Err(failed("the download has no app in it"));
        }
        // Also shows that it runs on this computer.
        if let Some(command) = new.command()
            && version_of(&command)? != release.version
        {
            return Err(failed("the download is another version"));
        }
        Ok(new.path().to_path_buf())
    }

    /// Puts a staged version in the place of this one. If that fails, this one stays.
    pub fn replace(&self, new: &Path, version: &Version) -> Result<()> {
        let path = self.path();
        match self {
            App::Windows(_) => {
                // This also closes the app.
                run(Command::new(new).args(["--quiet", "--no-launch"]))?;
                if self.version().as_ref() == Some(version) { Ok(()) } else { Err(failed("the setup did nothing")) }
            }
            App::AppImage(_) => std::fs::rename(new, path).map_err(failed),
            App::Mac(_) | App::Unpacked(_) => {
                if !new.is_dir() {
                    return Err(failed("the new version is gone"));
                }
                let old = new.with_file_name("old");
                std::fs::rename(path, &old).map_err(failed)?;
                std::fs::rename(new, path).map_err(|e| {
                    std::fs::rename(&old, path).ok();
                    failed(e)
                })
            }
        }
    }

    /// Replaces the app and goes on as the new version. On Windows, another program does the rest.
    pub(crate) fn switch(&self, new: &Path, version: &Version, args: Vec<OsString>) -> Result<()> {
        if let (App::Windows(root), Some(command)) = (self, self.command()) {
            // Outside the app's folder, because the setup closes everything that runs from there.
            let helper = new.with_file_name("sorta-update.exe");
            std::fs::copy(command, &helper).map_err(failed)?;
            let mut command = Command::new(helper);
            command.arg("finish-update").arg(root).arg(new).arg(version.to_string()).arg("--").args(args);
            return start(&mut command);
        }
        self.replace(new, version)?;
        if let App::Mac(_) = self {
            // The running program is in there, which a Mac doesn't mind. See `came_by_exec`.
            std::fs::remove_dir_all(new.with_file_name("old")).ok();
            return self.open_after_exit(&args);
        }
        become_program(Command::new(self.program()).args(args))
    }

    /// Whether this process took over from the old version by `exec`, which is how 0.12.0 and
    /// earlier updated. A Mac keeps such a process apart from the program it now runs, and shows
    /// no icon in the menu bar for it. They left the old app behind, which tells it apart.
    pub(crate) fn came_by_exec(&self) -> bool {
        let old = self.workspace("app").join("old");
        // Only true once: if it can't be deleted, starting again would never end.
        matches!(self, App::Mac(_)) && old.is_dir() && std::fs::remove_dir_all(old).is_ok()
    }

    /// Opens the app, as Finder would, once this process has ended. Only for a Mac.
    pub(crate) fn open_after_exit(&self, args: &[OsString]) -> Result<()> {
        // `$0` is this process and `$1` the app. It gives up after a minute. `open` would only
        // bring the old process forward while the system still lists it.
        let script = r#"app=$1; shift; i=0
while kill -0 "$0" 2>/dev/null && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done
i=0
while /usr/bin/lsappinfo find "pid=$0" 2>/dev/null | grep -q ASN && [ $i -lt 100 ]; do sleep 0.02; i=$((i+1)); done
if [ -n "${SORTA_DIR:-}" ]; then exec /usr/bin/open --env "SORTA_DIR=$SORTA_DIR" "$app" --args "$@"; fi
exec /usr/bin/open "$app" --args "$@"
"#;
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]).arg(std::process::id().to_string()).arg(self.path()).args(args);
        start(&mut command)
    }

    /// Linux loses track of a program whose folder was replaced while it ran, so this uses the path.
    pub(crate) fn start_after_exit(&self) -> Result<()> {
        // `$0` is this process. It gives up after a minute, in case this process never ends.
        let wait =
            "i=0; while kill -0 \"$0\" 2>/dev/null && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done; exec \"$1\"";
        let mut command = Command::new("/bin/sh");
        command.args(["-c", wait]).arg(std::process::id().to_string()).arg(self.program());
        start(&mut command)
    }
}

/// Starts a program that outlives this one.
pub(crate) fn start(command: &mut Command) -> Result<()> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, crate::CREATE_NO_WINDOW);
    command.spawn().map(drop).map_err(failed)
}

#[cfg(unix)]
fn become_program(command: &mut Command) -> Result<()> {
    Err(failed(std::os::unix::process::CommandExt::exec(command)))
}

#[cfg(not(unix))]
fn become_program(command: &mut Command) -> Result<()> {
    start(command)
}

fn version_of(command: &Path) -> Result<Version> {
    let text = run(Command::new(command).args(["version", "--json"]))?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(failed)?;
    Version::parse(value["result"]["version"].as_str().unwrap_or_default()).map_err(failed)
}

fn copy_from_image(image: &Path, disk: &Path, new: &Path) -> Result<()> {
    const HDIUTIL: &str = "/usr/bin/hdiutil";
    std::fs::create_dir(disk).map_err(failed)?;
    let attach = ["attach", "-quiet", "-nobrowse", "-readonly", "-mountpoint"];
    run(Command::new(HDIUTIL).args(attach).arg(disk).arg(image))?;
    let copied = run(Command::new("/usr/bin/ditto").arg(disk.join("Sorta.app")).arg(new));
    let detached = run(Command::new(HDIUTIL).args(["detach", "-quiet", "-force"]).arg(disk));
    // Why the copy failed says more than why the image then stayed.
    copied?;
    detached.map(drop)
}

fn make_executable(file: &Path) -> Result<()> {
    #[cfg(unix)]
    std::fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(failed)?;
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}

/// Where the setup program installed the app.
#[cfg(windows)]
fn registered() -> Option<PathBuf> {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\io.github.electr1fy0.sorta";
    let root = windows_registry::CURRENT_USER.open(KEY).ok()?.get_string("InstallLocation").ok()?;
    Some(PathBuf::from(root))
}

#[cfg(not(windows))]
fn registered() -> Option<PathBuf> {
    None
}
