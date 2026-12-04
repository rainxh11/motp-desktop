use crate::theme::{FONT_FAMILY, Palette, hard_shadow};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{assets::IconName, *};

pub const HEIGHT: f32 = 48.;
pub const MAIN_HEIGHT: f32 = 60.;
const MAIN_WIDTH: f32 = 620.;
const DEFAULT_HEIGHT: f32 = 650.;
pub const MIN_HEIGHT: f32 = 435.;

#[cfg(windows)]
mod vertical;
#[cfg(all(windows, test, feature = "visual-verification"))]
pub use vertical::verify_resize_controls;

pub fn main_options(height: Option<Pixels>, cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(
        None,
        size(px(MAIN_WIDTH), height.unwrap_or(px(DEFAULT_HEIGHT))),
        cx,
    );
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(
            bounds.size.width,
            bounds.size.height.min(px(MIN_HEIGHT)),
        )),
        titlebar: Some(titlebar("mOTP")),
        app_id: Some("mOTP".into()),
        is_minimizable: false,
        ..WindowOptions::default()
    }
}

pub fn configure_main(window: &Window) {
    configure(window);
    #[cfg(windows)]
    if let Some(hwnd) = hwnd(window) {
        vertical::configure(hwnd);
    }
}

pub fn titlebar(title: &'static str) -> TitlebarOptions {
    TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: true,
        ..Default::default()
    }
}

pub fn configure(window: &Window) {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd(window) {
        use windows_sys::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DwmSetWindowAttribute};

        // Keep the Windows resize frame's hit testing, with the border painted by mOTP.
        let no_border = 0xffff_fffeu32;
        // SAFETY: The live window owns the HWND and DWM reads one COLORREF during the call.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR as u32,
                (&no_border as *const u32).cast(),
                size_of::<u32>() as u32,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}

pub fn main_bar(palette: Palette, title: &'static str, leading: Div, trailing: Div) -> Div {
    div()
        .relative()
        .flex()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(MAIN_HEIGHT))
        .px_3()
        .flex_shrink_0()
        .bg(palette.sidebar)
        .border_b_2()
        .border_color(palette.ink)
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .when(title == "mOTP", |bar| {
                    bar.child(img(crate::LOGO_PATH).size(px(29.)))
                })
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::BLACK)
                        .child(title),
                ),
        )
        .child(leading.relative())
        .child(
            div()
                .flex_1()
                .h_full()
                .window_control_area(WindowControlArea::Drag),
        )
        .child(
            div()
                .relative()
                .flex()
                .items_center()
                .gap_3()
                .child(trailing)
                .child(close_button(palette)),
        )
}

pub fn bar(palette: Palette, title: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .h(px(HEIGHT))
        .w_full()
        .flex_shrink_0()
        .bg(palette.sidebar)
        .text_color(palette.ink)
        .font_family(FONT_FAMILY)
        .border_b_2()
        .border_color(palette.ink)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_1()
                .min_w_0()
                .h_full()
                .window_control_area(WindowControlArea::Drag)
                .child(img(crate::LOGO_PATH).size(px(27.)).flex_shrink_0())
                .child(
                    div()
                        .truncate()
                        .text_size(px(14.))
                        .font_weight(FontWeight::BLACK)
                        .child(title),
                ),
        )
        .child(close_button(palette))
}

fn close_button(palette: Palette) -> Stateful<Div> {
    div()
        .id("chrome-close")
        .role(Role::Button)
        .aria_label("Close")
        .window_control_area(WindowControlArea::Close)
        .tab_index(0)
        .flex()
        .items_center()
        .justify_center()
        .w(px(33.))
        .h(px(28.))
        .rounded(px(6.))
        .border_2()
        .border_color(palette.ink)
        .bg(palette.surface)
        .text_color(palette.ink)
        .shadow(hard_shadow(palette.shadow, 2.))
        .hover(move |style| style.bg(palette.danger_soft))
        .active(|style| style.shadow(Vec::new()))
        .focus_visible(move |style| style.shadow(hard_shadow(palette.accent, 3.)))
        .on_click(move |event, window, _| {
            #[cfg(windows)]
            if matches!(event, ClickEvent::Mouse(_)) {
                // Windows dispatches the close action for the non-client hit.
                return;
            }
            #[cfg(not(windows))]
            let _ = event;
            request_close(window);
        })
        .child(
            svg()
                .path(IconName::X.path())
                .size(px(14.))
                .text_color(palette.ink),
        )
}

#[cfg(windows)]
fn hwnd(window: &Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    Some(handle.hwnd.get() as _)
}

#[cfg(all(windows, test, feature = "visual-verification"))]
pub fn verify_native_caption_is_hidden(window: &Window) -> Result<()> {
    use anyhow::{Context, ensure};
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        UI::WindowsAndMessaging::GetWindowRect,
    };
    let hwnd = hwnd(window).context("mOTP did not expose a Win32 window")?;
    let mut client = POINT::default();
    let mut outer = RECT::default();
    // SAFETY: Both outputs are writable and the handle belongs to the borrowed window.
    ensure!(
        unsafe { ClientToScreen(hwnd, &mut client) != 0 && GetWindowRect(hwnd, &mut outer) != 0 },
        "Windows did not report the client and frame coordinates"
    );
    let non_client_height = (client.y - outer.top) as f32 / window.scale_factor();
    ensure!(
        non_client_height <= 12.,
        "Windows is reserving {non_client_height:.1}px above the custom chrome"
    );
    Ok(())
}

pub fn request_close(window: &mut Window) {
    #[cfg(windows)]
    if let Some(hwnd) = hwnd(window) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        // SAFETY: This requests the ordinary close handler on the live mOTP window.
        unsafe {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
    #[cfg(not(windows))]
    window.remove_window();
}
