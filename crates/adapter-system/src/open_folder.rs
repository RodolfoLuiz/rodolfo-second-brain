use std::io;
use std::os::windows::process::CommandExt;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::process::Command;

pub fn folder_command(folder: &Path) -> io::Result<Command> {
    // Explorer runs what it is given when that is a file.
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotADirectory));
    }
    let windows = std::env::var_os("SystemRoot").ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let mut argument = std::ffi::OsString::from("\"");
    argument.push(folder);
    // The trailing separator keeps the shell from completing the name with an extension.
    if !folder.as_os_str().to_string_lossy().ends_with(MAIN_SEPARATOR) {
        argument.push(MAIN_SEPARATOR.to_string());
    }
    argument.push("\"");
    let mut command = Command::new(PathBuf::from(windows).join("explorer.exe"));
    command.raw_arg(argument);
    Ok(command)
}

pub fn open_folder(folder: &Path) -> io::Result<()> {
    folder_command(folder)?.spawn().map(drop)
}
