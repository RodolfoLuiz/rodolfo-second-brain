use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use dioxus::prelude::VirtualDom;
use dioxus_desktop::wry::http::Response;
use dioxus_desktop::{Config, LogicalSize, WindowBuilder};
use kernel::NoteId;

use crate::services::Services;
use crate::{frame, ui};

pub const APP_NAME: &str = "rodolfo-second-brain";
const WINDOW_ORIGIN: &str = "http://dioxus.index.html";
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --lang=pt-BR \
                            --host-resolver-rules=\"MAP * ~NOTFOUND , EXCLUDE 127.0.0.1\"";

pub struct StartupFailure {
    pub message: String,
}

#[derive(Clone, PartialEq)]
pub struct About {
    pub version: &'static str,
    pub data_folder: PathBuf,
    pub log_folder: PathBuf,
}

pub struct Launch {
    pub startup: Result<Services, StartupFailure>,
    pub webview_folder: PathBuf,
    pub about: About,
    pub debugging_port: bool,
    pub focus_requested: Rc<dyn Fn() -> bool>,
}

pub fn browser_args(debugging_port: bool, debug_build: bool) -> String {
    let port = if debugging_port && debug_build {
        " --remote-debugging-port=0"
    } else {
        ""
    };
    format!("{BROWSER_ARGS}{port}")
}

pub fn run(launch: Launch) -> ! {
    let services = launch.startup.map(Rc::new).map_err(|failure| failure.message);
    let open_note: Rc<Cell<Option<NoteId>>> = Rc::default();
    let size = services
        .as_ref()
        .ok()
        .and_then(|services| services.settings.get(ui::WINDOW_SIZE).ok().flatten())
        .and_then(|text| ui::parse_size(&text))
        .unwrap_or((1080.0, 720.0));
    let window = WindowBuilder::new()
        .with_title(APP_NAME)
        .with_inner_size(LogicalSize::new(size.0, size.1))
        .with_min_inner_size(LogicalSize::new(720.0, 480.0));
    let mut config = Config::new()
        .with_window(window)
        .with_menu(None)
        .with_background_color((255, 255, 255, 255))
        .with_disable_context_menu(!cfg!(debug_assertions))
        .with_data_directory(launch.webview_folder)
        .with_disable_drag_drop_handler(true)
        .with_navigation_handler(|_| false)
        .with_windows_browser_args(browser_args(launch.debugging_port, cfg!(debug_assertions)));
    if let Ok(services) = &services {
        config = with_editor(config, Rc::clone(services), Rc::clone(&open_note));
    }
    let context = ui::Boot {
        services,
        open_note,
        about: launch.about,
        focus_requested: launch.focus_requested,
    };
    let dom = VirtualDom::new(ui::App).with_root_context(context);
    dioxus_desktop::launch::launch_virtual_dom(dom, config)
}

fn with_editor(config: Config, services: Rc<Services>, open_note: Rc<Cell<Option<NoteId>>>) -> Config {
    let nonce = services.ids.next_id().to_string().replace('-', "");
    config.with_custom_protocol(frame::SCHEME, move |_, request| {
        let served = frame::serve(request.uri().path(), &nonce, WINDOW_ORIGIN, |hash| {
            services.notes().image(open_note.get()?, hash).ok()
        });
        let mut response = Response::new(served.body.into());
        *response.status_mut() = served.status.try_into().unwrap_or_default();
        for (name, value) in [
            ("content-type", served.content_type),
            ("content-security-policy", served.csp.as_str()),
            ("x-content-type-options", "nosniff"),
            ("cache-control", "no-store"),
        ] {
            if let Ok(value) = value.parse() {
                response.headers_mut().insert(name, value);
            }
        }
        response
    })
}
