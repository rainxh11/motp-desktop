use super::{
    Appearance, BackupMode, Data, Motp, Page, Vault, WindowsRequest, qr_image,
    scanner::ScreenScanner, set_always_on_top,
};
use crate::{
    Assets, otp::Account, register_font, theme::FONT_FAMILY, vault::Access,
    windows_account::VerifiedPassword,
};
use anyhow::{Context, Result, ensure};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context as ViewContext, Entity, FontWeight, Image,
    ImageFormat, InputEvent, IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement, Render, Styled, TestAppContext, VisualTestContext, Window, WindowBounds,
    WindowHandle, WindowOptions, application, div, font, img, init, open_window, point, px, rgb,
    size,
};
use image::RgbaImage;
use std::{
    fs,
    io::Cursor,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

#[gpui_kit::test]
fn the_code_copies_by_click_and_masked_codes_require_reveal(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let vault = Vault::open_at(directory.path()).unwrap();
    let account = Account::from_uri(TARGET_URI).unwrap();
    let code = account.code_at(0);
    let id = account.id;
    let mut data = Data {
        accounts: vec![account],
        ..Data::default()
    };
    data.preferences.hide_codes = true;
    vault.write(&data, &Access::default()).unwrap();
    cx.update(init);
    let handle = cx.open_window(size(px(620.), px(650.)), |window, cx| {
        Motp::new(window, cx, Ok(vault))
    });
    let app = handle.root(cx).unwrap();
    let mut ui = VisualTestContext::from_window(handle.into(), cx);
    let render = |ui: &mut VisualTestContext| ui.update(|window, cx| window.draw(cx).clear(cx));
    let target = point(px(310.), px(160.));
    render(&mut ui);
    ui.simulate_click(target, Modifiers::none());
    assert!(cx.read_from_clipboard().is_none());
    assert!(!app.read_with(cx, |app, _| app.code_concealed(id, Instant::now())));

    render(&mut ui);
    ui.simulate_click(target, Modifiers::none());
    assert_eq!(
        cx.read_from_clipboard().unwrap().text().as_deref(),
        Some(code.as_str())
    );
    assert!(app.read_with(cx, |app, _| app.code_interactions.contains_key(&id)));

    render(&mut ui);
    ui.simulate_click(point(px(32.), px(32.)), Modifiers::none());
    assert!(app.read_with(cx, |app, _| app.page == Page::Settings));
    render(&mut ui);
    ui.simulate_click(point(px(543.), px(32.)), Modifiers::none());
    assert!(app.read_with(cx, |app, _| app.adding_account()));
}

#[test]
#[ignore = "uses Windows DirectX to render mOTP and writes PNG evidence"]
fn renders_both_themes() {
    let output = std::env::var_os("MOTP_VISUAL_OUTPUT").expect("set MOTP_VISUAL_OUTPUT");
    let output = Path::new(&output).to_path_buf();
    fs::create_dir_all(&output).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let vault = Vault::open_at(directory.path()).unwrap();
    vault
        .write(
            &Data {
                accounts: [
                    "otpauth://totp/Example%20Mail%3Aalice%40example.test?issuer=Example%20Mail&secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
                    "otpauth://hotp/Example%20Work%3Abuild%20account?issuer=Example%20Work&secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=7",
                ]
                .into_iter()
                .map(|uri| Account::from_uri(uri).unwrap())
                .collect(),
                ..Data::default()
            },
            &Access::default(),
        )
        .unwrap();
    fs::write(
        vault.window_placement_path(),
        r#"{"x":30,"y":40,"width":900,"height":650}"#,
    )
    .unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    application().with_assets(Assets).run(move |cx| {
        let started = (|| {
            init(cx);
            register_font(cx)?;
            let text = cx.text_system();
            for weight in [FontWeight::NORMAL, FontWeight::BOLD] {
                let mut expected = font(FONT_FAMILY);
                expected.weight = weight;
                let resolved = text.get_font_for_id(text.resolve_font(&expected));
                ensure!(
                    resolved
                        .as_ref()
                        .is_some_and(|resolved| *resolved == expected),
                    "{FONT_FAMILY} {weight:?} resolved to {resolved:?}"
                );
            }
            let mut options =
                crate::chrome::main_options(crate::placement::restore_height(&vault), cx);
            options.focus = false;
            open_window(options, cx, |window, cx| {
                crate::chrome::configure_main(window);
                cx.new(|cx| Motp::new(window, cx, Ok(vault)))
            })
        })();
        match started {
            Ok((handle, app)) => cx
                .spawn(async move |cx| {
                    let result = async {
                        cx.update(|cx| {
                            handle.update(cx, |_, window, cx| verify_startup_center(window, cx))
                        })??;
                        for (appearance, name) in
                            [(Appearance::Light, "light"), (Appearance::Dark, "dark")]
                        {
                            for (page, page_name) in [
                                (Page::Accounts, "accounts"),
                                (Page::Settings, "settings"),
                                (Page::Manual, "setup"),
                                (Page::Backup(BackupMode::Save), "backup"),
                                (Page::Backup(BackupMode::Restore), "restore"),
                                (Page::Backup(BackupMode::TwoFas), "export-2fas"),
                            ] {
                                cx.update(|cx| set_page(handle, &app, appearance, page, cx))?;
                                cx.background_executor()
                                    .timer(Duration::from_millis(200))
                                    .await;
                                let mut attempts = 0;
                                let image = loop {
                                    let (image, scale) = cx.update(|cx| draw(handle, cx))?;
                                    match verify_palette(&image, scale, appearance, page_name) {
                                        Ok(()) => break image,
                                        Err(_) if attempts < 6 => {
                                            attempts += 1;
                                            cx.background_executor()
                                                .timer(Duration::from_millis(100))
                                                .await;
                                        }
                                        Err(error) => return Err(error),
                                    }
                                };
                                image.save(output.join(format!("{page_name}-{name}.png")))?;
                            }
                        }
                        cx.update(|cx| {
                            set_page(handle, &app, Appearance::Light, Page::Accounts, cx)
                        })?;
                        let (idle, scale) = cx.update(|cx| draw(handle, cx))?;
                        cx.update(|cx| {
                            handle.update(cx, |_, window, cx| {
                                window.dispatch_event(
                                    MouseMoveEvent {
                                        position: point(px(310.), px(160.)),
                                        modifiers: Modifiers::none(),
                                        pressed_button: None,
                                    }
                                    .to_platform_input(),
                                    cx,
                                );
                            })
                        })?;
                        cx.background_executor()
                            .timer(Duration::from_millis(175))
                            .await;
                        let (hovered, _) = cx.update(|cx| draw(handle, cx))?;
                        hovered.save(output.join("accounts-hover.png"))?;
                        cx.update(|cx| {
                            handle.update(cx, |_, window, cx| {
                                window.dispatch_event(
                                    MouseDownEvent {
                                        position: point(px(310.), px(160.)),
                                        button: MouseButton::Left,
                                        modifiers: Modifiers::none(),
                                        click_count: 1,
                                        first_mouse: false,
                                    }
                                    .to_platform_input(),
                                    cx,
                                );
                            })
                        })?;
                        cx.background_executor()
                            .timer(Duration::from_millis(120))
                            .await;
                        let (pressed, _) = cx.update(|cx| draw(handle, cx))?;
                        pressed.save(output.join("accounts-pressed.png"))?;
                        let sample = |image: &RgbaImage| {
                            image
                                .get_pixel(
                                    (245. * scale).round() as u32,
                                    (144. * scale).round() as u32,
                                )
                                .0
                        };
                        ensure!(
                            sample(&idle) != sample(&hovered),
                            "Hover did not change the OTP surface"
                        );
                        ensure!(
                            sample(&pressed) != sample(&hovered),
                            "Press did not move the hovered OTP surface"
                        );
                        cx.update(|cx| {
                            handle.update(cx, |_, window, cx| {
                                window.dispatch_event(
                                    gpui_kit::MouseUpEvent {
                                        position: point(px(3.), px(300.)),
                                        button: MouseButton::Left,
                                        modifiers: Modifiers::none(),
                                        click_count: 1,
                                    }
                                    .to_platform_input(),
                                    cx,
                                );
                            })
                        })?;
                        cx.update(|cx| {
                            handle.update(cx, |_, window, _| {
                                crate::chrome::verify_native_caption_is_hidden(window)
                            })
                        })??;
                        cx.update(|cx| {
                            handle.update(cx, |_, window, _| {
                                crate::chrome::verify_resize_controls(window)
                            })
                        })??;
                        cx.update(|cx| {
                            handle.update(cx, |_, window, _| crate::chrome::request_close(window))
                        })?;
                        cx.background_executor()
                            .timer(Duration::from_millis(250))
                            .await;
                        cx.update(|cx| {
                            handle.update(cx, |_, window, cx| -> Result<()> {
                                ensure!(
                                    !window.visibility().is_visible(),
                                    "Close did not hide mOTP to the tray"
                                );
                                ensure!(
                                    app.read(cx).window_work.is_none(),
                                    "The periodic refresh task survived in the tray"
                                );
                                crate::tray::dispatch(crate::tray::Action::Show);
                                Ok(())
                            })
                        })??;
                        cx.background_executor()
                            .timer(Duration::from_millis(200))
                            .await;
                        cx.update(|cx| {
                            handle.update(cx, |_, window, cx| -> Result<()> {
                                ensure!(
                                    window.visibility().is_visible()
                                        && app.read(cx).window_work.is_some(),
                                    "Could not reopen the window from the tray"
                                );
                                window.resize(size(px(540.), px(510.)));
                                Ok(())
                            })
                        })??;
                        cx.background_executor()
                            .timer(Duration::from_millis(850))
                            .await;
                        cx.update(|cx| verify_placement_and_hide(handle, &app, cx))?;
                        cx.background_executor()
                            .timer(Duration::from_millis(250))
                            .await;
                        ensure!(
                            !cx.update(|cx| handle
                                .update(cx, |_, window, _| window.visibility().is_visible()))?,
                            "The Windows window was still visible after auto-hide"
                        );
                        cx.update(|cx| verify_account_unlock(handle, &app, cx))?;
                        cx.update(|cx| {
                            handle.update(cx, |_, window, cx| {
                                app.update(cx, |app, cx| {
                                    app.change(|data| {
                                        data.preferences.auto_lock = true;
                                        Ok(())
                                    })?;
                                    app.active_at = Instant::now() - super::AUTO_LOCK_DELAY;
                                    app.schedule_lock_if_hidden(window, cx);
                                    Ok::<_, anyhow::Error>(())
                                })
                            })
                        })??;
                        cx.background_executor()
                            .timer(Duration::from_millis(180))
                            .await;
                        cx.update(|cx| {
                            handle.update(cx, |_, window, cx| {
                                app.update(cx, |app, cx| {
                                    ensure!(
                                        app.data.is_none(),
                                        "A protected vault did not auto-lock while hidden"
                                    );
                                    app.finish_windows_auth(
                                        WindowsRequest::Unlock,
                                        Ok(Some(VerifiedPassword::from_fixture(WINDOWS_PASSWORD))),
                                        window,
                                        cx,
                                    );
                                    Ok::<_, anyhow::Error>(())
                                })
                            })
                        })??;
                        let fixture = cx.update(|cx| open_qr_fixture(handle, cx))?;
                        cx.background_executor()
                            .timer(Duration::from_millis(300))
                            .await;
                        let scanner = cx.update(|cx| begin_scan(handle, &app, cx))?;
                        cx.update(|cx| {
                            scanner.update(cx, |_, window, _| crate::chrome::request_close(window))
                        })?;
                        cx.background_executor()
                            .timer(Duration::from_millis(240))
                            .await;
                        let scanner = cx.update(|cx| begin_scan(handle, &app, cx))?;
                        let (frame, _) = cx.update(|cx| draw(scanner.into(), cx))?;
                        frame.save(output.join("qr-scan-frame.png"))?;
                        cx.update(|cx| {
                            scanner.update(cx, |scanner, window, cx| {
                                scanner.scan(window, cx);
                            })
                        })?;
                        for _ in 0..25 {
                            cx.background_executor()
                                .timer(Duration::from_millis(150))
                                .await;
                            if cx.update(|cx| fixture_review_ready(&app, scanner, cx))? {
                                break;
                            }
                        }
                        cx.update(|cx| verify_review_and_save(handle, &app, cx))?;
                        cx.update(|cx| fixture.update(cx, |_, window, _| window.remove_window()))?;
                        Ok(())
                    }
                    .await;
                    if let Err(error) = &result {
                        eprintln!("Desktop verification failed: {error:#}");
                    }
                    let _ = sender.send(result);
                    cx.update(|cx| {
                        for handle in cx.windows() {
                            let _ = handle.update(cx, |_, window, _| window.remove_window());
                        }
                        cx.defer(|cx| cx.quit());
                    });
                })
                .detach(),
            Err(error) => {
                let _ = sender.send(Err(error));
                cx.quit();
            }
        }
    });
    receiver.recv().unwrap().unwrap();
}

fn set_page(
    handle: AnyWindowHandle,
    app: &Entity<Motp>,
    appearance: Appearance,
    page: Page,
    cx: &mut App,
) -> Result<()> {
    handle.update(cx, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.appearance(appearance, window, cx);
            if page == Page::Manual {
                app.edit(None, window, cx);
            } else {
                app.go(page, window, cx);
            }
        });
        window.draw(cx).clear(cx);
    })
}

