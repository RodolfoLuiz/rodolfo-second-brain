#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use adapter_system::{FileLog, Instance, request_focus};
use app::{Layout, compose, home_folder, log_panics_without_their_message, webview_overrides};
use driving_desktop::reader::serve::guards;
use driving_desktop::window::{About, Launch, run};

const LOG_BYTES: u64 = 1024 * 1024;
const LOG_FILES: u32 = 5;
const HANDOVER: Duration = Duration::from_secs(20);

// The workspace forbids `unsafe`, so the variables leave through a child process instead of `remove_var`.
fn start_again_without(overrides: &[OsString]) -> ExitCode {
    let started = std::env::current_exe().and_then(|executable| {
        let mut command = Command::new(executable);
        command.args(std::env::args_os().skip(1));
        for name in overrides {
            command.env_remove(name);
        }
        command.spawn()
    });
    match started {
        Ok(_) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

// After a restore the app starts again while the previous process is still leaving.
fn acquire(root: &Path) -> std::io::Result<Option<Instance>> {
    let relaunched = std::env::var_os(app::RELAUNCHED).is_some();
    let started = Instant::now();
    loop {
        match Instance::acquire(root) {
            Ok(None) if relaunched && started.elapsed() < HANDOVER => thread::sleep(Duration::from_millis(50)),
            outcome => return outcome,
        }
    }
}

fn main() -> ExitCode {
    // Before anything else: the training process opens no data, log nor window.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|argument| argument == app::TRAINER_ARGUMENT)
    {
        return app::serve_training(std::io::stdin().lock(), std::io::stdout().lock());
    }
    let overrides = webview_overrides(std::env::vars_os().map(|(name, _)| name));
    if !cfg!(debug_assertions) && !overrides.is_empty() {
        return start_again_without(&overrides);
    }
    let Some(home) = home_folder(std::env::args_os().skip(1), |name| std::env::var_os(name)) else {
        return ExitCode::from(2);
    };
    let layout = Layout::new(home);
    let log = FileLog::new(layout.logs.clone(), LOG_BYTES, LOG_FILES);
    log_panics_without_their_message(log.clone());
    let instance = match acquire(&layout.root) {
        Ok(Some(instance)) => instance,
        Ok(None) => {
            let outcome = match request_focus(&layout.root) {
                Ok(()) => "app.second_instance ok",
                Err(_) => "app.second_instance signal_failed",
            };
            log.line(outcome);
            return ExitCode::SUCCESS;
        }
        Err(_) => {
            log.line("app.instance io");
            return ExitCode::FAILURE;
        }
    };
    log.line("app.start ok");
    let startup = compose(&layout, log.clone());
    if let Ok(services) = &startup {
        if services.assistant.recover().is_err() {
            log.line("sync.recover failed");
        }
        services.tuning.recover();
    }
    run(Launch {
        startup,
        about: About {
            version: env!("CARGO_PKG_VERSION"),
            data_folder: layout.data.data(),
            log_folder: layout.logs.clone(),
        },
        debugging_port: cfg!(debug_assertions) && std::env::var_os("BRAIN_TEST_DEBUG_PORT").is_some(),
        webview_folder: layout.webview,
        focus_requested: Rc::new(move || instance.take_focus_request()),
        guards: guards(
            std::env::var("BRAIN_TEST_READER_OFF").ok().as_deref(),
            cfg!(debug_assertions),
        ),
        picked: std::env::var_os("BRAIN_TEST_PICK")
            .filter(|_| cfg!(debug_assertions))
            .map(Into::into),
    })
}
