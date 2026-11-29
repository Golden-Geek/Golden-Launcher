use std::{
    ffi::CString,
    fs::{self, File},
    io::Read,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
};

use walkdir::WalkDir;

use crate::{
    catalog::AppId,
    releases::{PackageKind, Release, Target, version},
};

use super::{InstallResult, Installed, Origin, same_version};

fn bundle_id(id: AppId) -> &'static str {
    match id {
        AppId::Chataigne => "benkuper.Chataigne",
        AppId::Chataigne2 => "com.goldengeek.chataigne2",
        AppId::MapGyver => "com.goldengeek.mapgyver",
        AppId::MapGyver2 => "com.goldengeek.mapgyver2",
        AppId::Blux => "benkuper.Blux",
        AppId::BlinderKitten => "norbertrostaing.BlinderKitten",
        AppId::BenTo => "benkuper.Bento",
        AppId::Lgml => "benkuper.LGML",
        AppId::SnoringPony => "boherm.SnoringPony",
    }
}

fn user_applications() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications"))
}

fn bundle(id: AppId, path: PathBuf) -> Option<(Installed, PathBuf)> {
    if path.extension()?.to_str()? != "app" || !path.is_dir() {
        return None;
    }
    let info = plist::Value::from_file(path.join("Contents/Info.plist")).ok()?;
    let fields = info.as_dictionary()?;
    let value = |key| fields.get(key).and_then(plist::Value::as_string);
    let identifier = value("CFBundleIdentifier")?;
    let display_name = value("CFBundleDisplayName").or_else(|| value("CFBundleName"));
    if !matches_bundle(id, identifier, display_name) {
        return None;
    }
    let found = ["CFBundleShortVersionString", "CFBundleVersion"]
        .into_iter()
        .filter_map(value)
        .find(|value| version(value).is_some())?;
    let executable = value("CFBundleExecutable")?;
    if Path::new(executable).file_name()?.to_str()? != executable {
        return None;
    }
    let binary = path.join("Contents/MacOS").join(executable);
    binary.is_file().then_some((
        Installed {
            version: found.into(),
            can_uninstall: true,
            path,
            origin: Origin::Native,
        },
        binary,
    ))
}

fn matches_bundle(id: AppId, identifier: &str, display_name: Option<&str>) -> bool {
    // MapGyver 2's ZIP uses the legacy bundle ID and identifies itself by name.
    if identifier.eq_ignore_ascii_case(bundle_id(AppId::MapGyver)) {
        return match id {
            AppId::MapGyver => display_name == Some("MapGyver"),
            AppId::MapGyver2 => display_name == Some("MapGyver 2"),
            _ => false,
        };
    }
    identifier.eq_ignore_ascii_case(bundle_id(id))
}

pub fn versions(id: AppId, _: &Path, _: Target) -> Vec<Installed> {
    let roots = user_applications()
        .into_iter()
        .chain([PathBuf::from("/Applications")]);
    roots
        .filter_map(|root| fs::read_dir(root).ok())
        .flatten()
        .filter_map(|entry| bundle(id, entry.ok()?.path()).map(|(app, _)| app))
        .collect()
}

fn mac_arch(target: Target) -> (&'static str, u32) {
    match target {
        Target::MacIntel => ("x86_64", 0x0100_0007),
        Target::MacSilicon => ("arm64", 0x0100_000c),
        _ => unreachable!("macOS target"),
    }
}

fn mach_supports(path: &Path, target: Target) -> Option<bool> {
    let mut file = File::open(path).ok()?;
    let mut header = [0; 8];
    file.read_exact(&mut header).ok()?;
    let parse = match &header[..4] {
        [0xcf, 0xfa, 0xed, 0xfe] | [0xbe, 0xba, 0xfe, 0xca] | [0xbf, 0xba, 0xfe, 0xca] => {
            u32::from_le_bytes
        }
        [0xfe, 0xed, 0xfa, 0xcf] | [0xca, 0xfe, 0xba, 0xbe] | [0xca, 0xfe, 0xba, 0xbf] => {
            u32::from_be_bytes
        }
        _ => return Some(false),
    };
    let field = parse(header[4..].try_into().ok()?);
    let (_, cpu) = mac_arch(target);
    if matches!(header[0], 0xcf | 0xfe) {
        return Some(field == cpu);
    }
    let stride = if header[0] == 0xbf || header[3] == 0xbf {
        32
    } else {
        20
    };
    if field == 0 || field > 64 {
        return Some(false);
    }
    for _ in 0..field {
        let mut entry = [0; 32];
        file.read_exact(&mut entry[..stride]).ok()?;
        if parse(entry[..4].try_into().ok()?) == cpu {
            return Some(true);
        }
    }
    Some(false)
}