fn draw(handle: AnyWindowHandle, cx: &mut App) -> Result<(RgbaImage, f32)> {
    handle
        .update(cx, |_, window, cx| {
            window.draw(cx).clear(cx);
            Ok((window.render_to_image()?, window.scale_factor()))
        })
        .context("Failed to access the rendered mOTP window")?
}

fn verify_palette(image: &RgbaImage, scale: f32, appearance: Appearance, page: &str) -> Result<()> {
    let (colors, chrome_background) = match appearance {
        Appearance::Light => (
            [[238, 233, 223], [236, 230, 218], [43, 42, 39]],
            [236, 230, 218],
        ),
        Appearance::Dark => ([[27, 27, 26], [21, 21, 21], [220, 216, 207]], [21, 21, 21]),
        Appearance::System => unreachable!(),
    };
    for expected in colors {
        ensure!(
            image
                .pixels()
                .filter(|pixel| pixel.0[..3] == expected)
                .count()
                > 100,
            "{page} rendering is missing RGB {expected:?}"
        );
    }
    let position = |px: f32| (px * scale).round() as u32;
    ensure!(
        image.get_pixel(position(180.), position(22.)).0[..3] == chrome_background,
        "{page} does not show the themed title-bar background",
    );
    let close_ink = colors[2];
    let close_visible = (image.width() - position(37.)..image.width() - position(23.))
        .any(|x| (position(23.)..position(40.)).any(|y| image.get_pixel(x, y).0[..3] == close_ink));
    ensure!(close_visible, "{page} does not show the custom close icon");
    if page == "accounts" {
        let logo_area = image::imageops::crop_imm(
            image,
            image.width() / 2 - position(51.),
            position(15.),
            position(39.),
            position(33.),
        )
        .to_image();
        let mut colors = [false; 3];
        for &image::Rgba([r, g, b, _]) in logo_area.pixels() {
            let (r, g, b) = (i16::from(r), i16::from(g), i16::from(b));
            colors[0] |= b > 185 && b - g > 25 && r > 145;
            colors[1] |= r > 215 && g > 180 && g - b > 45;
            colors[2] |= g > 155 && g - r > 38 && b - r > 15;
        }
        ensure!(
            colors.iter().all(|present| *present),
            "The title-bar logo is missing a brand color"
        );
    }
    Ok(())
}

