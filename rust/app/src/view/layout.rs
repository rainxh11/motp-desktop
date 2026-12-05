use super::*;
use crate::{
    chrome,
    ui::{self, Button, TextField},
};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;

fn column() -> Div {
    div().flex().flex_col()
}

fn row() -> Div {
    div().flex().items_center()
}

fn issuer_badge(
    palette: Palette,
    title: &str,
    icon: &IssuerIcon,
    artwork: Option<&Arc<Image>>,
    background: Rgba,
) -> Div {
    let badge = row()
        .justify_center()
        .size(px(44.))
        .flex_shrink_0()
        .overflow_hidden()
        .bg(background)
        .text_color(palette.on_category)
        .rounded(px(6.))
        .border_2()
        .border_color(palette.on_category);
    if let Some(artwork) = artwork {
        return badge.child(img(artwork.clone()).size_full());
    }
    if let Some(symbol) = icon.resolved_symbol() {
        let glyph = match symbol {
            Symbol::Security => IconName::Shield,
            Symbol::Mail => IconName::Mail,
            Symbol::Developer => IconName::Code,
            Symbol::Work => IconName::Briefcase,
        };
        return badge.child(
            svg()
                .path(glyph.path())
                .size(px(20.))
                .text_color(palette.on_category),
        );
    }
    let initial = title
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .collect::<String>();
    badge.child(
        ui::label(initial)
            .text_color(palette.on_category)
            .text_size(px(18.))
            .font_weight(FontWeight::BOLD),
    )
}

fn heading(title: &'static str, summary: &'static str, palette: Palette) -> Div {
    column()
        .gap_3()
        .child(
            ui::label(title.to_uppercase())
                .text_size(px(52.))
                .line_height(px(46.))
                .font_weight(FontWeight::BLACK),
        )
        .child(ui::label(summary).text_color(palette.muted))
}

fn field(name: &'static str, input: &Entity<InputState>, palette: Palette) -> impl IntoElement {
    column()
        .id((ElementId::from("field"), name))
        .gap_2()
        .min_w_0()
        .flex_1()
        .child(ui::label(name).font_weight(FontWeight::SEMIBOLD))
        .child(TextField::new(name, input, palette))
}

fn panel(palette: Palette) -> Div {
    column()
        .gap_4()
        .p_5()
        .bg(palette.surface)
        .rounded(px(10.))
        .border_2()
        .border_color(palette.ink)
        .shadow(crate::theme::hard_shadow(palette.shadow, 4.))
}

fn section(name: &'static str, detail: &'static str, palette: Palette) -> impl IntoElement {
    column()
        .id((ElementId::from("section"), name))
        .gap_1()
        .child(
            ui::label(name.to_uppercase())
                .text_size(px(18.))
                .font_weight(FontWeight::BLACK),
        )
        .child(ui::label(detail).text_color(palette.muted))
}

impl Render for Motp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::for_window(self.appearance, window);
        let contents = match (&self.data, self.page) {
            (None, _) => self.lock_view(palette, cx),
            (Some(data), Page::Accounts) => self.accounts(data, palette, window, cx),
            (Some(data), Page::Settings) => self.settings(data, palette, cx),
            (_, Page::Manual) => self.manual(palette, cx),
            (_, Page::Export) => self.export(palette, cx),
            (_, Page::Passphrase) => self.passphrase(palette, cx),
            #[cfg(windows)]
            (_, Page::WindowsAccount) => self.windows_account(palette, cx),
            (_, Page::Backup(mode)) => self.backup(mode, palette, cx),
            (_, Page::Updates) => self.updates(palette, cx),
            (_, Page::Help) => self.help(palette),
        };
        let (title, leading, trailing) = self.navigation(palette, cx);
        let content = div()
            .id((ElementId::from("main-scroll"), title))
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(
                column()
                    .mx_auto()
                    .max_w(px(760.))
                    .px_4()
                    .pt_4()
                    .pb_5()
                    .child(contents),
            );
        let footer = row()
            .id("footer")
            .gap_3()
            .w_full()
            .min_h(px(27.))
            .flex_shrink_0()
            .px_3()
            .py_1()
            .border_t_1()
            .border_color(palette.soft)
            .text_size(px(11.))
            .child(
                ui::label(concat!("v", env!("CARGO_PKG_VERSION")))
                    .flex_shrink_0()
                    .text_color(palette.muted),
            )
            .when_some(self.status.as_ref(), |footer, (message, error)| {
                footer.child(
                    ui::label(message.clone())
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if *error { palette.danger } else { palette.ink }),
                )
            });
        #[cfg(windows)]
        let footer = footer.when_some(self.auto_hide.countdown, |footer, remaining| {
            footer.child(
                ui::label(format!("Hiding in {remaining}s"))
                    .ml_auto()
                    .text_color(palette.muted),
            )
        });
        let root = column()
            .relative()
            .size_full()
            .border_2()
            .border_color(palette.ink)
            .bg(palette.paper)
            .text_color(palette.ink)
            .font_family(crate::theme::FONT_FAMILY)
            .text_size(px(14.))
            .child(chrome::main_bar(palette, title, leading, trailing))
            .child(content)
            .when_some(
                self.editor.as_ref().filter(|_| self.data.is_some()),
                |root, editor| {
                    root.child(
                        div()
                            .flex_shrink_0()
                            .w_full()
                            .border_t_2()
                            .border_color(palette.ink)
                            .bg(palette.sidebar)
                            .child(
                                div().mx_auto().max_w(px(760.)).px_4().py_3().child(
                                    ui::primary(
                                        palette,
                                        "save-account",
                                        if editor.id.is_some() {
                                            "Save changes"
                                        } else {
                                            "Add account"
                                        },
                                    )
                                    .wide()
                                    .disabled(self.busy)
                                    .on_click(
                                        cx.listener(|app, _, window, cx| {
                                            app.save_editor(window, cx)
                                        }),
                                    ),
                                ),
                            ),
                    )
                },
            )
            .child(footer)
            .when_some(ui::input_menu(window, cx, palette), |root, menu| {
                root.child(menu)
            })
            .capture_key_down(cx.listener(|_, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && ui::dismiss_input_menu(window, cx) {
                    cx.stop_propagation();
                }
            }));
        #[cfg(windows)]
        let root = root
            .capture_key_down(cx.listener(|app, _, _, cx| app.record_window_activity(cx)))
            .capture_any_mouse_down(cx.listener(|app, _, _, cx| app.record_window_activity(cx)))
            .on_mouse_move(cx.listener(|app, _, _, cx| app.record_window_activity(cx)))
            .on_scroll(cx.listener(|app, _, _, cx| app.record_window_activity(cx)));
        root
    }
}