fn run(command: &mut Command, label: &str) -> Result<(), String> {
    let output = command
        .output()
        .map_err(|error| format!("{label} ({error})."))?;
    if !output.status.success() {
        let details = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{label} ({})",
            details.trim().chars().take(350).collect::<String>()
        ));
    }
    Ok(())
}

fn quarantine(path: &Path) -> Result<(), String> {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    run(
        Command::new("/usr/bin/xattr")
            .args(["-w", "com.apple.quarantine"])
            .arg(format!("0081;{timestamp:x};Golden Launcher;"))
            .arg(path),
        "Could not mark the download for Gatekeeper",
    )
}

fn validate_pkg(id: AppId, path: &Path, release: &Release, target: Target) -> Result<(), String> {
    if id == AppId::MapGyver2 {
        return Err(
            "MapGyver 2 requires a disk image with its own bundle identity and destination.".into(),
        );
    }
    let work = tempfile::tempdir().map_err(|error| error.to_string())?;
    let expanded = work.path().join("expanded");
    run(
        Command::new("/usr/sbin/pkgutil")
            .arg("--expand")
            .arg(path)
            .arg(&expanded),
        "Could not inspect the installer package",
    )?;
    let distribution = expanded.join("Distribution");
    if distribution.is_file() {
        let xml = fs::read_to_string(distribution).map_err(|error| error.to_string())?;
        let doc = roxmltree::Document::parse(&xml).map_err(|error| error.to_string())?;
        for arch in doc
            .descendants()
            .filter(|node| node.has_tag_name("options"))
            .filter_map(|node| node.attribute("hostArchitectures"))
        {
            if !arch
                .split(',')
                .any(|arch| arch.trim() == mac_arch(target).0)
            {
                return Err("The installer package targets a different macOS architecture.".into());
            }
        }
    }
    for info in WalkDir::new(&expanded)
        .max_depth(4)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name() == "PackageInfo")
    {
        let xml = fs::read_to_string(info.path()).map_err(|error| error.to_string())?;
        let doc = roxmltree::Document::parse(&xml).map_err(|error| error.to_string())?;
        let found = doc
            .descendants()
            .filter(|node| node.has_tag_name("bundle"))
            .any(|node| {
                node.attribute("CFBundleIdentifier")
                    .or_else(|| node.attribute("id"))
                    .is_some_and(|found| found.eq_ignore_ascii_case(bundle_id(id)))
                    && ["CFBundleShortVersionString", "CFBundleVersion"]
                        .into_iter()
                        .filter_map(|key| node.attribute(key))
                        .any(|found| same_version(found, &release.version))
            });
        if found {
            return Ok(());
        }
    }
    Err("The installer does not declare the expected app identity and version.".into())
}

struct MountedImage(PathBuf);

impl Drop for MountedImage {
    fn drop(&mut self) {
        let _ = Command::new("/usr/bin/hdiutil")
            .arg("detach")
            .arg(&self.0)
            .output();
    }
}

fn install_dmg(id: AppId, image: &Path, release: &Release, target: Target) -> Result<(), String> {
    let volume = tempfile::tempdir().map_err(|error| error.to_string())?;
    run(
        Command::new("/usr/bin/hdiutil")
            .args(["attach", "-readonly", "-nobrowse", "-mountpoint"])
            .arg(volume.path())
            .arg(image),
        "Could not mount the disk image",
    )?;
    let mounted = MountedImage(volume.path().to_owned());
    install_bundle(id, &mounted.0, release, target)
}

fn install_zip(id: AppId, archive: &Path, release: &Release, target: Target) -> Result<(), String> {
    let extracted = tempfile::tempdir().map_err(|error| error.to_string())?;
    run(
        Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(archive)
            .arg(extracted.path()),
        "Could not extract the macOS application archive",
    )?;
    install_bundle(id, extracted.path(), release, target)
}

