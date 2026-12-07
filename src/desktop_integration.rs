#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;
#[cfg(target_os = "linux")]
use std::os::unix::fs::symlink;
#[cfg(any(target_os = "linux", windows))]
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
const PATH_BLOCK_START: &str = "# >>> crest-player command >>>";
#[cfg(target_os = "linux")]
const PATH_BLOCK_END: &str = "# <<< crest-player command <<<";

#[cfg(target_os = "linux")]
const ICON: &[u8] =
    include_bytes!("../packaging/linux/icons/io.github.ArvalCode.CrestPlayer-512.png");
#[cfg(target_os = "linux")]
const POT_SERVICE: &str = include_str!("../packaging/linux/crest-player-pot-provider.service");
#[cfg(target_os = "linux")]
const POT_PROVIDER_VERSION: &str = "1.3.2";

#[cfg(target_os = "linux")]
pub fn install() -> Result<(), String> {
    let home = dirs::home_dir().ok_or_else(|| "could not locate the home directory".to_string())?;
    let executable = package_managed_executable()
        .or_else(|| {
            std::env::current_exe()
                .and_then(|path| path.canonicalize())
                .ok()
        })
        .ok_or_else(|| "could not locate the Crest Player executable".to_string())?;
    let package_managed = executable == Path::new("/usr/bin/crest-player");

    let [installed_executable, launcher, desktop, icon] = user_integration_paths(&home);

    create_parent(&installed_executable)?;
    create_parent(&launcher)?;
    create_parent(&desktop)?;
    create_parent(&icon)?;
    install_executable(&executable, &installed_executable)?;
    ensure_command_on_path(&home)?;
    install_youtube_provider(&home)?;

    let quoted_executable = shell_single_quote(&installed_executable.to_string_lossy());
    let launcher_contents = format!(
        "#!/bin/sh\n\napplication={quoted_executable}\nif command -v systemd-run >/dev/null 2>&1 \\\n+    && systemctl --user show-environment >/dev/null 2>&1; then\n    exec systemd-run --user --scope --quiet --unit=\"crest-player-$$\" \\\n+        --description=\"Crest Player\" \"$application\" \"$@\"\nfi\nexec \"$application\" \"$@\"\n"
    )
    .replace("\n+", "\n");
    std::fs::write(&launcher, launcher_contents)
        .map_err(|error| format!("could not write {}: {error}", launcher.display()))?;
    let mut permissions = std::fs::metadata(&launcher)
        .map_err(|error| format!("could not inspect {}: {error}", launcher.display()))?
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&launcher, permissions)
        .map_err(|error| format!("could not make {} executable: {error}", launcher.display()))?;

    let desktop_contents = format!(
        "[Desktop Entry]\nType=Application\nName=Crest Player\nGenericName=Terminal Music Player\nComment=Play music and ASCII video in the terminal\nExec={}\nIcon=io.github.ArvalCode.CrestPlayer\nTerminal=true\nCategories=AudioVideo;Audio;Player;\nKeywords=music;audio;youtube;terminal;\nStartupNotify=false\n",
        desktop_exec_path(&launcher.to_string_lossy())
    );
    std::fs::write(&desktop, desktop_contents)
        .map_err(|error| format!("could not write {}: {error}", desktop.display()))?;
    std::fs::write(&icon, ICON)
        .map_err(|error| format!("could not write {}: {error}", icon.display()))?;
    remove_file_if_present_linux(
        &home.join(".local/share/icons/hicolor/1024x1024/apps/io.github.ArvalCode.CrestPlayer.png"),
    )?;
    let legacy_icon =
        home.join(".local/share/icons/hicolor/scalable/apps/io.github.ArvalCode.CrestPlayer.svg");
    match std::fs::remove_file(legacy_icon) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("could not remove legacy icon: {error}")),
    }
    refresh_linux_desktop_caches(&home);

    println!("Crest Player desktop integration installed.");
    if package_managed {
        println!(
            "Executable:    {} -> {}",
            installed_executable.display(),
            executable.display()
        );
        println!("Update Crest Player with your AUR helper; no binary copy is needed.");
    } else {
        println!("Executable:    {}", installed_executable.display());
    }
    println!("Desktop entry: {}", desktop.display());
    println!("Icon:          {}", icon.display());
    println!("YouTube PO-token provider: installed and running");
    println!("The crest-player command is available in newly opened terminals.");
    println!("If it does not appear immediately, log out and back in once.");
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn remove() -> Result<(), String> {
    let home = dirs::home_dir().ok_or_else(|| "could not locate the home directory".to_string())?;
    remove_youtube_provider(&home)?;
    for path in user_integration_paths(&home) {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("could not remove {}: {error}", path.display())),
        }
    }
    remove_file_if_present_linux(
        &home.join(".local/share/icons/hicolor/1024x1024/apps/io.github.ArvalCode.CrestPlayer.png"),
    )?;
    remove_command_path_settings(&home)?;
    refresh_linux_desktop_caches(&home);
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn paths() -> Vec<std::path::PathBuf> {
    dirs::home_dir()
        .map(|home| {
            let mut paths: Vec<_> = user_integration_paths(&home).into_iter().collect();
            paths.extend(youtube_provider_paths(&home));
            paths
        })
        .unwrap_or_default()
}