fn verify_startup_center(window: &Window, cx: &App) -> Result<()> {
    let work_area = cx
        .primary_display()
        .context("No primary display")?
        .visible_bounds();
    let live = window.window_bounds().get_bounds();
    let expected_size = size(px(620.), px(650.)).min(&work_area.size);
    let expected = Bounds::centered_at(work_area.center(), expected_size);
    ensure!(
        (live.size.width - expected.size.width).as_f32().abs() < 2.
            && (live.size.height - expected.size.height).as_f32().abs() < 2.
            && (live.origin.x - expected.origin.x).as_f32().abs() < 3.
            && (live.origin.y - expected.origin.y).as_f32().abs() < 3.,
        "mOTP opened at {live:?} instead of the centered {expected:?}"
    );
    Ok(())
}

fn verify_placement_and_hide(
    handle: AnyWindowHandle,
    app: &Entity<Motp>,
    cx: &mut App,
) -> Result<()> {
    handle.update(cx, |_, window, cx| {
        app.update(cx, |app, cx| {
            let vault = app
                .vault
                .as_ref()
                .context("No vault for window placement")?;
            let saved = crate::placement::restore_height(vault)
                .context("The resized window did not save its height")?;
            let live = window.window_bounds().get_bounds().size;
            ensure!(
                (saved - live.height).as_f32().abs() < 2.
                    && (live.width.as_f32() - 620.).abs() < 2.
                    && (live.height.as_f32() - 510.).abs() < 2.,
                "The resize should change only the window height to 510. Live size {live:?}, saved height {saved:?}"
            );
            app.toggle_auto_hide(cx);
            ensure!(
                app.auto_hide_enabled(),
                "The tray is unavailable for auto-hide"
            );
            app.auto_hide
                .activity(Instant::now() - Duration::from_secs(101));
            app.advance_auto_hide(window, cx);
            Ok(())
        })
    })?
}

