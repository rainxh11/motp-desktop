#![cfg_attr(windows, windows_subsystem = "windows")]

extern crate gpui_kit as gpui;

mod chrome;
#[cfg(windows)]
mod placement;
#[cfg(windows)]
mod screen;
mod theme;
#[cfg(windows)]
mod tray;
mod ui;
mod vault;
mod view;
#[cfg(windows)]
mod windows_account;

use gpui_kit::*;
use motp::otp;
use std::borrow::Cow;
use view::Motp;

gpui_kit::assets::icon_assets!(
    ThemeIcons,
    [
        Copy,
        X,
        Shield,
        Mail,
        Code,
        Briefcase,
        Settings,
        ChevronLeft,
        CirclePlus,
        ListOrdered,
        ScanQrCode,
        QrCode,
        Trash,
        Pencil,
        Share,
        ArrowUp,
        ArrowDown,
        Check,
        Eye,
        RefreshCw
    ]
);

struct Assets;

const LOGO_PATH: &str = "motp-logo.png";
const LOGO_PNG: &[u8] = include_bytes!("../assets/motp-logo.png");

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path {
            LOGO_PATH => Ok(Some(Cow::Borrowed(LOGO_PNG))),
            _ => ThemeIcons.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        ThemeIcons.list(path)
    }
}

fn register_font(cx: &App) -> Result<()> {
    cx.text_system()
        .add_fonts(vec![Cow::Borrowed(include_bytes!(
            "../assets/InterVariable.ttf"
        ))])
}

fn main() {
    application().with_assets(Assets).run(|cx| {
        init(cx);
        if let Err(error) = register_font(cx) {
            eprintln!("Could not load Inter Variable: {error}");
        }
        let vault = vault::Vault::open();
        #[cfg(windows)]
        let height = vault.as_ref().ok().and_then(placement::restore_height);
        #[cfg(not(windows))]
        let height = None;
        let options = chrome::main_options(height, cx);
        if let Err(error) = open_window(options, cx, |window, cx| {
            chrome::configure_main(window);
            cx.new(|cx| Motp::new(window, cx, vault))
        }) {
            eprintln!("Could not open mOTP: {error}");
            cx.quit();
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