#[cfg(windows)]
pub fn install() -> Result<(), String> {
    let [installed_executable, start_menu_shortcut, desktop_shortcut] =
        windows_integration_paths()?;
    let executable = std::env::current_exe()
        .and_then(|path| path.canonicalize())
        .map_err(|error| format!("could not locate the Crest Player executable: {error}"))?;

    create_parent(&installed_executable)?;
    create_parent(&start_menu_shortcut)?;
    create_parent(&desktop_shortcut)?;
    install_executable(&executable, &installed_executable)?;
    create_windows_shortcut(&installed_executable, &start_menu_shortcut)?;
    create_windows_shortcut(&installed_executable, &desktop_shortcut)?;
    ensure_windows_command_on_path(&installed_executable)?;

    println!("Crest Player desktop integration installed for Windows.");
    println!("Executable:          {}", installed_executable.display());
    println!("Start menu shortcut: {}", start_menu_shortcut.display());
    println!("Desktop shortcut:    {}", desktop_shortcut.display());
    println!("The crest-player command is available in newly opened terminals.");
    Ok(())
}

#[cfg(windows)]
pub fn remove() -> Result<(), String> {
    let [installed_executable, start_menu_shortcut, desktop_shortcut] =
        windows_integration_paths()?;
    // The running installed executable is removed by uninstall.rs after this
    // process exits. Trying to delete it here fails on Windows due to file
    // locking and aborts the rest of the removal flow.
    for path in [start_menu_shortcut, desktop_shortcut] {
        remove_file_if_present(&path)?;
    }
    remove_windows_command_from_path(&installed_executable)?;
    Ok(())
}