const WINDOWS_PASSWORD: &str = "visual fixture Windows password";

fn verify_account_unlock(handle: AnyWindowHandle, app: &Entity<Motp>, cx: &mut App) -> Result<()> {
    const PASSPHRASE: &str = "visual fixture vault passphrase";
    handle.update(cx, |_, window, cx| {
        app.update(cx, |app, cx| {
            let before: Vec<_> = app
                .data
                .as_ref()
                .context("The fixture vault was unavailable")?
                .accounts
                .iter()
                .map(|account| account.id)
                .collect();
            app.go(Page::Passphrase, window, cx);
            for field in [&app.entry, &app.confirmation] {
                field.update(cx, |input, cx| input.set_value(PASSPHRASE, window, cx));
            }
            app.change_passphrase(false, window, cx);
            ensure!(app.access.locked_on_startup(), "Passphrase setup failed");
            app.go(Page::WindowsAccount, window, cx);

            app.busy = true;
            app.finish_windows_auth(
                WindowsRequest::ChangeAccess {
                    enable: true,
                    passphrase: Zeroizing::new(PASSPHRASE.into()),
                },
                Ok(None),
                window,
                cx,
            );
            ensure!(
                !app.access.has_windows() && !app.busy && app.page == Page::WindowsAccount,
                "Cancelling the prompt changed Windows access or left the app busy"
            );

            app.finish_windows_auth(
                WindowsRequest::ChangeAccess {
                    enable: true,
                    passphrase: Zeroizing::new(PASSPHRASE.into()),
                },
                Ok(Some(VerifiedPassword::from_fixture(WINDOWS_PASSWORD))),
                window,
                cx,
            );
            ensure!(
                app.access.has_windows() && app.page == Page::Settings,
                "Windows access enrollment failed"
            );
            app.lock(window, cx);
            ensure!(
                app.data.is_none() && app.windows_unlock,
                "The accounts were not cleared from view when locking the test vault"
            );

            app.finish_windows_auth(
                WindowsRequest::Unlock,
                Ok(Some(VerifiedPassword::from_fixture(
                    "changed fixture password",
                ))),
                window,
                cx,
            );
            ensure!(
                app.data.is_none() && app.status.as_ref().is_some_and(|(_, error)| *error),
                "A Windows password that changed should leave the vault locked"
            );

            app.finish_windows_auth(
                WindowsRequest::Unlock,
                Ok(Some(VerifiedPassword::from_fixture(WINDOWS_PASSWORD))),
                window,
                cx,
            );
            let restored: Vec<_> = app
                .data
                .as_ref()
                .context("The fixture Windows credential did not unlock the vault")?
                .accounts
                .iter()
                .map(|account| account.id)
                .collect();
            ensure!(
                app.page == Page::Accounts && restored == before,
                "Windows unlock did not reopen Accounts with the expected entries"
            );
            Ok(())
        })
    })?
}