fn install_bundle(id: AppId, root: &Path, release: &Release, target: Target) -> Result<(), String> {
    let app_dir = user_applications().ok_or("Could not find the user's Applications directory.")?;
    fs::create_dir_all(&app_dir)
        .map_err(|error| format!("Could not create ~/Applications ({error})."))?;
    let expected = |path| {
        bundle(id, path).filter(|(app, executable)| {
            same_version(&app.version, &release.version)
                && mach_supports(executable, target) == Some(true)
        })
    };
    let (source, _) = fs::read_dir(root).map_err(|error| error.to_string())?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .find_map(|entry| expected(entry.path()))
        .ok_or("The download has no app bundle matching the published identity, architecture, and version.")?;
    let filename = format!("{}.app", id.executable());
    let stage = tempfile::tempdir_in(&app_dir).map_err(|error| error.to_string())?;
    let staged = stage.path().join(&filename);
    let destination = app_dir.join(&filename);
    run(
        Command::new("/usr/bin/ditto")
            .arg(&source.path)
            .arg(&staged),
        "Could not copy the app into ~/Applications",
    )?;
    if expected(staged.clone()).is_none() {
        return Err("The staged app did not pass installation verification.".into());
    }
    quarantine(&staged)?;
    match destination.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() && bundle(id, destination.clone()).is_some() => {
            let from =
                CString::new(staged.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
            let to = CString::new(destination.as_os_str().as_bytes())
                .map_err(|error| error.to_string())?;
            // Exchange the two existing paths atomically on the same volume.
            if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) } != 0 {
                return Err(format!(
                    "Could not replace the app ({})",
                    std::io::Error::last_os_error()
                ));
            }
        }
        Ok(_) => {
            return Err(format!(
                "{} is already occupied by a different app.",
                destination.display()
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::rename(staged, &destination).map_err(|error| error.to_string())?;
        }
        Err(error) => return Err(error.to_string()),
    }
    Ok(())
}

pub fn install(
    id: AppId,
    _: &Path,
    path: &Path,
    release: &Release,
    _: &str,
    _: bool,
    target: Target,
) -> Result<InstallResult, String> {
    quarantine(path)?;
    match release.package.kind {
        PackageKind::Dmg => install_dmg(id, path, release, target)?,
        PackageKind::MacZip => install_zip(id, path, release, target)?,
        PackageKind::Pkg => {
            validate_pkg(id, path, release, target)?;
            run(
                Command::new("/usr/bin/open")
                    .args(["-W", "-n", "-a", "Installer"])
                    .arg(path),
                "Could not open macOS Installer",
            )?;
        }
        _ => {
            return Err("This target requires a macOS package, disk image, or app archive.".into());
        }
    }
    Ok(InstallResult::Finished)
}

pub fn launch(id: AppId, installed: &Installed) -> Result<(), String> {
    let mut command = Command::new("/usr/bin/open");
    if matches!(id, AppId::MapGyver | AppId::MapGyver2) || installed.origin == Origin::RetainedCopy
    {
        command.arg("-n");
    }
    run(
        command.arg(&installed.path),
        "Could not open the installed app",
    )
}

