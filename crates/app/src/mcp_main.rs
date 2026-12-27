use std::io::Write;
use std::process::ExitCode;

use app::compose_mcp;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let composed = compose_mcp(&arguments, |name| std::env::var_os(name), std::env::current_dir().ok());
    let mcp = match composed {
        Ok(mcp) => mcp,
        Err(message) => {
            let _ = writeln!(std::io::stderr(), "{message}");
            return ExitCode::from(2);
        }
    };
    match driving_mcp::serve(mcp.server) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