const TARGET_URI: &str = "otpauth://hotp/Example%20Scan%3ASelected?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=9&algorithm=SHA256&digits=8&options=OTPKEY.Credential.Windows%3Afixture";
const DECOY_URI: &str =
    "otpauth://totp/Example%20Scan%3ADecoy?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

struct QrFixture {
    target: Arc<Image>,
    decoy: Arc<Image>,
}

impl Render for QrFixture {
    fn render(&mut self, _: &mut Window, _: &mut ViewContext<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .bg(rgb(0xffffff))
            .child(
                img(self.target.clone())
                    .absolute()
                    .left(px(280.))
                    .top(px(170.))
                    .size(px(200.)),
            )
            .child(
                img(self.decoy.clone())
                    .absolute()
                    .left(px(12.))
                    .top(px(190.))
                    .size(px(132.)),
            )
    }
}

fn open_qr_fixture(owner: AnyWindowHandle, cx: &mut App) -> Result<WindowHandle<QrFixture>> {
    let qr = |uri| -> Result<Arc<Image>> {
        let mut bytes = Cursor::new(Vec::new());
        qr_image(uri)?.write_to(&mut bytes, image::ImageFormat::Png)?;
        Ok(Arc::new(Image::from_bytes(
            ImageFormat::Png,
            bytes.into_inner(),
        )))
    };
    let fixture = QrFixture {
        target: qr(TARGET_URI)?,
        decoy: qr(DECOY_URI)?,
    };
    let display_id = owner.update(cx, |_, window, cx| {
        window.display(cx).map(|display| display.id())
    })?;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(
            display_id,
            size(px(760.), px(480.)),
            cx,
        )),
        titlebar: None,
        display_id,
        ..WindowOptions::default()
    };
    let fixture = cx.open_window(options, |_, cx| cx.new(|_| fixture))?;
    fixture.update(cx, |_, window, _| set_always_on_top(window, true))??;
    Ok(fixture)
}