#[cfg(windows)]
pub fn paths() -> Vec<PathBuf> {
    windows_integration_paths()
        .map(|paths| paths.into_iter().collect())
        .unwrap_or_default()
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn install() -> Result<(), String> {
    Err(format!(
        "--install-desktop is not supported on {}",
        std::env::consts::OS
    ))
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn remove() -> Result<(), String> {
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn paths() -> Vec<std::path::PathBuf> {
    Vec::new()
}

#[cfg(windows)]
fn windows_integration_paths() -> Result<[PathBuf; 3], String> {
    let local_data = dirs::data_local_dir()
        .filter(|path| path.is_absolute())
        .ok_or_else(|| "could not locate the local application data directory".to_string())?;
    let roaming_data = dirs::data_dir()
        .filter(|path| path.is_absolute())
        .ok_or_else(|| "could not locate the roaming application data directory".to_string())?;
    let desktop = dirs::desktop_dir()
        .filter(|path| path.is_absolute())
        .ok_or_else(|| "could not locate the Desktop directory".to_string())?;
    Ok([
        local_data.join("Programs/Crest Player/crest-player.exe"),
        roaming_data.join("Microsoft/Windows/Start Menu/Programs/Crest Player.lnk"),
        desktop.join("Crest Player.lnk"),
    ])
}

#[cfg(windows)]
fn install_executable(source: &Path, destination: &Path) -> Result<(), String> {
    if destination
        .canonicalize()
        .ok()
        .as_deref()
        .is_some_and(|installed| installed == source)
    {
        return Ok(());
    }

    let parent = destination
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", destination.display()))?;
    let temporary = parent.join(format!(".crest-player-install-{}.tmp", std::process::id()));
    let result = (|| {
        let mut input = std::fs::File::open(source)
            .map_err(|error| format!("could not read {}: {error}", source.display()))?;
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| format!("could not create {}: {error}", temporary.display()))?;
        std::io::copy(&mut input, &mut output)
            .map_err(|error| format!("could not copy Crest Player: {error}"))?;
        output.sync_all().map_err(|error| {
            format!("could not finish writing {}: {error}", temporary.display())
        })?;
        remove_file_if_present(destination)?;
        std::fs::rename(&temporary, destination)
            .map_err(|error| format!("could not install {}: {error}", destination.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

#[cfg(target_os = "linux")]
fn package_managed_executable() -> Option<PathBuf> {
    let executable = Path::new("/usr/bin/crest-player");
    if !executable.is_file() {
        return None;
    }
    let output = crate::security::external_command("pacman")
        .args(["-Qoq"])
        .arg(executable)
        .output()
        .ok()?;
    output.status.success().then(|| executable.to_path_buf())
}

#[cfg(target_os = "linux")]
fn install_executable_symlink(source: &Path, destination: &Path) -> Result<(), String> {
    if destination
        .canonicalize()
        .ok()
        .as_deref()
        .is_some_and(|installed| installed == source)
    {
        return Ok(());
    }

    let temporary = temporary_install_path(destination)?;
    let result = (|| {
        symlink(source, &temporary)
            .map_err(|error| format!("could not link {}: {error}", temporary.display()))?;
        std::fs::rename(&temporary, destination)
            .map_err(|error| format!("could not install {}: {error}", destination.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

#[cfg(windows)]
fn create_parent(path: &Path) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("could not create {}: {error}", parent.display()))
}

#[cfg(windows)]
fn create_windows_shortcut(target: &Path, shortcut: &Path) -> Result<(), String> {
    const SCRIPT: &str = concat!(
        "$ErrorActionPreference='Stop';",
        "$shell=New-Object -ComObject WScript.Shell;",
        "$link=$shell.CreateShortcut($env:CREST_SHORTCUT);",
        "$link.TargetPath=$env:CREST_TARGET;",
        "$link.WorkingDirectory=$env:CREST_WORKING_DIRECTORY;",
        "$link.Description='Terminal music player';",
        "$link.IconLocation=$env:CREST_TARGET + ',0';",
        "$link.Save()"
    );
    let working_directory = target
        .parent()
        .ok_or_else(|| "installed executable has no parent directory".to_string())?;
    let status = crate::security::external_command("powershell")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            SCRIPT,
        ])
        .env("CREST_TARGET", target)
        .env("CREST_SHORTCUT", shortcut)
        .env("CREST_WORKING_DIRECTORY", working_directory)
        .status()
        .map_err(|error| format!("could not start the Windows shortcut installer: {error}"))?;
    if !status.success() || !shortcut.is_file() {
        return Err(format!("could not create {}", shortcut.display()));
    }
    Ok(())
}

#[cfg(windows)]
fn ensure_windows_command_on_path(executable: &Path) -> Result<(), String> {
    let directory = executable
        .parent()
        .ok_or_else(|| "installed executable has no parent directory".to_string())?;
    update_windows_user_path(directory, false)
}

#[cfg(windows)]
fn remove_windows_command_from_path(executable: &Path) -> Result<(), String> {
    let directory = executable
        .parent()
        .ok_or_else(|| "installed executable has no parent directory".to_string())?;
    update_windows_user_path(directory, true)
}

#[cfg(windows)]
fn update_windows_user_path(directory: &Path, remove: bool) -> Result<(), String> {
    const SCRIPT: &str = concat!(
        "$ErrorActionPreference='Stop';",
        "function Normalize-PathEntry($value){try{return [IO.Path]::GetFullPath([Environment]::ExpandEnvironmentVariables($value)).TrimEnd('\\')}catch{return $value.TrimEnd('\\')}};",
        "$target=Normalize-PathEntry $env:CREST_PATH_ENTRY;",
        "$current=[Environment]::GetEnvironmentVariable('Path','User');",
        "$parts=@($current -split ';' | Where-Object { $_ -and ((Normalize-PathEntry $_) -ine $target) });",
        "if($env:CREST_PATH_REMOVE -ne '1'){$parts += $target};",
        "$updated=($parts -join ';');",
        "if($updated.Length -gt 32767){throw 'The user PATH is too long'};",
        "[Environment]::SetEnvironmentVariable('Path',$updated,'User')"
    );
    let status = crate::security::external_command("powershell")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            SCRIPT,
        ])
        .env("CREST_PATH_ENTRY", directory)
        .env("CREST_PATH_REMOVE", if remove { "1" } else { "0" })
        .status()
        .map_err(|error| format!("could not update the Windows user PATH: {error}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| "could not update the Windows user PATH".to_string())
}

#[cfg(windows)]
fn remove_file_if_present(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("could not remove {}: {error}", path.display())),
    }
}

#[cfg(target_os = "linux")]
fn user_integration_paths(home: &Path) -> [std::path::PathBuf; 4] {
    [
        home.join(".local/bin/crest-player"),
        home.join(".local/bin/crest-player-launch"),
        home.join(".local/share/applications/io.github.ArvalCode.CrestPlayer.desktop"),
        home.join(".local/share/icons/hicolor/512x512/apps/io.github.ArvalCode.CrestPlayer.png"),
    ]
}

#[cfg(target_os = "linux")]
fn remove_file_if_present_linux(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("could not remove {}: {error}", path.display())),
    }
}

#[cfg(target_os = "linux")]
fn refresh_linux_desktop_caches(home: &Path) {
    let applications = home.join(".local/share/applications");
    let icons = home.join(".local/share/icons/hicolor");
    if crate::security::external_command_path("update-desktop-database").is_some() {
        let _ = crate::security::external_command("update-desktop-database")
            .arg(applications)
            .status();
    }
    if crate::security::external_command_path("gtk-update-icon-cache").is_some() {
        let _ = crate::security::external_command("gtk-update-icon-cache")
            .args(["-f", "-t"])
            .arg(icons)
            .status();
    }
}

#[cfg(target_os = "linux")]
fn install_youtube_provider(home: &Path) -> Result<(), String> {
    use std::io::Read as _;

    for dependency in ["git", "deno", "systemctl"] {
        if crate::security::external_command_path(dependency).is_none() {
            return Err(format!(
                "YouTube setup requires {dependency}; install it and rerun --install-desktop"
            ));
        }
    }

    let provider = home.join(".local/share/crest-player/bgutil-ytdlp-pot-provider");
    if !provider.join("server/src/main.ts").is_file() {
        create_parent(&provider)?;
        let status = crate::security::external_command("git")
            .args(["clone", "--single-branch", "--branch", POT_PROVIDER_VERSION])
            .arg("https://github.com/Brainicism/bgutil-ytdlp-pot-provider.git")
            .arg(&provider)
            .status()
            .map_err(|error| format!("could not start the PO-token provider download: {error}"))?;
        if !status.success() {
            return Err(format!(
                "could not download PO-token provider {POT_PROVIDER_VERSION}"
            ));
        }
    }

    let server_source = provider.join("server/src/main.ts");
    let source = std::fs::read_to_string(&server_source)
        .map_err(|error| format!("could not read {}: {error}", server_source.display()))?;
    let source = source
        .replace("host: \"::\"", "host: \"127.0.0.1\"")
        .replace(
            "Started POT server (v${VERSION}) on on address [::]:${PORT_NUMBER}",
            "Started POT server (v${VERSION}) on address 127.0.0.1:${PORT_NUMBER}",
        );
    std::fs::write(&server_source, source)
        .map_err(|error| format!("could not secure {}: {error}", server_source.display()))?;

    let server = provider.join("server");
    let status = crate::security::external_command("deno")
        .args(["install", "--allow-scripts=npm:canvas", "--frozen"])
        .current_dir(&server)
        .status()
        .map_err(|error| format!("could not install PO-token provider dependencies: {error}"))?;
    if !status.success() {
        return Err("could not install PO-token provider dependencies".to_string());
    }

    let plugin = home.join(".config/yt-dlp/plugins/bgutil-ytdlp-pot-provider.zip");
    create_parent(&plugin)?;
    let plugin_url = format!(
        "https://github.com/Brainicism/bgutil-ytdlp-pot-provider/releases/download/{POT_PROVIDER_VERSION}/bgutil-ytdlp-pot-provider.zip"
    );
    let response = reqwest::blocking::get(plugin_url)
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| format!("could not download the yt-dlp PO-token plugin: {error}"))?;
    let mut limited = response.take(4 * 1024 * 1024 + 1);
    let mut archive = Vec::new();
    std::io::Read::read_to_end(&mut limited, &mut archive)
        .map_err(|error| format!("could not read the yt-dlp PO-token plugin: {error}"))?;
    if archive.len() > 4 * 1024 * 1024 || !archive.starts_with(b"PK") {
        return Err("the yt-dlp PO-token plugin download was invalid".to_string());
    }
    std::fs::write(&plugin, archive)
        .map_err(|error| format!("could not install {}: {error}", plugin.display()))?;

    let service = home.join(".config/systemd/user/crest-player-pot-provider.service");
    create_parent(&service)?;
    std::fs::write(&service, POT_SERVICE)
        .map_err(|error| format!("could not install {}: {error}", service.display()))?;
    for arguments in [
        &["--user", "daemon-reload"][..],
        &[
            "--user",
            "enable",
            "--now",
            "crest-player-pot-provider.service",
        ][..],
    ] {
        let status = crate::security::external_command("systemctl")
            .args(arguments)
            .status()
            .map_err(|error| format!("could not configure the PO-token service: {error}"))?;
        if !status.success() {
            return Err("could not enable the PO-token service".to_string());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn youtube_provider_paths(home: &Path) -> [PathBuf; 3] {
    [
        home.join(".local/share/crest-player/bgutil-ytdlp-pot-provider"),
        home.join(".config/yt-dlp/plugins/bgutil-ytdlp-pot-provider.zip"),
        home.join(".config/systemd/user/crest-player-pot-provider.service"),
    ]
}

#[cfg(target_os = "linux")]
fn remove_youtube_provider(home: &Path) -> Result<(), String> {
    if crate::security::external_command_path("systemctl").is_some() {
        let status = crate::security::external_command("systemctl")
            .args([
                "--user",
                "disable",
                "--now",
                "crest-player-pot-provider.service",
            ])
            .status()
            .map_err(|error| format!("could not stop the PO-token service: {error}"))?;
        // systemctl returns a failure when the unit was never installed. That
        // must not prevent removal of the remaining application-owned paths.
        let _ = status;
    }

    let [provider, plugin, service] = youtube_provider_paths(home);
    remove_file_if_present_linux(&plugin)?;
    remove_file_if_present_linux(&service)?;
    match std::fs::remove_dir_all(&provider) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("could not remove {}: {error}", provider.display())),
    }

    if crate::security::external_command_path("systemctl").is_some() {
        let status = crate::security::external_command("systemctl")
            .args(["--user", "daemon-reload"])
            .status()
            .map_err(|error| format!("could not refresh the user service manager: {error}"))?;
        if !status.success() {
            return Err("could not refresh the user service manager".to_string());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn install_executable(source: &Path, destination: &Path) -> Result<(), String> {
    if source == Path::new("/usr/bin/crest-player") {
        return install_executable_symlink(source, destination);
    }
    if destination
        .canonicalize()
        .ok()
        .as_deref()
        .is_some_and(|installed| installed == source)
    {
        return Ok(());
    }

    let temporary = temporary_install_path(destination)?;
    let result = (|| {
        let mut input = std::fs::File::open(source)
            .map_err(|error| format!("could not read {}: {error}", source.display()))?;
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| format!("could not create {}: {error}", temporary.display()))?;
        std::io::copy(&mut input, &mut output)
            .map_err(|error| format!("could not copy Crest Player: {error}"))?;
        output.sync_all().map_err(|error| {
            format!("could not finish writing {}: {error}", temporary.display())
        })?;
        let mut permissions = output
            .metadata()
            .map_err(|error| format!("could not inspect {}: {error}", temporary.display()))?
            .permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&temporary, permissions).map_err(|error| {
            format!("could not make {} executable: {error}", temporary.display())
        })?;
        std::fs::rename(&temporary, destination)
            .map_err(|error| format!("could not install {}: {error}", destination.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

#[cfg(target_os = "linux")]
fn temporary_install_path(destination: &Path) -> Result<PathBuf, String> {
    let parent = destination
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", destination.display()))?;
    Ok(parent.join(format!(".crest-player.install-{}.tmp", std::process::id())))
}

#[cfg(target_os = "linux")]
fn create_parent(path: &Path) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("could not create {}: {error}", parent.display()))
}

#[cfg(target_os = "linux")]
fn ensure_command_on_path(home: &Path) -> Result<(), String> {
    let shell_block = format!(
        "{PATH_BLOCK_START}\ncase \":$PATH:\" in\n  *:\"$HOME/.local/bin\":*) ;;\n  *) export PATH=\"$HOME/.local/bin:$PATH\" ;;\nesac\n{PATH_BLOCK_END}\n"
    );
    let fish_block =
        format!("{PATH_BLOCK_START}\nfish_add_path --path $HOME/.local/bin\n{PATH_BLOCK_END}\n");

    // .profile covers POSIX login shells. Existing interactive-shell files are
    // also updated because many terminal emulators start non-login shells.
    append_managed_block(&home.join(".profile"), &shell_block)?;
    for relative in [".bash_profile", ".bashrc", ".zshrc"] {
        let path = home.join(relative);
        if path.is_file() {
            append_managed_block(&path, &shell_block)?;
        }
    }
    let fish_config = home.join(".config/fish/config.fish");
    if fish_config.is_file() {
        append_managed_block(&fish_config, &fish_block)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn append_managed_block(path: &Path, block: &str) -> Result<(), String> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    if existing.contains(PATH_BLOCK_START) {
        return Ok(());
    }
    let separator = if existing.is_empty() || existing.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("could not update {}: {error}", path.display()))?;
    write!(file, "{separator}{block}")
        .map_err(|error| format!("could not update {}: {error}", path.display()))
}

#[cfg(target_os = "linux")]
fn remove_command_path_settings(home: &Path) -> Result<(), String> {
    for path in [
        home.join(".profile"),
        home.join(".bash_profile"),
        home.join(".bashrc"),
        home.join(".zshrc"),
        home.join(".config/fish/config.fish"),
    ] {
        let Ok(contents) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Some(start) = contents.find(PATH_BLOCK_START) else {
            continue;
        };
        let Some(relative_end) = contents[start..].find(PATH_BLOCK_END) else {
            continue;
        };
        let mut end = start + relative_end + PATH_BLOCK_END.len();
        if contents.as_bytes().get(end) == Some(&b'\n') {
            end += 1;
        }
        let mut updated = contents;
        updated.replace_range(start..end, "");
        std::fs::write(&path, updated)
            .map_err(|error| format!("could not update {}: {error}", path.display()))?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(target_os = "linux")]
fn desktop_exec_path(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('`', "\\`")
            .replace('$', "\\$")
    )
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::{
        PATH_BLOCK_START, desktop_exec_path, ensure_command_on_path, install_executable_symlink,
        remove_command_path_settings, shell_single_quote,
    };

    #[test]
    fn safely_quotes_launcher_paths() {
        assert_eq!(shell_single_quote("a'b"), "'a'\\''b'");
        assert_eq!(desktop_exec_path("a b"), "\"a b\"");
    }

    #[test]
    fn command_path_setup_is_idempotent_and_removable() {
        let home =
            std::env::temp_dir().join(format!("crest-player-path-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".bashrc"), "# existing settings\n").unwrap();

        ensure_command_on_path(&home).unwrap();
        ensure_command_on_path(&home).unwrap();
        let bashrc = std::fs::read_to_string(home.join(".bashrc")).unwrap();
        assert_eq!(bashrc.matches(PATH_BLOCK_START).count(), 1);
        assert!(bashrc.contains("$HOME/.local/bin"));

        remove_command_path_settings(&home).unwrap();
        let bashrc = std::fs::read_to_string(home.join(".bashrc")).unwrap();
        assert_eq!(bashrc, "# existing settings\n");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn package_managed_install_replaces_a_copy_with_a_live_symlink() {
        let root =
            std::env::temp_dir().join(format!("crest-player-symlink-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let source = root.join("usr/bin/crest-player");
        let destination = root.join("home/.local/bin/crest-player");
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
        std::fs::write(&source, "current package binary").unwrap();
        std::fs::write(&destination, "stale copied binary").unwrap();

        install_executable_symlink(&source, &destination).unwrap();

        assert!(
            std::fs::symlink_metadata(&destination)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            std::fs::read(&destination).unwrap(),
            b"current package binary"
        );
        std::fs::write(&source, "upgraded package binary").unwrap();
        assert_eq!(
            std::fs::read(&destination).unwrap(),
            b"upgraded package binary"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
