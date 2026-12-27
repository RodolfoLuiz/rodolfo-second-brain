use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("não foi possível abrir o navegador")]
pub struct BrowserFailed;

pub trait Browser {
    fn open(&self, url: &str) -> Result<(), BrowserFailed>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemBrowser;

impl Browser for SystemBrowser {
    fn open(&self, url: &str) -> Result<(), BrowserFailed> {
        command(url)?.spawn().map(drop).map_err(|_| BrowserFailed)
    }
}

// No shell is involved, so the ampersands of the address are not interpreted.
fn command(url: &str) -> Result<Command, BrowserFailed> {
    if !url.starts_with("https://") {
        return Err(BrowserFailed);
    }
    let system = std::env::var_os("SystemRoot").ok_or(BrowserFailed)?;
    let mut command = Command::new(PathBuf::from(system).join("System32").join("rundll32.exe"));
    command.arg("url.dll,FileProtocolHandler").arg(url);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::command;

    #[test]
    fn abre_somente_https_sem_interpretador_de_comandos() {
        let url = "https://accounts.google.com/o/oauth2/v2/auth?a=1&b=2";

        let built = command(url).expect("command");

        assert!(built.get_program().to_string_lossy().ends_with("rundll32.exe"));
        let args: Vec<_> = built.get_args().collect();
        assert_eq!(args, ["url.dll,FileProtocolHandler", url]);
        assert!(command("file:///C:/Windows/notepad.exe").is_err());
    }
}
