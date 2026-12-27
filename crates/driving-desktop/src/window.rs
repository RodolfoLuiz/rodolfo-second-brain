use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::PoisonError;

use dioxus::prelude::VirtualDom;
use dioxus_desktop::wry::http::Response;
use dioxus_desktop::{Config, LogicalSize, WindowBuilder};

use crate::frame::Shown;
use crate::library::Library;
use crate::reader::serve::{self, Guards};
use crate::services::Services;
use crate::{frame, ui};

pub const APP_NAME: &str = "rodolfo-second-brain";
const WINDOW_ORIGIN: &str = "http://dioxus.index.html";
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --lang=pt-BR";
const HOST_RULE: &str = " --host-resolver-rules=\"MAP * ~NOTFOUND , EXCLUDE 127.0.0.1\"";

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
    pub guards: Guards,
    pub picked: Option<PathBuf>,
}

pub fn browser_args(debugging_port: bool, debug_build: bool, guards: Guards) -> String {
    let port = if debugging_port && debug_build {
        " --remote-debugging-port=0"
    } else {
        ""
    };
    let hosts = if guards.hosts { HOST_RULE } else { "" };
    format!("{BROWSER_ARGS}{hosts}{port}")
}

pub fn run(launch: Launch) -> ! {
    let services = launch.startup.map(Rc::new).map_err(|failure| failure.message);
    let shown: Rc<Cell<Option<Shown>>> = Rc::default();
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
        .with_windows_browser_args(browser_args(
            launch.debugging_port,
            cfg!(debug_assertions),
            launch.guards,
        ));
    let access = ui::SharedAccess::default();
    if let Ok(services) = &services {
        config = with_editor(config, Rc::clone(services), Rc::clone(&shown));
        config = with_reader(config, services.library.clone(), access.clone(), launch.guards);
    }
    let context = ui::Boot {
        services,
        shown,
        about: launch.about,
        focus_requested: launch.focus_requested,
        access,
        picked: launch.picked,
    };
    let dom = VirtualDom::new(ui::App).with_root_context(context);
    dioxus_desktop::launch::launch_virtual_dom(dom, config)
}

fn with_editor(config: Config, services: Rc<Services>, shown: Rc<Cell<Option<Shown>>>) -> Config {
    let nonce = services.ids.next_id().to_string().replace('-', "");
    config.with_custom_protocol(frame::SCHEME, move |_, request| {
        let served = frame::serve(request.uri().path(), &nonce, WINDOW_ORIGIN, |hash| {
            match shown.get()? {
                Shown::Note(note) => services.notes().image(note, hash).ok(),
                Shown::Card(space) => services.card_image(space, hash),
                Shown::Draft(space) => services
                    .card_image(space, hash)
                    .or_else(|| services.notes().image_in_space(space, hash).ok()),
            }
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

// Reading a large book must not hold the window thread.
fn with_reader(config: Config, library: Library, access: ui::SharedAccess, guards: Guards) -> Config {
    config.with_asynchronous_custom_protocol(serve::SCHEME, move |_, request, responder| {
        let library = library.clone();
        let access = *access.lock().unwrap_or_else(PoisonError::into_inner);
        std::thread::spawn(move || {
            let path = request.uri().path();
            let served = serve::serve(path, guards, WINDOW_ORIGIN, access, &library.reading());
            let mut response = Response::new(served.body);
            *response.status_mut() = served.status.try_into().unwrap_or_default();
            let headers = [
                ("content-type", Some(served.content_type)),
                ("content-security-policy", served.csp.as_deref()),
                ("x-content-type-options", Some("nosniff")),
                ("x-dns-prefetch-control", Some("off")),
                ("cache-control", Some("no-store")),
            ];
            for (name, value) in headers {
                if let Some(value) = value.and_then(|value| value.parse().ok()) {
                    response.headers_mut().insert(name, value);
                }
            }
            responder.respond(response);
        });
    })
}