fn begin_scan(
    handle: AnyWindowHandle,
    app: &Entity<Motp>,
    cx: &mut App,
) -> Result<WindowHandle<ScreenScanner>> {
    handle.update(cx, |_, window, cx| {
        app.update(cx, |app, cx| {
            ensure!(
                !app.busy,
                "The account window stayed busy after cancelling the scanner"
            );
            app.edit(None, window, cx);
            app.scan_screen(window, cx);
            Ok(())
        })
    })??;
    super::scanner::active(cx).context("The scan frame did not open")
}

fn fixture_review_ready(
    app: &Entity<Motp>,
    scanner: WindowHandle<ScreenScanner>,
    cx: &mut App,
) -> Result<bool> {
    if let Ok(Some(error)) = scanner.update(cx, |scanner, _, _| scanner.status.clone()) {
        anyhow::bail!("The screen scanner failed: {error}");
    }
    Ok(app
        .read(cx)
        .editor
        .as_ref()
        .is_some_and(|editor| editor.imported_key.is_some()))
}

fn verify_review_and_save(handle: AnyWindowHandle, app: &Entity<Motp>, cx: &mut App) -> Result<()> {
    let expected = Account::from_uri(TARGET_URI)?;
    handle.update(cx, |_, window, cx| {
        app.update(cx, |app, cx| {
            ensure!(
                app.page == Page::Manual,
                "The scanner did not open account review"
            );
            let count = app
                .data
                .as_ref()
                .context("No unlocked fixture vault")?
                .accounts
                .len();
            ensure!(
                count == 2,
                "The scan changed the vault before account review"
            );
            let reviewed = app.build_account(cx)?;
            ensure!(
                reviewed.name == expected.name
                    && reviewed.issuer == expected.issuer
                    && reviewed.algorithm == expected.algorithm
                    && reviewed.digits == expected.digits
                    && reviewed.mode == expected.mode
                    && reviewed.icon
                        == motp::issuer_icon::IssuerIcon::LegacyName(
                            "notebook_account_windows".into()
                        )
                    && reviewed.code_at(0) == expected.code_at(0),
                "The reviewed account did not match the QR code inside the scan frame"
            );
            app.save_editor(window, cx);
            let accounts = &app
                .data
                .as_ref()
                .context("No unlocked fixture vault")?
                .accounts;
            ensure!(
                app.page == Page::Accounts
                    && accounts.len() == 3
                    && accounts.last().is_some_and(|account| {
                        account.name == expected.name && account.code_at(0) == expected.code_at(0)
                    }),
                "Saving the reviewed account did not finish QR import"
            );
            Ok(())
        })
    })?
}
