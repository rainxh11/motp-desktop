use anyhow::{Result, ensure};
use async_channel::{Receiver, Sender, WeakSender};
use gpui_kit::Window;
use image::imageops::FilterType;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::{Arc, Mutex, Once};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_RESTORE, ShowWindow};

pub struct Tray {
    _icon: TrayIcon,
    _sender: Sender<Action>,
}

static HANDLERS: Once = Once::new();
static ACTIONS: Mutex<Option<WeakSender<Action>>> = Mutex::new(None);
const TRAY_ID: &str = "motp";

pub enum Action {
    Show,
    Hide,
    Quit,
}

impl Tray {
    pub fn new(window: &Window) -> Result<(Self, Receiver<Action>)> {
        ensure!(
            matches!(
                HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()),
                Ok(RawWindowHandle::Win32(_))
            ),
            "mOTP tray requires a Windows window"
        );
        let (sender, actions) = async_channel::unbounded();
        *ACTIONS.lock().unwrap() = Some(sender.downgrade());
        HANDLERS.call_once(|| {
            MenuEvent::set_event_handler(Some(Arc::new(|event: MenuEvent| {
                let action = match event.id.as_ref() {
                    "motp-show" => Action::Show,
                    "motp-hide" => Action::Hide,
                    "motp-quit" => Action::Quit,
                    _ => return,
                };
                dispatch(action);
            })));
            TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
                if event.id().as_ref() == TRAY_ID
                    && matches!(
                        event,
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                    )
                {
                    dispatch(Action::Show);
                }
            }));
        });
        let pixels = image::load_from_memory(crate::LOGO_PNG)?
            .resize_exact(32, 32, FilterType::Lanczos3)
            .into_rgba8();
        let icon = Icon::from_rgba(pixels.into_raw(), 32, 32)?;
        let menu = Menu::new();
        menu.append_items(&[
            &MenuItem::with_id("motp-show", "Open mOTP", true, None),
            &MenuItem::with_id("motp-hide", "Hide window", true, None),
            &MenuItem::with_id("motp-quit", "Quit mOTP", true, None),
        ])?;
        let tray = TrayIconBuilder::new()
            .with_id(TRAY_ID)
            .with_tooltip("mOTP")
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;
        Ok((
            Self {
                _icon: tray,
                _sender: sender,
            },
            actions,
        ))
    }
}

pub(crate) fn dispatch(action: Action) {
    if let Some(sender) = ACTIONS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(WeakSender::upgrade)
    {
        let _ = sender.try_send(action);
    }
}

pub fn set_visible(window: &Window, visible: bool) -> bool {
    if let Ok(RawWindowHandle::Win32(handle)) =
        HasWindowHandle::window_handle(window).map(|hwnd| hwnd.as_raw())
    {
        // SAFETY: The borrowed GPUI window owns the handle for the duration of the call.
        unsafe {
            ShowWindow(
                handle.hwnd.get() as _,
                if visible { SW_RESTORE } else { SW_HIDE },
            );
        }
        if visible {
            window.activate_window();
        }
        return true;
    }
    false
}