impl Motp {
    fn navigation(&self, palette: Palette, cx: &mut Context<Self>) -> (&'static str, Div, Div) {
        let leading = row();
        let trailing = row().gap_2();
        let Some(data) = self.data.as_ref() else {
            return ("mOTP", leading, trailing);
        };
        let add = || ui::primary(palette, "add-account", "Add account").icon(IconName::CirclePlus);
        if self.page == Page::Accounts {
            return (
                "mOTP",
                leading.child(
                    ui::normal(palette, "nav-settings", "Settings")
                        .icon(IconName::Settings)
                        .on_click(
                            cx.listener(|app, _, window, cx| app.go(Page::Settings, window, cx)),
                        ),
                ),
                trailing
                    .when(!data.accounts.is_empty(), |controls| {
                        controls.child(
                            ui::normal(
                                palette,
                                "manage-accounts",
                                if self.manage_accounts {
                                    "Done managing accounts"
                                } else {
                                    "Search and reorder accounts"
                                },
                            )
                            .icon(if self.manage_accounts {
                                IconName::Check
                            } else {
                                IconName::ListOrdered
                            })
                            .selected(self.manage_accounts)
                            .on_click(cx.listener(
                                |app, _, window, cx| app.toggle_manage_accounts(window, cx),
                            )),
                        )
                    })
                    .child(
                        add()
                            .on_click(cx.listener(|app, _, window, cx| app.edit(None, window, cx))),
                    ),
            );
        }

        let (title, back) = match self.page {
            Page::Settings => ("Settings", Page::Accounts),
            Page::Manual => (
                match self.editor.as_ref() {
                    Some(editor) if editor.id.is_some() => "Edit account",
                    Some(editor) if editor.imported_key.is_some() => "Review account",
                    _ => "Add",
                },
                Page::Accounts,
            ),
            Page::Export => ("Export", Page::Accounts),
            Page::Passphrase => ("Passphrase", Page::Settings),
            #[cfg(windows)]
            Page::WindowsAccount => ("Windows account", Page::Settings),
            Page::Backup(BackupMode::Save) => ("Backup", Page::Settings),
            Page::Backup(BackupMode::Restore) => ("Restore", Page::Settings),
            Page::Backup(BackupMode::TwoFas) => ("Export to 2FAS", Page::Backup(BackupMode::Save)),
            Page::Updates => ("Updates", Page::Settings),
            Page::Help => ("Help", Page::Settings),
            Page::Accounts => unreachable!(),
        };
        let leading = leading.child(
            ui::normal(palette, "nav-back", "Back")
                .icon(IconName::ChevronLeft)
                .on_click(cx.listener(move |app, _, window, cx| app.go(back, window, cx))),
        );
        let trailing = trailing
            .when(self.page == Page::Settings, |controls| {
                controls.child(
                    add().on_click(cx.listener(|app, _, window, cx| app.edit(None, window, cx))),
                )
            })
            .when(self.adding_account(), |controls| {
                #[cfg(windows)]
                let controls = controls.child(
                    ui::normal(palette, "scan-screen", "Scan QR code on screen")
                        .icon(IconName::ScanQrCode)
                        .disabled(self.busy)
                        .on_click(cx.listener(|app, _, window, cx| app.scan_screen(window, cx))),
                );
                #[cfg(not(windows))]
                let controls = controls.child(
                    ui::normal(palette, "choose-image-header", "Open QR image")
                        .icon(IconName::QrCode)
                        .disabled(self.busy)
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.choose_file(FileAction::Qr, window, cx)
                        })),
                );
                controls
            });
        (title, leading, trailing)
    }

    fn lock_view(&self, palette: Palette, cx: &mut Context<Self>) -> Div {
        if self.fatal {
            return column().child(heading(
                "Vault unavailable",
                "Close mOTP and try opening it again.",
                palette,
            ));
        }
        column()
            .gap_6()
            .child(heading(
                "Vault locked",
                if self.windows_unlock {
                    "Use your vault passphrase or verify your Windows account."
                } else {
                    "Enter your vault passphrase to access your codes."
                },
                palette,
            ))
            .child(
                panel(palette)
                    .child(field("Vault passphrase", &self.entry, palette))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                ui::primary(palette, "unlock", "Unlock vault")
                                    .disabled(self.busy)
                                    .on_click(
                                        cx.listener(|app, _, window, cx| app.unlock(window, cx)),
                                    ),
                            )
                            .when(self.windows_unlock, |controls| {
                                #[cfg(windows)]
                                let controls = controls.child(
                                    ui::normal(palette, "unlock-windows", "Use Windows account")
                                        .disabled(self.busy)
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.windows_auth(WindowsAction::Unlock, window, cx)
                                        })),
                                );
                                controls
                            }),
                    )
                    .when(!self.windows_unlock, |content| {
                        #[cfg(windows)]
                        let content = content.child(self.reset_controls(palette, cx));
                        content
                    }),
            )
    }

    #[cfg(windows)]
    fn reset_controls(&self, palette: Palette, cx: &mut Context<Self>) -> Div {
        if self.reset_confirmation {
            return column()
                .gap_2()
                .child(
                    ui::label(
                        "Reset permanently erases all OTP accounts and the vault passphrase.",
                    )
                    .text_color(palette.danger),
                )
                .child(
                    row()
                        .gap_2()
                        .child(
                            Button::new(palette, "reset-vault-confirm", "Erase the vault")
                                .danger()
                                .disabled(self.busy)
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.windows_auth(WindowsAction::Reset, window, cx)
                                })),
                        )
                        .child(
                            ui::normal(palette, "reset-vault-cancel", "Cancel")
                                .disabled(self.busy)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.reset_confirmation = false;
                                    cx.notify();
                                })),
                        ),
                );
        }
        row().child(
            ui::normal(palette, "reset-vault", "Reset vaultâ€¦")
                .disabled(self.busy)
                .on_click(cx.listener(|app, _, _, cx| {
                    app.reset_confirmation = true;
                    cx.notify();
                })),
        )
    }

    fn accounts(
        &self,
        data: &Data,
        palette: Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let page = column().gap_3();
        if data.accounts.is_empty() {
            return page.child(
                panel(palette)
                    .items_center()
                    .justify_center()
                    .min_h(px(184.))
                    .child(img(crate::LOGO_PATH).size(px(50.)))
                    .child(ui::label("Add your first account").font_weight(FontWeight::BOLD))
                    .child(
                        ui::primary(palette, "first-account", "Add account")
                            .on_click(cx.listener(|app, _, window, cx| app.edit(None, window, cx))),
                    ),
            );
        }
        let query = self.search.read(cx).value().trim().to_lowercase();
        let mut matches = data
            .accounts
            .iter()
            .filter(|account| {
                account.issuer.to_lowercase().contains(&query)
                    || account.name.to_lowercase().contains(&query)
                    || account
                        .display_name
                        .as_ref()
                        .is_some_and(|name| name.to_lowercase().contains(&query))
            })
            .peekable();
        let page = page.when(self.manage_accounts, |page| {
            page.child(TextField::new("Search accounts", &self.search, palette).clearable())
        });
        if matches.peek().is_none() {
            return page.child(panel(palette).child(ui::label("No accounts match your search.")));
        }
        page.children(matches.map(|account| self.account_card(account, palette, window, cx)))
    }

    fn account_card(
        &self,
        account: &Account,
        palette: Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = account.id;
        let title = account.title();
        let seconds = unix_seconds();
        let timing = match account.mode {
            Mode::Totp { period } => code::countdown(
                u64::from(period) - seconds % u64::from(period),
                period,
                palette,
            )
            .into_any_element(),
            Mode::Hotp { counter } => column()
                .items_end()
                .text_size(px(11.))
                .text_color(palette.muted)
                .child(ui::label("HOTP").font_weight(FontWeight::BOLD))
                .child(format!("Counter {counter}"))
                .into_any_element(),
        };

        column()
            .id(format!("account-{id}"))
            .gap_1()
            .px_3()
            .pt_3()
            .pb_2()
            .bg(palette.surface)
            .rounded(px(10.))
            .border_2()
            .border_color(palette.ink)
            .shadow(crate::theme::hard_shadow(palette.shadow, 3.))
            .child(
                row()
                    .gap_3()
                    .child(issuer_badge(
                        palette,
                        title,
                        &account.icon,
                        self.issuer_images.get(&id),
                        if matches!(account.mode, Mode::Totp { .. }) {
                            palette.lavender
                        } else {
                            palette.yellow
                        },
                    ))
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(17.))
                                    .font_weight(FontWeight::BOLD)
                                    .child(title.to_owned()),
                            )
                            .when(
                                title != account.name
                                    || (!account.issuer.is_empty()
                                        && account.display_name.is_none()),
                                |identity| {
                                    identity.child(
                                        div()
                                            .truncate()
                                            .text_color(palette.muted)
                                            .child(account.name.clone()),
                                    )
                                },
                            ),
                    )
                    .child(timing),
            )
            .child(
                row()
                    .gap_1()
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(
                                Button::new(palette, "remove-account", "Remove account")
                                    .small()
                                    .icon(IconName::Trash)
                                    .danger()
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.remove_confirmation = Some(id);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ui::normal(palette, "edit-account", "Edit account")
                                    .small()
                                    .icon(IconName::Pencil)
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.edit(Some(id), window, cx)
                                    })),
                            ),
                    )
                    .child(self.code_button(account, seconds, palette, window, cx))
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .justify_end()
                            .gap_2()
                            .when(matches!(account.mode, Mode::Hotp { .. }), |actions| {
                                actions.child(
                                    ui::normal(palette, "next-code", "Next HOTP code")
                                        .small()
                                        .icon(IconName::RefreshCw)
                                        .on_click(
                                            cx.listener(move |app, _, _, cx| app.advance(id, cx)),
                                        ),
                                )
                            })
                            .child(
                                ui::normal(palette, "account-export", "Export account")
                                    .small()
                                    .icon(IconName::Share)
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.go(Page::Export, window, cx);
                                        app.export_id = Some(id);
                                    })),
                            ),
                    ),
            )
            .when(self.manage_accounts, |card| {
                card.child(
                    row()
                        .gap_2()
                        .border_t_1()
                        .border_color(palette.soft)
                        .pt_2()
                        .mt_1()
                        .child(
                            ui::normal(palette, "move-up", "Move up")
                                .small()
                                .icon(IconName::ArrowUp)
                                .on_click(
                                    cx.listener(move |app, _, _, cx| app.reorder(id, -1, cx)),
                                ),
                        )
                        .child(
                            ui::normal(palette, "move-down", "Move down")
                                .small()
                                .icon(IconName::ArrowDown)
                                .on_click(cx.listener(move |app, _, _, cx| app.reorder(id, 1, cx))),
                        ),
                )
            })
            .when(self.remove_confirmation == Some(id), |card| {
                card.child(
                    row()
                        .gap_2()
                        .flex_wrap()
                        .border_t_1()
                        .border_color(palette.soft)
                        .pt_2()
                        .mt_1()
                        .child(ui::label("Remove this account?").flex_1())
                        .child(
                            ui::normal(palette, "cancel-removal", "Cancel")
                                .small()
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.remove_confirmation = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new(palette, "confirm-removal", "Remove")
                                .danger()
                                .small()
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.remove(id, window, cx)
                                })),
                        ),
                )
            })
    }

    fn manual(&self, palette: Palette, cx: &mut Context<Self>) -> Div {
        let Some(editor) = self.editor.as_ref() else {
            return column();
        };
        let hotp = editor.hotp;
        let algorithm = editor.algorithm;
        let digits = editor.digits;
        let issuer = editor.issuer.read(cx).value();
        let account = editor.name.read(cx).value();
        let title = if issuer.trim().is_empty() {
            account.trim()
        } else {
            issuer.trim()
        };
        let choices = [
            ("algo-sha1", "SHA-1", Algorithm::Sha1),
            ("algo-sha256", "SHA-256", Algorithm::Sha256),
            ("algo-sha512", "SHA-512", Algorithm::Sha512),
        ];

        column()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_4()
                    .child(field("Issuer", &editor.issuer, palette))
                    .child(
                        column()
                            .items_center()
                            .gap_1()
                            .child(issuer_badge(
                                palette,
                                title,
                                &editor.icon,
                                editor.icon_image.as_ref(),
                                palette.lavender,
                            ))
                            .child(
                                ui::normal(
                                    palette,
                                    "change-icon",
                                    if editor.show_icons {
                                        "Done"
                                    } else {
                                        "Change icon"
                                    },
                                )
                                .small()
                                .on_click(cx.listener(
                                    |app, _, _, cx| {
                                        if let Some(editor) = &mut app.editor {
                                            editor.show_icons = !editor.show_icons;
                                            cx.notify();
                                        }
                                    },
                                )),
                            ),
                    ),
            )
            .when(editor.show_icons, |form| {
                form.child(self.issuer_icon_choices(editor, palette, cx))
            })
            .child(field("Account", &editor.name, palette))
            .child(field("Secret", &editor.secret, palette))
            .child(
                column()
                    .gap_2()
                    .child(ui::label("Mode").font_weight(FontWeight::SEMIBOLD))
                    .child(
                        row().gap_2().children(
                            [
                                ("choose-totp", "Time-based OTP", false),
                                ("choose-hotp", "Counter-based OTP", true),
                            ]
                            .map(|(id, caption, value)| {
                                ui::choice(palette, id, caption, hotp == value).on_click(
                                    cx.listener(move |app, _, window, cx| {
                                        if let Some(editor) = &mut app.editor
                                            && editor.hotp != value
                                        {
                                            editor.hotp = value;
                                            editor.amount.update(cx, |input, cx| {
                                                input.set_value(
                                                    if value { "0" } else { "30" },
                                                    window,
                                                    cx,
                                                );
                                            });
                                            cx.notify();
                                        }
                                    }),
                                )
                            }),
                        ),
                    ),
            )
            .child(
                column()
                    .gap_2()
                    .child(ui::label("Algorithm").font_weight(FontWeight::SEMIBOLD))
                    .child(row().gap_2().children(choices.map(|(id, caption, value)| {
                        ui::choice(palette, id, caption, value == algorithm).on_click(cx.listener(
                            move |app, _, _, cx| {
                                if let Some(editor) = &mut app.editor {
                                    editor.algorithm = value;
                                    cx.notify();
                                }
                            },
                        ))
                    }))),
            )
            .child(
                row()
                    .gap_4()
                    .items_end()
                    .child(
                        column()
                            .gap_2()
                            .child(ui::label("Digits").font_weight(FontWeight::SEMIBOLD))
                            .child(row().gap_2().children(
                                [("digit-six", "6", 6), ("digit-eight", "8", 8)].map(
                                    |(id, caption, value)| {
                                        ui::choice(palette, id, caption, value == digits).on_click(
                                            cx.listener(move |app, _, _, cx| {
                                                if let Some(editor) = &mut app.editor {
                                                    editor.digits = value;
                                                    cx.notify();
                                                }
                                            }),
                                        )
                                    },
                                ),
                            )),
                    )
                    .child(field(
                        if hotp {
                            "Initial counter"
                        } else {
                            "Period in seconds"
                        },
                        &editor.amount,
                        palette,
                    )),
            )
            .when(self.adding_account(), |form| {
                form.child(
                    row()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            ui::normal(palette, "choose-image", "Open QR image")
                                .small()
                                .disabled(self.busy)
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.choose_file(FileAction::Qr, window, cx)
                                })),
                        )
                        .child(
                            ui::normal(
                                palette,
                                "show-link",
                                if editor.show_import {
                                    "Hide setup link"
                                } else {
                                    "Use a setup link"
                                },
                            )
                            .small()
                            .on_click(cx.listener(|app, _, _, cx| {
                                if let Some(editor) = &mut app.editor {
                                    editor.show_import = !editor.show_import;
                                    cx.notify();
                                }
                            })),
                        ),
                )
                .when(editor.show_import, |form| {
                    form.child(
                        panel(palette)
                            .child(field("Setup link", &self.entry, palette))
                            .child(
                                row().child(
                                    ui::primary(palette, "save-link", "Add from link")
                                        .disabled(self.busy)
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.add_uri(window, cx)
                                        })),
                                ),
                            ),
                    )
                })
            })
    }

    fn issuer_icon_choices(
        &self,
        editor: &Editor,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let choices = [
            ("issuer-auto", "Initial", IssuerIcon::Initials),
            (
                "issuer-security",
                "Security",
                IssuerIcon::Symbol(Symbol::Security),
            ),
            ("issuer-mail", "Mail", IssuerIcon::Symbol(Symbol::Mail)),
            (
                "issuer-code",
                "Developer",
                IssuerIcon::Symbol(Symbol::Developer),
            ),
            ("issuer-work", "Work", IssuerIcon::Symbol(Symbol::Work)),
        ];
        let editor_id = editor.issuer.entity_id();
        panel(palette).gap_2().p_3().child(
            row()
                .gap_2()
                .flex_wrap()
                .children(choices.map(|(id, label, icon)| {
                    ui::choice(palette, id, label, editor.icon == icon)
                        .small()
                        .disabled(self.busy)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(editor) = &mut app.editor {
                                editor.set_icon(icon.clone());
                                cx.notify();
                            }
                        }))
                }))
                .child(
                    ui::normal(palette, "issuer-image", "Choose image…")
                        .small()
                        .disabled(self.busy)
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.choose_file(FileAction::AccountIcon(editor_id), window, cx);
                        })),
                ),
        )
    }

    fn export(&self, palette: Palette, cx: &mut Context<Self>) -> Div {
        let mut page = column().gap_5().child(heading(
            "Export account",
            "Anyone with this setup link or QR code can generate your codes.",
            palette,
        ));
        let Some(id) = self.export_id else {
            return page;
        };
        let Some(account) = self.account(id) else {
            return page;
        };
        let Ok(uri) = account.uri() else {
            return page;
        };
        let mut content = panel(palette).child(
            row()
                .gap_2()
                .child(
                    ui::primary(palette, "copy-link", "Copy setup link").on_click(cx.listener(
                        move |app, _, _, cx| {
                            let result = app
                                .account(id)
                                .context("The account is unavailable.")
                                .and_then(Account::uri);
                            match result {
                                Ok(uri) => {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        uri.to_string(),
                                    ));
                                    app.report(Ok("Setup link copied."));
                                }
                                Err(error) => app.report(Err(error)),
                            }
                            cx.notify();
                        },
                    )),
                )
                .child(
                    ui::normal(palette, "copy-qr", "Copy QR image")
                        .on_click(cx.listener(move |app, _, _, cx| copy_qr(app, id, cx))),
                )
                .child(ui::normal(palette, "done-export", "Done").on_click(
                    cx.listener(move |app, _, window, cx| app.edit(Some(id), window, cx)),
                )),
        );
        if let Ok(code) = qrcode::QrCode::new(uri.as_bytes()) {
            let width = code.width();
            let colors = code.to_colors();
            let quiet = 4;
            let module = (270 / (width + quiet * 2)).max(2) as f32;
            content = content.child(
                column()
                    .self_start()
                    .bg(white())
                    .p(px(module * quiet as f32))
                    .children(colors.chunks(width).map(|colors| {
                        row()
                            .h(px(module))
                            .children(colors.iter().copied().map(|color| {
                                div().size(px(module)).bg(if color == qrcode::Color::Dark {
                                    black()
                                } else {
                                    white()
                                })
                            }))
                    })),
            );
        }
        page = page.child(content);
        page
    }

    fn settings(&self, data: &Data, palette: Palette, cx: &mut Context<Self>) -> Div {
        let enabled = self.access.locked_on_startup();
        let preferences = &data.preferences;
        let switches = column()
            .gap_1()
            .child(
                Button::new(palette, "hide-codes", "Mask OTP codes")
                    .switch(preferences.hide_codes)
                    .wide()
                    .on_click(cx.listener(|app, _, _, cx| {
                        let result = app.change(|data| {
                            data.preferences.hide_codes = !data.preferences.hide_codes;
                            Ok(())
                        });
                        app.report(result.map(|_| "Privacy setting saved."));
                        cx.notify();
                    })),
            )
            .child(
                Button::new(palette, "change-passphrase", "Vault passphrase")
                    .switch(enabled)
                    .wide()
                    .on_click(
                        cx.listener(|app, _, window, cx| app.go(Page::Passphrase, window, cx)),
                    ),
            );
        #[cfg(windows)]
        let switches = switches
            .child(
                Button::new(palette, "windows-account", "Windows account unlock")
                    .detail("Recover access to the vault")
                    .switch(self.access.has_windows())
                    .wide()
                    .disabled(!enabled || self.busy)
                    .on_click(
                        cx.listener(|app, _, window, cx| app.go(Page::WindowsAccount, window, cx)),
                    ),
            )
            .child(
                Button::new(palette, "auto-hide", "Auto-hide")
                    .detail("Hide to the tray when idle or after copying")
                    .switch(preferences.auto_hide)
                    .wide()
                    .disabled(self.tray.is_none())
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_auto_hide(cx))),
            );
        column()
            .gap_4()
            .child(
                switches.child(
                    Button::new(palette, "always-on-top", "Always on top")
                        .switch(preferences.always_on_top)
                        .wide()
                        .on_click(cx.listener({
                            let active = !preferences.always_on_top;
                            move |app, _, window, cx| app.toggle_always_on_top(active, window, cx)
                        })),
                ),
            )
            .child(
                column()
                    .gap_3()
                    .items_center()
                    .pt_4()
                    .border_t_2()
                    .border_color(palette.ink)
                    .child(
                        ui::label("Back up or restore your accounts.")
                            .text_center()
                            .text_color(palette.muted),
                    )
                    .child(
                        row()
                            .gap_3()
                            .w_full()
                            .max_w(px(420.))
                            .child(
                                div().flex_1().child(
                                    ui::primary(palette, "settings-backup", "Backup")
                                        .wide()
                                        .disabled(self.busy)
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.go(Page::Backup(BackupMode::Save), window, cx)
                                        })),
                                ),
                            )
                            .child(
                                div().flex_1().child(
                                    ui::normal(palette, "settings-restore", "Restore")
                                        .wide()
                                        .disabled(self.busy)
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.go(Page::Backup(BackupMode::Restore), window, cx)
                                        })),
                                ),
                            ),
                    ),
            )
            .child(
                column()
                    .items_center()
                    .pt_4()
                    .border_t_1()
                    .border_color(palette.soft)
                    .child(
                        row()
                            .gap_3()
                            .w_full()
                            .max_w(px(420.))
                            .child(
                                div().flex_1().child(
                                    ui::normal(palette, "settings-updates", "Check for updates")
                                        .wide()
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.go(Page::Updates, window, cx)
                                        })),
                                ),
                            )
                            .child(
                                div().flex_1().child(
                                    ui::normal(palette, "settings-help", "Help")
                                        .wide()
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.go(Page::Help, window, cx)
                                        })),
                                ),
                            ),
                    ),
            )
            .child(
                column()
                    .gap_3()
                    .pt_4()
                    .border_t_1()
                    .border_color(palette.soft)
                    .child(ui::label("APPEARANCE").font_weight(FontWeight::BLACK))
                    .child(
                        row().gap_3().flex_wrap().children(
                            [
                                ("theme-system", "System", Appearance::System),
                                ("theme-light", "Light", Appearance::Light),
                                ("theme-dark", "Dark", Appearance::Dark),
                            ]
                            .map(|(id, caption, appearance)| {
                                ui::appearance_tile(
                                    palette,
                                    id,
                                    caption,
                                    appearance,
                                    self.appearance == appearance,
                                )
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.appearance(appearance, window, cx)
                                    },
                                ))
                            }),
                        ),
                    ),
            )
            .child(
                column()
                    .gap_2()
                    .pt_3()
                    .when(enabled, |settings| {
                        settings.child(
                            Button::new(palette, "auto-lock", "Auto-lock")
                                .detail("Lock after one minute in the background")
                                .switch(preferences.auto_lock)
                                .wide()
                                .on_click(cx.listener(|app, _, _, cx| {
                                    let result = app.change(|data| {
                                        data.preferences.auto_lock = !data.preferences.auto_lock;
                                        Ok(())
                                    });
                                    app.report(result.map(|_| "Auto-lock setting saved."));
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        row()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                ui::normal(palette, "vault-location", "Show vault location")
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        if let Some(vault) = &app.vault {
                                            cx.reveal_path(vault.storage_location());
                                        }
                                    })),
                            )
                            .when(enabled, |actions| {
                                actions.child(ui::normal(palette, "lock", "Lock vault").on_click(
                                    cx.listener(|app, _, window, cx| app.lock(window, cx)),
                                ))
                            }),
                    ),
            )
    }

    fn help(&self, palette: Palette) -> Div {
        column().gap_3().child(
            panel(palette)
                .child(section("Copy a code", "Select the OTP to copy it. If codes are masked, select once to reveal and again to copy.", palette))
                .child(section("Add an account", "Use the setup key, a QR code, or an otpauth setup link provided by your service.", palette))
                .child(section("Move accounts", "Use the export icon on an account to transfer it. Use Backup and Restore in Settings to move a collection.", palette)),
        )
    }

    fn updates(&self, palette: Palette, cx: &mut Context<Self>) -> Div {
        let configured = self
            .data
            .as_ref()
            .is_some_and(|data| data.preferences.release_feed.is_some());
        let mut panel = panel(palette)
            .child(ui::label(concat!(
                "Installed version ",
                env!("CARGO_PKG_VERSION")
            )))
            .child(field("Release feed URL", &self.entry, palette))
            .child(
                row()
                    .gap_2()
                    .child(
                        ui::primary(palette, "check-update", "Check for updates")
                            .disabled(self.busy)
                            .on_click(
                                cx.listener(|app, _, window, cx| app.check_updates(window, cx)),
                            ),
                    )
                    .when(configured, |actions| {
                        actions.child(
                            ui::normal(palette, "clear-release-feed", "Use default feed")
                                .disabled(self.busy)
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.clear_release_feed(window, cx)
                                })),
                        )
                    }),
            );
        if let Some(UpdateStatus::Available {
            version,
            release_url,
            download_url,
        }) = &self.update_result
        {
            let version_text = format!(
                "Version {version} is available from {}.",
                release_url.host_str().unwrap_or_default()
            );
            let destination = release_url.as_str().to_owned();
            let download = download_url.clone();
            panel = panel.child(
                row()
                    .gap_3()
                    .flex_wrap()
                    .child(ui::label(version_text))
                    .when_some(download, |actions, url| {
                        actions.child(
                            ui::primary(palette, "download-update", "Download Windows x64 ZIP")
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                    })
                    .child(
                        ui::normal(palette, "open-release-page", "Open release page")
                            .on_click(move |_, _, cx| cx.open_url(&destination)),
                    ),
            );
        }
        column()
            .gap_5()
            .child(heading(
                "Updates",
                "Check an HTTPS release feed for mOTP.",
                palette,
            ))
            .child(panel)
    }

    fn passphrase(&self, palette: Palette, cx: &mut Context<Self>) -> Div {
        column()
            .gap_5()
            .child(heading(
                "Vault passphrase",
                "Use at least eight characters.",
                palette,
            ))
            .child(
                panel(palette)
                    .child(field("New passphrase", &self.entry, palette))
                    .child(field("Confirm passphrase", &self.confirmation, palette))
                    .child(
                        row()
                            .gap_2()
                            .child(ui::primary(palette, "set-passphrase", "Save passphrase").on_click(
                                cx.listener(|app, _, window, cx| {
                                    app.change_passphrase(false, window, cx)
                                }),
                            ))
                            .when(self.access.locked_on_startup(), |item| {
                                item.child(
                                    ui::normal(palette, "remove-passphrase", "Remove passphrase").on_click(
                                        cx.listener(|app, _, window, cx| {
                                            app.change_passphrase(true, window, cx)
                                        }),
                                    ),
                                )
                            }),
                    )
                    .when(self.access.has_windows(), |panel| {
                        panel.child(ui::label("Changing or removing the vault passphrase turns off Windows account unlock.").text_color(palette.muted))
                    }),
            )
    }

    #[cfg(windows)]
    fn windows_account(&self, palette: Palette, cx: &mut Context<Self>) -> Div {
        let enabled = self.access.has_windows();
        column()
            .gap_5()
            .child(heading(
                "Windows account unlock",
                "Use the Windows account that runs mOTP as another way to unlock your vault.",
                palette,
            ))
            .child(
                panel(palette)
                    .child(field("Current vault passphrase", &self.entry, palette))
                    .child(
                        ui::label("Windows will ask for your account password.")
                            .text_color(palette.muted),
                    )
                    .child(
                        row()
                            .gap_2()
                            .child(
                                ui::primary(
                                    palette,
                                    "windows-account-confirm",
                                    if enabled {
                                        "Turn off Windows account unlock"
                                    } else {
                                        "Enable Windows account unlock"
                                    },
                                )
                                .disabled(self.busy)
                                .on_click(cx.listener(
                                    |app, _, window, cx| {
                                        app.windows_auth(WindowsAction::Configure, window, cx)
                                    },
                                )),
                            )
                            .child(
                                ui::normal(palette, "windows-account-back", "Back")
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.go(Page::Settings, window, cx)
                                    })),
                            ),
                    ),
            )
    }

    fn backup(&self, mode: BackupMode, palette: Palette, cx: &mut Context<Self>) -> Div {
        if mode == BackupMode::TwoFas {
            return column().child(
                panel(palette)
                    .child(field("2FAS backup password", &self.entry, palette))
                    .child(
                        row()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                ui::primary(palette, "save-encrypted-2fas", "Save with password")
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.choose_file(
                                            FileAction::TwoFasBackup { encrypted: true },
                                            window,
                                            cx,
                                        )
                                    })),
                            )
                            .child(
                                ui::normal(palette, "save-plain-2fas", "Save without password")
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.choose_file(
                                            FileAction::TwoFasBackup { encrypted: false },
                                            window,
                                            cx,
                                        )
                                    })),
                            ),
                    )
                    .child(
                        ui::label(
                            "A backup without a password stores your setup keys in plaintext.",
                        )
                        .text_color(palette.muted),
                    ),
            );
        }
        let save = mode == BackupMode::Save;
        let (label, action, description) = if save {
            (
                "Save encrypted backup",
                FileAction::Backup,
                "Choose a passphrase for the backup file.",
            )
        } else {
            (
                "Choose backup file",
                FileAction::Restore,
                "Choose an mOTP, Certchip PEM, or 2FAS backup. Leave the passphrase blank for a 2FAS backup without a password.",
            )
        };
        column().child(
            panel(palette)
                .child(ui::label(description).text_color(palette.muted))
                .child(field("Backup passphrase", &self.entry, palette))
                .child(
                    row()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            ui::primary(palette, "backup-file", label)
                                .disabled(self.busy)
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.choose_file(action, window, cx)
                                })),
                        )
                        .when(save, |actions| {
                            actions
                                .child(
                                    ui::normal(
                                        palette,
                                        "save-certchip-backup",
                                        "Export Certchip PEM",
                                    )
                                    .disabled(self.busy)
                                    .on_click(cx.listener(
                                        |app, _, window, cx| {
                                            app.choose_file(FileAction::LegacyBackup, window, cx)
                                        },
                                    )),
                                )
                                .child(
                                    ui::normal(palette, "open-2fas-export", "Export to 2FAS")
                                        .disabled(self.busy)
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.go(Page::Backup(BackupMode::TwoFas), window, cx)
                                        })),
                                )
                        }),
                ),
        )
    }
}
