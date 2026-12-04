use super::{Appearance, Motp, account_from_pixels, set_always_on_top};
use crate::{
    chrome,
    otp::Account,
    screen,
    theme::{FONT_FAMILY, Palette},
    tray, ui,
};
use gpui_kit::*;
use std::time::Duration;

const HEADER_HEIGHT: f32 = 72.;
const FRAME_BORDER: f32 = 2.;

pub(super) struct ScreenScanner {
    owner: AnyWindowHandle,
    app: WeakEntity<Motp>,
    appearance: Appearance,
    focus: FocusHandle,
    capturing: bool,
    pub(super) status: Option<SharedString>,
}

pub(super) fn open(
    owner: AnyWindowHandle,
    app: WeakEntity<Motp>,
    appearance: Appearance,
    display_id: Option<DisplayId>,
    cx: &mut App,
) -> Result<AnyWindowHandle> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(
            display_id,
            size(px(420.), px(380.)),
            cx,
        )),
        window_min_size: Some(size(px(360.), px(224.))),
        window_background: WindowBackgroundAppearance::Transparent,
        titlebar: Some(chrome::titlebar("mOTP QR Scanner")),
        display_id,
        is_minimizable: false,
        ..WindowOptions::default()
    };
    let result = cx.open_window(options, move |window, cx| {
        chrome::configure(window);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let owner_app = app.clone();
        window.on_window_should_close(cx, move |_, cx| {
            restore_owner(owner, owner_app.clone(), None, cx);
            true
        });
        cx.new(|_| ScreenScanner {
            owner,
            app,
            appearance,
            focus,
            capturing: false,
            status: set_always_on_top(window, true)
                .err()
                .map(|error| error.to_string().into()),
        })
    })?;
    Ok(result.into())
}

pub(super) fn active(cx: &App) -> Option<WindowHandle<ScreenScanner>> {
    cx.windows()
        .into_iter()
        .find_map(|window| window.downcast::<ScreenScanner>())
}

fn restore_owner(
    owner: AnyWindowHandle,
    target: WeakEntity<Motp>,
    account: Option<Account>,
    cx: &mut App,
) {
    cx.defer(move |cx| {
        let _ = owner.update(cx, |_, window, cx| {
            let _ = target.update(cx, |app, cx| {
                tray::set_visible(window, true);
                app.busy = false;
                if let Some(account) = account
                    && app.adding_account()
                {
                    app.review_qr(account, window, cx);
                }
                app.schedule_lock_if_hidden(window, cx);
                cx.notify();
            });
        });
    });
}

impl ScreenScanner {
    pub(super) fn set_visibility(&self, window: &Window, visible: bool) {
        if !self.capturing {
            tray::set_visible(window, visible);
        }
    }

    pub(super) fn scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capturing {
            return;
        }
        let region = match screen::marked_region(
            window,
            px(chrome::HEIGHT + HEADER_HEIGHT),
            px(FRAME_BORDER),
        ) {
            Ok(region) => region,
            Err(error) => {
                self.status = Some(error.to_string().into());
                cx.notify();
                return;
            }
        };
        self.capturing = true;
        self.status = None;
        tray::set_visible(window, false);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move { screen::capture(region).and_then(account_from_pixels) })
                .await;
            let _ = this.update_in(cx, |scanner, window, cx| match result {
                Ok(account) => scanner.finish(Some(account), window, cx),
                Err(error) => {
                    scanner.capturing = false;
                    scanner.status = Some(error.to_string().into());
                    tray::set_visible(window, true);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn finish(
        &mut self,
        account: Option<Account>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        restore_owner(self.owner, self.app.clone(), account, cx);
        window.remove_window();
    }
}

impl Render for ScreenScanner {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::for_window(self.appearance, window);
        div()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.focus)
            .font_family(FONT_FAMILY)
            .text_size(px(14.))
            .text_color(palette.ink)
            .capture_key_down(cx.listener(|scanner, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    scanner.finish(None, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(chrome::bar(palette, "QR scanner"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .h(px(HEADER_HEIGHT))
                    .flex_shrink_0()
                    .justify_center()
                    .gap_1()
                    .bg(palette.paper)
                    .px_3()
                    .child(
                        div()
                            .window_control_area(WindowControlArea::Drag)
                            .min_w_0()
                            .truncate()
                            .child(
                                ui::label(self.status.clone().unwrap_or_else(|| {
                                    "Drag this window over the QR code.".into()
                                }))
                                .text_color(
                                    if self.status.is_some() {
                                        palette.danger
                                    } else {
                                        palette.ink
                                    },
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .child(
                                ui::normal(palette, "cancel-qr-scan", "Cancel")
                                    .small()
                                    .on_click(cx.listener(|scanner, _, window, cx| {
                                        scanner.finish(None, window, cx)
                                    })),
                            )
                            .child(
                                ui::primary(palette, "scan-marked-qr", "Scan QR code")
                                    .small()
                                    .disabled(self.capturing)
                                    .on_click(cx.listener(|scanner, _, window, cx| {
                                        scanner.scan(window, cx)
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .bg(rgba(0x00000010))
                    .border_2()
                    .border_color(palette.accent),
            )
    }
}