#[cfg(test)]
pub(crate) fn install_on_disposable_runner(
    id: AppId,
    path: &Path,
    release: &Release,
    target: Target,
) -> Result<(), String> {
    if std::env::var("GOLDEN_DISPOSABLE_SMOKE").as_deref() != Ok("1")
        || std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        || std::env::var("RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted")
    {
        return Err(
            "The system package test requires a disposable GitHub-hosted macOS runner.".into(),
        );
    }
    validate_pkg(id, path, release, target)?;
    let status = Command::new("/usr/bin/sudo")
        .args(["-n", "/usr/sbin/installer", "-pkg"])
        .arg(path)
        .args(["-target", "/"])
        .status()
        .map_err(|error| format!("Could not run macOS Installer ({error})."))?;
    if !status.success() {
        return Err(format!("macOS Installer failed with {status}."));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn check_disposable_launch(
    id: AppId,
    installed: &Installed,
    target: Target,
) -> Result<(), String> {
    use std::{thread::sleep, time::Duration};

    let (_, executable) = bundle(id, installed.path.clone())
        .ok_or("The installed application bundle could not be verified.")?;
    if mach_supports(&executable, target) != Some(true) {
        return Err("The installed executable does not contain the expected architecture.".into());
    }
    let executable = executable
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if running_process(&executable)?.is_some() {
        return Err("Chataigne was running before the launch check.".into());
    }
    launch(id, installed)?;
    let pid = (0..40)
        .find_map(|_| {
            sleep(Duration::from_millis(250));
            running_process(&executable).transpose()
        })
        .transpose()?
        .ok_or("The installed Chataigne executable did not start.")?;
    sleep(Duration::from_secs(2));
    if running_process(&executable)? != Some(pid) {
        return Err("Chataigne quit during startup.".into());
    }
    println!("Launched Chataigne {} (PID {pid}).", installed.version);
    let status = Command::new("/bin/kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .map_err(|error| error.to_string())?;
    if !status.success() {
        return Err(format!("Could not stop the test application ({status})."));
    }
    for _ in 0..40 {
        sleep(Duration::from_millis(250));
        if running_process(&executable)?.is_none() {
            return Ok(());
        }
    }
    Err("Chataigne did not exit after the launch check.".into())
}

#[cfg(test)]
fn running_process(executable: &Path) -> Result<Option<u32>, String> {
    let name = executable
        .file_name()
        .ok_or("The executable has no name.")?;
    let output = Command::new("/usr/bin/pgrep")
        .arg("-x")
        .arg(name)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    if !output.status.success() {
        return Err(format!(
            "Could not read the running processes ({}).",
            output.status
        ));
    }
    for pid in String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().parse::<i32>().ok())
    {
        let mut buffer = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // libproc writes the running executable's native path into caller-owned storage.
        let found =
            unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
        if found > 0 {
            let path = buffer.split(|byte| *byte == 0).next().unwrap_or_default();
            if Path::new(std::ffi::OsStr::from_bytes(path)) == executable {
                return Ok(Some(pid as u32));
            }
        }
    }
    Ok(None)
}

pub fn uninstall(id: AppId, _: &Path, installed: &Installed) -> Result<InstallResult, String> {
    if bundle(id, installed.path.clone()).is_none() {
        return Err("The app bundle could not be verified.".into());
    }
    trash::delete(&installed.path)
        .map_err(|error| format!("Could not move the app to Trash ({error})."))?;
    Ok(InstallResult::Finished)
}

pub fn can_retain(installed: &Installed) -> bool {
    installed
        .path
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_dir())
}

pub fn read_copy(id: AppId, directory: &Path) -> Option<Installed> {
    bundle(id, directory.join(format!("{}.app", id.executable()))).map(|(app, _)| app)
}

pub fn copy_installed(id: AppId, installed: &Installed, directory: &Path) -> Result<(), String> {
    let path = directory.join(format!("{}.app", id.executable()));
    run(
        Command::new("/usr/bin/ditto")
            .arg(&installed.path)
            .arg(path),
        "Could not copy the installed app",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapgyver_versions_use_distinct_names_and_destinations() {
        let shared = bundle_id(AppId::MapGyver);
        assert!(matches_bundle(AppId::MapGyver, shared, Some("MapGyver")));
        assert!(!matches_bundle(AppId::MapGyver2, shared, Some("MapGyver")));
        assert!(matches_bundle(AppId::MapGyver2, shared, Some("MapGyver 2")));
        assert!(!matches_bundle(AppId::MapGyver, shared, Some("MapGyver 2")));
        assert_ne!(AppId::MapGyver.executable(), AppId::MapGyver2.executable());
    }

    #[test]
    fn macos_bundle_can_be_kept_and_removed_independently() {
        let work = tempfile::tempdir().unwrap();
        let id = AppId::Chataigne;
        let original = work.path().join("Chataigne.app");
        let binary = original.join("Contents/MacOS/Chataigne");
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::write(binary, b"fixture").unwrap();
        let fields = plist::Dictionary::from_iter([
            (
                "CFBundleIdentifier",
                plist::Value::String(bundle_id(id).into()),
            ),
            (
                "CFBundleShortVersionString",
                plist::Value::String("1.10.4".into()),
            ),
            (
                "CFBundleExecutable",
                plist::Value::String("Chataigne".into()),
            ),
        ]);
        plist::Value::Dictionary(fields)
            .to_file_xml(original.join("Contents/Info.plist"))
            .unwrap();
        let (native, _) = bundle(id, original.clone()).unwrap();
        super::super::retain(id, work.path(), &native).unwrap();
        let retained = super::super::copies::versions(id, work.path())
            .pop()
            .unwrap();
        assert_eq!(retained.origin, Origin::RetainedCopy);
        assert_eq!(retained.version, native.version);
        assert_ne!(retained.key(), native.key());
        super::super::uninstall(id, work.path(), &retained).unwrap();
        assert!(original.is_dir());
        assert!(!retained.path.exists());
    }
}
