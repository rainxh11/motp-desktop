#[cfg(windows)]
mod auto_hide;
mod code;
mod layout;
#[cfg(windows)]
mod scanner;
#[cfg(all(windows, test, feature = "visual-verification"))]
mod visual_tests;

use crate::{
    otp::{Account, Algorithm, Mode, unix_seconds},
    theme::Palette,
    vault::{self, Access, Appearance, Data, Opened, Vault},
};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use gpui_kit::{base::input::InputState, *};
use motp::{
    issuer_icon::{IssuerIcon, IssuerImage, Symbol},
    updates::{self, UpdateStatus},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;
use zeroize::Zeroizing;

const AUTO_LOCK_DELAY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Accounts,
    Settings,
    Manual,
    Export,
    Passphrase,
    #[cfg(windows)]
    WindowsAccount,
    Backup(BackupMode),
    Updates,
    Help,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BackupMode {
    Save,
    Restore,
    TwoFas,
}

#[derive(Clone, Copy)]
enum FileAction {
    Qr,
    AccountIcon(EntityId),
    Restore,
    Backup,
    LegacyBackup,
    TwoFasBackup { encrypted: bool },
}

#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum WindowsAction {
    Unlock,
    Configure,
    Reset,
}

#[cfg(windows)]
enum WindowsRequest {
    Unlock,
    ChangeAccess {
        enable: bool,
        passphrase: Zeroizing<String>,
    },
    Reset,
}

struct Editor {
    id: Option<Uuid>,
    issuer: Entity<InputState>,
    name: Entity<InputState>,
    secret: Entity<InputState>,
    imported_key: Option<Zeroizing<String>>,
    amount: Entity<InputState>,
    hotp: bool,
    digits: u32,
    algorithm: Algorithm,
    icon: IssuerIcon,
    icon_image: Option<Arc<Image>>,
    show_icons: bool,
    show_import: bool,
}

impl Editor {
    fn new(account: Option<&Account>, window: &mut Window, cx: &mut App) -> Self {
        let mode = account.map(|a| a.mode).unwrap_or(Mode::Totp { period: 30 });
        let amount = match mode {
            Mode::Totp { period } => period.to_string(),
            Mode::Hotp { counter } => counter.to_string(),
        };
        let icon = account
            .map(|account| account.icon.clone())
            .unwrap_or_default();
        let icon_image = issuer_image(&icon);
        Self {
            id: account.map(|a| a.id),
            issuer: input(
                window,
                cx,
                "Service name",
                account.map_or("", |a| &a.issuer),
                false,
            ),
            name: input(
                window,
                cx,
                "Email or username",
                account.map_or("", |a| &a.name),
                false,
            ),
            secret: input(
                window,
                cx,
                if account.is_some() {
                    "Leave blank to keep the current key"
                } else {
                    "Base32 setup key"
                },
                "",
                true,
            ),
            imported_key: None,
            amount: input(window, cx, "", &amount, false),
            hotp: matches!(mode, Mode::Hotp { .. }),
            digits: account.map_or(6, |a| a.digits),
            algorithm: account.map_or(Algorithm::Sha1, |a| a.algorithm),
            icon,
            icon_image,
            show_icons: false,
            show_import: false,
        }
    }

    fn set_icon(&mut self, icon: IssuerIcon) {
        self.icon_image = issuer_image(&icon);
        self.icon = icon;
    }

    fn from_import(account: &Account, window: &mut Window, cx: &mut App) -> Self {
        let mut editor = Self::new(Some(account), window, cx);
        editor.id = None;
        editor.imported_key = Some(account.secret_base32());
        editor
    }
}

fn issuer_image(icon: &IssuerIcon) -> Option<Arc<Image>> {
    let IssuerIcon::Image(image) = icon else {
        return None;
    };
    Some(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        image.png().to_vec(),
    )))
}

pub struct Motp {
    #[cfg(windows)]
    tray: Option<crate::tray::Tray>,
    vault: Option<Vault>,
    data: Option<Data>,
    issuer_images: HashMap<Uuid, Arc<Image>>,
    access: Access,
    windows_unlock: bool,
    #[cfg(windows)]
    reset_confirmation: bool,
    page: Page,
    appearance: Appearance,
    editor: Option<Editor>,
    search: Entity<InputState>,
    manage_accounts: bool,
    remove_confirmation: Option<Uuid>,
    code_interactions: HashMap<Uuid, code::Interaction>,
    entry: Entity<InputState>,
    confirmation: Entity<InputState>,
    status: Option<(SharedString, bool)>,
    fatal: bool,
    revealed: Option<(Uuid, Instant)>,
    export_id: Option<Uuid>,
    active_at: Instant,
    window_work: Option<Task<()>>,
    #[cfg(windows)]
    auto_hide: auto_hide::AutoHide,
    #[cfg(windows)]
    placement_changed_at: Option<Instant>,
    busy: bool,
    update_result: Option<UpdateStatus>,
}

fn input(
    window: &mut Window,
    cx: &mut App,
    hint: &str,
    value: &str,
    masked: bool,
) -> Entity<InputState> {
    let field = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(hint.to_owned())
            .default_value(value.to_owned())
            .masked(masked)
    });
    crate::ui::wire_input_menu(&field, cx);
    field
}

impl Motp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, vault: Result<Vault>) -> Self {
        let mut app = Self {
            #[cfg(windows)]
            tray: None,
            vault: None,
            data: None,
            issuer_images: HashMap::new(),
            access: Access::default(),
            windows_unlock: false,
            #[cfg(windows)]
            reset_confirmation: false,
            page: Page::Accounts,
            appearance: Appearance::System,
            editor: None,
            manage_accounts: false,
            remove_confirmation: None,
            code_interactions: HashMap::new(),
            status: None,
            fatal: false,
            revealed: None,
            export_id: None,
            active_at: Instant::now(),
            window_work: None,
            #[cfg(windows)]
            auto_hide: auto_hide::AutoHide::new(Instant::now()),
            #[cfg(windows)]
            placement_changed_at: None,
            busy: false,
            update_result: None,
            search: input(window, cx, "Search accounts", "", false),
            entry: input(window, cx, "Vault passphrase", "", true),
            confirmation: input(window, cx, "Repeat passphrase", "", true),
        };
        match vault.and_then(|vault| {
            let opened = vault.read(None)?;
            Ok((vault, opened))
        }) {
            Ok((vault, opened)) => {
                app.vault = Some(vault);
                match opened {
                    Opened::Ready(data, access) => {
                        app.appearance = data.preferences.appearance;
                        app.set_data(data);
                        app.windows_unlock = access.has_windows();
                        app.access = access;
                    }
                    Opened::Locked { windows } => app.windows_unlock = windows,
                }
            }
            Err(error) => {
                app.fatal = true;
                app.report(Err(error));
            }
        }
        #[cfg(windows)]
        if !app.fatal
            && let Ok((tray, actions)) = crate::tray::Tray::new(window)
        {
            app.tray = Some(tray);
            window.on_window_should_close(cx, |window, _| !crate::tray::set_visible(window, false));
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(action) = actions.recv().await {
                    if !this
                        .update_in(cx, |app, window, cx| {
                            app.handle_tray_action(action, window, cx)
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        if app
            .data
            .as_ref()
            .is_some_and(|data| data.preferences.always_on_top)
            && let Err(error) = set_always_on_top(window, true)
        {
            app.report(Err(error));
        }
        cx.observe_window_appearance(window, |_, _, cx| {
            cx.notify();
        })
        .detach();
        cx.observe_window_activation(window, |app, window, cx| {
            app.active_at = Instant::now();
            app.schedule_lock_if_hidden(window, cx);
            #[cfg(windows)]
            if window.is_window_active() {
                app.record_window_activity(cx);
            }
        })
        .detach();
        #[cfg(windows)]
        {
            let mut previous_height = window.window_bounds().get_bounds().size.height;
            cx.observe_window_bounds(window, move |app, window, cx| {
                let height = window.window_bounds().get_bounds().size.height;
                if (height - previous_height).as_f32().abs() >= 1. {
                    previous_height = height;
                    app.placement_changed_at = Some(Instant::now());
                }
                app.record_window_activity(cx);
            })
            .detach();
        }
        cx.observe_window_visibility(window, |app, visibility, window, cx| {
            app.update_window_work(visibility, window, cx);
        })
        .detach();
        app.update_window_work(window.visibility(), window, cx);
        app
    }

    #[cfg(windows)]
    fn handle_tray_action(
        &mut self,
        action: crate::tray::Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::tray::Action;
        let scanner = scanner::active(cx);
        match action {
            Action::Show | Action::Hide => {
                let visible = matches!(action, Action::Show);
                if let Some(scanner) = scanner {
                    let _ = scanner.update(cx, |scanner, window, _| {
                        scanner.set_visibility(window, visible);
                    });
                } else {
                    crate::tray::set_visible(window, visible);
                }
                true
            }
            Action::Quit => {
                self.save_window_placement(window);
                if let Some(scanner) = scanner {
                    let _ = scanner.update(cx, |_, window, _| window.remove_window());
                }
                cx.defer(|cx| cx.quit());
                false
            }
        }
    }

    fn update_window_work(
        &mut self,
        visibility: WindowVisibility,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !visibility.is_visible() {
            #[cfg(windows)]
            {
                self.save_window_placement(window);
                self.auto_hide.reset(Instant::now());
            }
            self.code_interactions.clear();
            self.schedule_hidden_lock(window, cx);
            return;
        }

        cx.notify();
        self.window_work = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                match this.update_in(cx, |app, window, cx| {
                    if !window.visibility().is_visible() {
                        return false;
                    }
                    app.refresh_window(window, cx);
                    true
                }) {
                    Ok(true) => {}
                    _ => break,
                }
            }
        }));
    }

    fn refresh_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        {
            self.advance_auto_hide(window, cx);
            if self
                .placement_changed_at
                .is_some_and(|time| time.elapsed() >= Duration::from_millis(500))
            {
                self.save_window_placement(window);
            }
        }
        if window.is_window_active() {
            self.active_at = Instant::now();
        } else {
            self.lock_if_inactive(window, cx);
        }

        if self.page == Page::Accounts && self.data.is_some() {
            let now = Instant::now();
            if self.revealed.is_some_and(|(_, expires)| now >= expires) {
                self.revealed = None;
            }
            self.code_interactions
                .retain(|_, interaction| interaction.is_live(now));
            cx.notify();
        }
    }

    fn auto_lock_enabled(&self) -> bool {
        self.access.locked_on_startup()
            && self
                .data
                .as_ref()
                .is_some_and(|data| data.preferences.auto_lock)
    }

    fn lock_if_inactive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auto_lock_enabled() && self.active_at.elapsed() >= AUTO_LOCK_DELAY {
            self.lock(window, cx);
        }
    }

    fn schedule_hidden_lock(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.window_work = None;
        if self.busy || !self.auto_lock_enabled() {
            return;
        }
        let remaining = AUTO_LOCK_DELAY.saturating_sub(self.active_at.elapsed());
        self.window_work = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(remaining).await;
            let _ = this.update_in(cx, |app, window, cx| {
                if !window.visibility().is_visible() {
                    app.lock_if_inactive(window, cx);
                }
            });
        }));
    }

    fn schedule_lock_if_hidden(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !window.visibility().is_visible() {
            self.schedule_hidden_lock(window, cx);
        }
    }

    fn report(&mut self, outcome: Result<&'static str>) {
        self.status = Some(match outcome {
            Ok(message) => (message.into(), false),
            Err(error) => (error.to_string().into(), true),
        });
    }

    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        crate::ui::dismiss_input_menu(window, cx);
        self.page = page;
        #[cfg(windows)]
        {
            self.reset_confirmation = false;
        }
        self.status = None;
        self.revealed = None;
        self.remove_confirmation = None;
        self.code_interactions.clear();
        self.export_id = None;
        self.editor = None;
        self.update_result = None;
        let hint = match page {
            Page::Manual => "otpauth://…",
            Page::Backup(BackupMode::TwoFas) => "2FAS backup password",
            Page::Backup(_) => "Backup passphrase",
            Page::Passphrase => "New vault passphrase",
            Page::Updates => "https://…/latest.json",
            #[cfg(windows)]
            Page::WindowsAccount => "Current vault passphrase",
            _ => "Vault passphrase",
        };
        let initial = if page == Page::Updates {
            self.data
                .as_ref()
                .and_then(|data| data.preferences.release_feed.as_deref())
                .unwrap_or_else(|| updates::default_feed())
        } else {
            ""
        };
        self.entry = input(window, cx, hint, initial, page != Page::Updates);
        self.confirmation = input(window, cx, "Repeat passphrase", "", true);
        cx.notify();
    }

    fn change(&mut self, change: impl FnOnce(&mut Data) -> Result<()>) -> Result<()> {
        let mut candidate = self.data.clone().context("The vault is locked.")?;
        change(&mut candidate)?;
        self.vault
            .as_ref()
            .context("The vault is unavailable.")?
            .write(&candidate, &self.access)?;
        self.set_data(candidate);
        Ok(())
    }

    fn set_data(&mut self, data: Data) {
        self.issuer_images = data
            .accounts
            .iter()
            .filter_map(|account| issuer_image(&account.icon).map(|image| (account.id, image)))
            .collect();
        self.data = Some(data);
    }

    fn appearance(&mut self, appearance: Appearance, _window: &mut Window, cx: &mut Context<Self>) {
        let result = self.change(|data| {
            data.preferences.appearance = appearance;
            Ok(())
        });
        if result.is_ok() {
            self.appearance = appearance;
        }
        self.report(result.map(|_| "Appearance saved."));
        cx.notify();
    }

    fn check_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.update_result = None;
        let entered = self.entry.read(cx).value();
        let result = updates::release_feed_url(&entered).and_then(|url| {
            let saved = self
                .data
                .as_ref()
                .and_then(|data| data.preferences.release_feed.as_deref());
            let requested = (url.as_str() != updates::default_feed()).then_some(url.as_str());
            if requested != saved {
                self.change(|data| {
                    data.preferences.release_feed = requested.map(str::to_owned);
                    Ok(())
                })?;
            }
            Ok(url)
        });
        let url = match result {
            Ok(url) => url,
            Err(error) => {
                self.report(Err(error));
                cx.notify();
                return;
            }
        };
        self.busy = true;
        self.report(Ok("Checking for updates…"));
        let entry = self.entry.entity_id();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { updates::check(&url) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.busy = false;
                if app.page == Page::Updates && app.entry.entity_id() == entry {
                    match result {
                        Ok(update) => {
                            app.report(Ok(match &update {
                                UpdateStatus::Current => "mOTP is up to date.",
                                UpdateStatus::NoPublishedRelease => {
                                    "There is no published mOTP release on GitHub yet."
                                }
                                UpdateStatus::Available { .. } => "An mOTP update is available.",
                            }));
                            app.update_result = Some(update);
                        }
                        Err(error) => app.report(Err(error)),
                    }
                }
                app.schedule_lock_if_hidden(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn clear_release_feed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.change(|data| {
            data.preferences.release_feed = None;
            Ok(())
        });
        if result.is_ok() {
            self.go(Page::Updates, window, cx);
        }
        self.report(result.map(|_| "Using the default release feed."));
        cx.notify();
    }

    fn edit(&mut self, id: Option<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        let editor = Editor::new(id.and_then(|id| self.account(id)), window, cx);
        self.go(Page::Manual, window, cx);
        self.editor = Some(editor);
    }

    fn adding_account(&self) -> bool {
        self.page == Page::Manual
            && self.data.is_some()
            && self
                .editor
                .as_ref()
                .is_some_and(|editor| editor.id.is_none())
    }

    fn toggle_manage_accounts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.manage_accounts = !self.manage_accounts;
        self.remove_confirmation = None;
        self.code_interactions.clear();
        if !self.manage_accounts {
            self.search
                .update(cx, |field, cx| field.set_value("", window, cx));
        }
        cx.notify();
    }

    fn review_qr(&mut self, account: Account, window: &mut Window, cx: &mut Context<Self>) {
        let editor = Editor::from_import(&account, window, cx);
        self.go(Page::Manual, window, cx);
        self.editor = Some(editor);
    }

    fn account(&self, id: Uuid) -> Option<&Account> {
        self.data
            .as_ref()?
            .accounts
            .iter()
            .find(|account| account.id == id)
    }

    fn save_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let outcome = self
            .build_account(cx)
            .and_then(|account| self.upsert(account));
        self.finish_setup(outcome, window, cx);
    }

    fn build_account(&self, cx: &App) -> Result<Account> {
        let editor = self
            .editor
            .as_ref()
            .context("Open the account editor first.")?;
        let amount = editor.amount.read(cx).value();
        let mode = if editor.hotp {
            Mode::Hotp {
                counter: amount.parse().context("Enter a nonnegative counter.")?,
            }
        } else {
            Mode::Totp {
                period: amount.parse().context("Enter a period in seconds.")?,
            }
        };
        let key = editor.secret.read(cx).value();
        let existing_key = if key.trim().is_empty() {
            editor
                .id
                .and_then(|id| self.account(id))
                .map(Account::secret_base32)
        } else {
            None
        };
        let mut account = Account::new(
            &editor.issuer.read(cx).value(),
            &editor.name.read(cx).value(),
            existing_key
                .as_ref()
                .or(editor
                    .imported_key
                    .as_ref()
                    .filter(|_| key.trim().is_empty()))
                .map_or(key.as_ref(), |key| key.as_str()),
            editor.algorithm,
            editor.digits,
            mode,
        )?;
        if let Some(id) = editor.id {
            account.id = id;
            if let Some(previous) = self.account(id)
                && previous.issuer == account.issuer
                && previous.name == account.name
            {
                account.display_name = previous.display_name.clone();
            }
        }
        account.icon = editor.icon.clone();
        Ok(account)
    }

    fn upsert(&mut self, account: Account) -> Result<()> {
        self.change(|data| {
            if let Some(old) = data.accounts.iter_mut().find(|old| old.id == account.id) {
                *old = account;
            } else {
                data.accounts.push(account);
            }
            Ok(())
        })
    }

    fn add_uri(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.entry.read(cx).value();
        let outcome = Account::from_uri(&value).and_then(|account| self.upsert(account));
        self.finish_setup(outcome, window, cx);
    }

    fn finish_setup(&mut self, outcome: Result<()>, window: &mut Window, cx: &mut Context<Self>) {
        if outcome.is_ok() {
            self.go(Page::Accounts, window, cx);
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.report(outcome.map(|_| "Account saved."));
        cx.notify();
    }

    fn remove(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let result = self.change(|data| {
            data.accounts.retain(|a| a.id != id);
            Ok(())
        });
        if result.is_ok() {
            self.go(Page::Accounts, window, cx);
        }
        self.report(result.map(|_| "Account removed."));
        cx.notify();
    }

    fn advance(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let result = self.change(|data| {
            let account = data
                .accounts
                .iter_mut()
                .find(|a| a.id == id)
                .context("Account unavailable.")?;
            let Mode::Hotp { counter } = &mut account.mode else {
                bail!("This account uses time-based codes.");
            };
            *counter = counter
                .checked_add(1)
                .context("This counter has reached its limit.")?;
            Ok(())
        });
        self.report(result.map(|_| "Counter advanced."));
        cx.notify();
    }

    fn reorder(&mut self, id: Uuid, change: isize, cx: &mut Context<Self>) {
        let result = self.change(|data| {
            let current = data
                .accounts
                .iter()
                .position(|a| a.id == id)
                .context("Account unavailable.")?;
            if let Some(next) = current
                .checked_add_signed(change)
                .filter(|&i| i < data.accounts.len())
            {
                data.accounts.swap(current, next);
            }
            Ok(())
        });
        self.report(result.map(|_| "Account order saved."));
        cx.notify();
    }

    fn activate_code(&mut self, id: Uuid, displayed_code: Option<&str>, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.account(id).is_none() {
            return;
        }
        if self.code_concealed(id, now) {
            self.revealed = Some((id, now + Duration::from_secs(10)));
            cx.notify();
        } else if let Some(code) = displayed_code {
            cx.write_to_clipboard(ClipboardItem::new_string(code.to_owned()));
            self.code_interactions.entry(id).or_default().copied(now);
            if self.status.as_ref().is_some_and(|(_, error)| !error) {
                self.status = None;
            }
            cx.notify();
            #[cfg(windows)]
            if self.auto_hide_enabled() {
                self.auto_hide.copied(now);
            }
        }
    }

    fn code_concealed(&self, id: Uuid, now: Instant) -> bool {
        self.data
            .as_ref()
            .is_some_and(|data| data.preferences.hide_codes)
            && !self
                .revealed
                .is_some_and(|(visible, expires)| visible == id && now < expires)
    }

    #[cfg(windows)]
    fn auto_hide_enabled(&self) -> bool {
        self.tray.is_some()
            && self
                .data
                .as_ref()
                .is_some_and(|data| data.preferences.auto_hide)
    }

    #[cfg(windows)]
    fn save_window_placement(&mut self, window: &Window) {
        if self.placement_changed_at.take().is_some()
            && let Some(vault) = &self.vault
            && let Err(error) = crate::placement::save_height(
                vault,
                window.window_bounds().get_bounds().size.height,
            )
        {
            eprintln!("Could not save the mOTP window height: {error}");
        }
    }

    #[cfg(windows)]
    fn toggle_auto_hide(&mut self, cx: &mut Context<Self>) {
        let result = self.change(|data| {
            data.preferences.auto_hide = !data.preferences.auto_hide;
            Ok(())
        });
        if result.is_ok() {
            self.auto_hide.reset(Instant::now());
        }
        self.report(result.map(|_| "Auto-hide setting saved."));
        cx.notify();
    }

    #[cfg(windows)]
    fn record_window_activity(&mut self, cx: &mut Context<Self>) {
        if self.auto_hide.activity(Instant::now()) {
            cx.notify();
        }
    }

    #[cfg(windows)]
    fn advance_auto_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use auto_hide::Tick;
        let now = Instant::now();
        if !self.auto_hide_enabled() || self.busy || !window.visibility().is_visible() {
            if self.auto_hide.reset(now) {
                cx.notify();
            }
            return;
        }
        match self.auto_hide.tick(now) {
            Tick::Unchanged => {}
            Tick::CountdownChanged => cx.notify(),
            Tick::Hide => {
                self.auto_hide.reset(now);
                if crate::tray::set_visible(window, false) {
                    self.lock(window, cx);
                }
                cx.notify();
            }
        }
    }

    fn toggle_always_on_top(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let result = set_always_on_top(window, enabled).and_then(|()| {
            let result = self.change(|data| {
                data.preferences.always_on_top = enabled;
                Ok(())
            });
            if result.is_err() {
                let _ = set_always_on_top(window, !enabled);
            }
            result
        });
        self.report(result.map(|_| "Window preference saved."));
        cx.notify();
    }

    fn lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.access.locked_on_startup() {
            self.windows_unlock = self.access.has_windows();
            self.access = Access::default();
            self.data = None;
            self.issuer_images.clear();
            self.manage_accounts = false;
            let _ = set_always_on_top(window, false);
            self.go(Page::Accounts, window, cx);
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let value = Zeroizing::new(self.entry.read(cx).value().to_string());
        let opened = self
            .vault
            .as_ref()
            .context("The vault is unavailable.")
            .and_then(|vault| vault.read(Some(&value)));
        let result = opened.and_then(|opened| self.accept_unlock(opened, window, cx));
        self.entry
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.report(result);
        cx.notify();
    }

    fn accept_unlock(
        &mut self,
        opened: Opened,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<&'static str> {
        let Opened::Ready(data, access) = opened else {
            bail!("The vault remains locked.");
        };
        if data.preferences.always_on_top {
            set_always_on_top(window, true)?;
        }
        self.appearance = data.preferences.appearance;
        self.set_data(data);
        self.windows_unlock = access.has_windows();
        self.access = access;
        self.active_at = Instant::now();
        self.go(Page::Accounts, window, cx);
        Ok("Vault unlocked.")
    }

    #[cfg(windows)]
    fn windows_auth(&mut self, action: WindowsAction, window: &mut Window, cx: &mut Context<Self>) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let change_setting = action == WindowsAction::Configure;
        if self.busy
            || (change_setting && !self.access.locked_on_startup())
            || (!change_setting && self.data.is_some())
            || (action == WindowsAction::Unlock && !self.windows_unlock)
            || (action == WindowsAction::Reset && !self.reset_confirmation)
        {
            return;
        }
        let request = match action {
            WindowsAction::Unlock => WindowsRequest::Unlock,
            WindowsAction::Reset => WindowsRequest::Reset,
            WindowsAction::Configure => {
                let passphrase = Zeroizing::new(self.entry.read(cx).value().to_string());
                if passphrase.is_empty() {
                    self.report(Err(anyhow!("Enter the current vault passphrase.")));
                    cx.notify();
                    return;
                }
                WindowsRequest::ChangeAccess {
                    enable: !self.access.has_windows(),
                    passphrase,
                }
            }
        };
        let Ok(RawWindowHandle::Win32(handle)) =
            HasWindowHandle::window_handle(window).map(|hwnd| hwnd.as_raw())
        else {
            self.report(Err(anyhow!("Could not find the mOTP window.")));
            cx.notify();
            return;
        };
        let owner = handle.hwnd.get();
        let message = match &request {
            WindowsRequest::Unlock => "Verify your Windows account to unlock mOTP.",
            WindowsRequest::ChangeAccess { enable: true, .. } => {
                "Verify your Windows account to enable account unlock for mOTP."
            }
            WindowsRequest::ChangeAccess { enable: false, .. } => {
                "Verify your Windows account to turn off account unlock for mOTP."
            }
            WindowsRequest::Reset => {
                "Verify your Windows account to permanently erase all accounts from the mOTP vault."
            }
        };
        self.busy = true;
        self.status = None;
        if change_setting {
            self.entry
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.spawn_in(window, async move |this, cx| {
            let credential = cx
                .background_executor()
                .spawn(async move { crate::windows_account::prompt(owner, message) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.finish_windows_auth(request, credential, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(windows)]
    fn finish_windows_auth(
        &mut self,
        request: WindowsRequest,
        credential: Result<Option<crate::windows_account::VerifiedPassword>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        self.reset_confirmation = false;
        let result = (|| {
            let Some(credential) = credential? else {
                return Ok(None);
            };
            let vault = self.vault.as_ref().context("The vault is unavailable.")?;
            let message = match request {
                WindowsRequest::ChangeAccess { enable, passphrase } => {
                    let data = self.data.as_ref().context("The vault is locked.")?;
                    self.access =
                        vault.set_windows_access(data, enable, &passphrase, &credential)?;
                    self.windows_unlock = self.access.has_windows();
                    self.go(Page::Settings, window, cx);
                    if enable {
                        "Windows account unlock enabled."
                    } else {
                        "Windows account unlock turned off."
                    }
                }
                WindowsRequest::Reset => {
                    let cleared = vault.reset(&credential)?;
                    self.accept_unlock(Opened::Ready(cleared, Access::default()), window, cx)?;
                    "Vault reset. All accounts and the passphrase were removed."
                }
                WindowsRequest::Unlock => {
                    let opened = vault.read_with_windows(&credential)?;
                    self.accept_unlock(opened, window, cx)?
                }
            };
            Ok(Some(message))
        })();
        match result {
            Ok(Some(message)) => self.report(Ok(message)),
            Ok(None) => {}
            Err(error) => self.report(Err(error)),
        }
        self.schedule_lock_if_hidden(window, cx);
        cx.notify();
    }

    fn change_passphrase(&mut self, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
        let result = (|| {
            let value = if remove {
                None
            } else {
                let value = Zeroizing::new(self.entry.read(cx).value().to_string());
                vault::validate_passphrase(&value)?;
                ensure!(
                    value.as_str() == self.confirmation.read(cx).value().as_ref(),
                    "The passphrases differ."
                );
                Some(value)
            };
            let data = self.data.as_ref().context("The vault is locked.")?;
            let access = value.map_or_else(Access::default, Access::passphrase);
            self.vault
                .as_ref()
                .context("The vault is unavailable.")?
                .write(data, &access)?;
            self.windows_unlock = false;
            self.access = access;
            self.go(Page::Settings, window, cx);
            Ok(if remove {
                "Vault passphrase removed."
            } else {
                "Vault passphrase saved."
            })
        })();
        self.report(result);
        cx.notify();
    }

    fn choose_file(&mut self, action: FileAction, window: &mut Window, cx: &mut Context<Self>) {
        let password = match action {
            FileAction::Qr
            | FileAction::AccountIcon(_)
            | FileAction::TwoFasBackup { encrypted: false } => Zeroizing::new(String::new()),
            _ => Zeroizing::new(self.entry.read(cx).value().to_string()),
        };
        if matches!(action, FileAction::Backup)
            && let Err(error) = vault::validate_passphrase(&password)
        {
            self.report(Err(error));
            cx.notify();
            return;
        }
        if matches!(action, FileAction::TwoFasBackup { encrypted: true })
            && password.trim().is_empty()
        {
            self.report(Err(anyhow!(
                "Enter a password for the encrypted 2FAS export."
            )));
            cx.notify();
            return;
        }
        self.busy = true;
        self.status = None;
        let directory = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let save = match action {
            FileAction::Backup => {
                Some(cx.prompt_for_new_path(&directory, Some("mOTP-backup.motp")))
            }
            FileAction::LegacyBackup => {
                Some(cx.prompt_for_new_path(&directory, Some("OTPKEY-backup.pem")))
            }
            FileAction::TwoFasBackup { .. } => {
                Some(cx.prompt_for_new_path(&directory, Some("mOTP-backup.2fas")))
            }
            _ => None,
        };
        let open = save.is_none().then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(
                    if matches!(action, FileAction::AccountIcon(_)) {
                        "Choose a PNG or JPEG icon"
                    } else {
                        "Choose file"
                    }
                    .into(),
                ),
            })
        });
        let data = save.is_some().then(|| self.data.clone()).flatten();
        cx.spawn_in(window, async move |this, cx| {
            let selected = async {
                if let Some(save) = save {
                    Ok::<_, anyhow::Error>(save.await??)
                } else if let Some(open) = open {
                    Ok(open.await??.and_then(|paths| paths.into_iter().next()))
                } else {
                    Ok(None)
                }
            }
            .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    let Some(path) = selected? else {
                        return Ok(FileResult::Cancelled);
                    };
                    match action {
                        FileAction::Qr => Ok(FileResult::Qr(account_from_image(&path)?)),
                        FileAction::AccountIcon(editor_id) => Ok(FileResult::AccountIcon(
                            editor_id,
                            IssuerImage::open(&path)?,
                        )),
                        FileAction::Restore => {
                            Ok(FileResult::Restore(vault::import_backup(&path, &password)?))
                        }
                        FileAction::Backup => {
                            vault::export_backup(
                                &path,
                                &data.context("The vault is locked.")?,
                                &password,
                            )?;
                            Ok(FileResult::Backup("Encrypted backup saved."))
                        }
                        FileAction::LegacyBackup => {
                            vault::export_legacy_backup(
                                &path,
                                &data.context("The vault is locked.")?,
                                &password,
                            )?;
                            Ok(FileResult::Backup("Encrypted backup saved."))
                        }
                        FileAction::TwoFasBackup { encrypted } => {
                            vault::export_twofas_backup(
                                &path,
                                &data.context("The vault is locked.")?,
                                encrypted.then_some(password.as_str()),
                            )?;
                            Ok(FileResult::Backup(if encrypted {
                                "Encrypted 2FAS backup saved."
                            } else {
                                "Unencrypted 2FAS backup saved."
                            }))
                        }
                    }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.busy = false;
                match result {
                    Ok(FileResult::Cancelled) => {}
                    Ok(FileResult::Qr(account)) => {
                        if app.adding_account() {
                            app.review_qr(account, window, cx);
                        }
                    }
                    Ok(FileResult::AccountIcon(editor_id, image)) => {
                        if let Some(editor) = app
                            .editor
                            .as_mut()
                            .filter(|editor| editor.issuer.entity_id() == editor_id)
                        {
                            editor.set_icon(IssuerIcon::Image(image));
                        }
                    }
                    Ok(FileResult::Restore(backup)) => {
                        let result = app.change(|data| {
                            backup.merge_into(data);
                            Ok(())
                        });
                        if result.is_ok() {
                            app.go(Page::Accounts, window, cx);
                        }
                        app.report(result.map(|_| "Backup restored. Existing accounts were kept."));
                    }
                    Ok(FileResult::Backup(message)) => {
                        app.go(Page::Settings, window, cx);
                        app.report(Ok(message));
                    }
                    Err(error) => app.report(Err(error)),
                }
                app.schedule_lock_if_hidden(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(windows)]
    fn scan_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.adding_account() {
            return;
        }
        let display = window.display(cx).map(|display| display.id());
        match scanner::open(
            window.window_handle(),
            cx.weak_entity(),
            self.appearance,
            display,
            cx,
        ) {
            Ok(scanner) => {
                self.busy = true;
                self.status = None;
                crate::tray::set_visible(window, false);
                cx.defer(move |cx| {
                    let _ = scanner.update(cx, |_, window, _| window.activate_window());
                });
            }
            Err(error) => self.report(Err(error)),
        }
        cx.notify();
    }
}

enum FileResult {
    Cancelled,
    Qr(Account),
    AccountIcon(EntityId, IssuerImage),
    Restore(vault::RestoredBackup),
    Backup(&'static str),
}

#[cfg(windows)]
fn set_always_on_top(window: &Window, enabled: bool) -> Result<()> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };
    let Ok(RawWindowHandle::Win32(handle)) =
        HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
    else {
        bail!("Could not find the mOTP window.");
    };
    // SAFETY: The borrowed GPUI window owns the Win32 handle during the call.
    let changed = unsafe {
        SetWindowPos(
            handle.hwnd.get() as _,
            if enabled {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            },
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
    };
    ensure!(changed != 0, "Windows could not change the window order.");
    Ok(())
}

#[cfg(not(windows))]
fn set_always_on_top(_: &Window, _: bool) -> Result<()> {
    bail!("Always on top requires Windows.")
}

fn account_from_image(path: &Path) -> Result<Account> {
    ensure!(
        path.metadata()?.len() <= 25 * 1024 * 1024,
        "The QR image exceeds 25 MB."
    );
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(6000);
    limits.max_image_height = Some(6000);
    limits.max_alloc = Some(100_000_000);
    reader.limits(limits);
    account_from_pixels(
        reader
            .decode()
            .context("Could not read the QR image.")?
            .into_luma8(),
    )
}

fn account_from_pixels(image: image::GrayImage) -> Result<Account> {
    let mut image = rqrr::PreparedImage::prepare(image);
    let mut accounts = image.detect_grids().into_iter().filter_map(|grid| {
        let (_, text) = grid.decode().ok()?;
        Account::from_uri(&Zeroizing::new(text)).ok()
    });
    let account = accounts
        .next()
        .ok_or_else(|| anyhow!("No OTP setup code was found in the image."))?;
    ensure!(
        accounts.next().is_none(),
        "Several OTP setup codes were found. Show one code and try again."
    );
    Ok(account)
}

fn qr_image(uri: &str) -> Result<image::GrayImage> {
    let qr =
        qrcode::QrCode::new(uri.as_bytes()).context("The setup link is too long for a QR code.")?;
    let width = qr.width();
    let module = (420 / (width + 8)).max(3);
    let extent = ((width + 8) * module) as u32;
    let colors = qr.to_colors();
    Ok(image::GrayImage::from_fn(extent, extent, |x, y| {
        let cell_x = (x as usize / module).checked_sub(4);
        let cell_y = (y as usize / module).checked_sub(4);
        let dark = matches!((cell_x, cell_y), (Some(x), Some(y)) if x < width && y < width
            && colors[y * width + x] == qrcode::Color::Dark);
        image::Luma([if dark { 0 } else { 255 }])
    }))
}

fn copy_qr(app: &mut Motp, id: Uuid, cx: &mut Context<Motp>) {
    let result = (|| {
        let uri = app
            .account(id)
            .context("The account is unavailable.")?
            .uri()?;
        let mut png = std::io::Cursor::new(Vec::new());
        qr_image(&uri)?.write_to(&mut png, image::ImageFormat::Png)?;
        let image = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png.into_inner());
        cx.write_to_clipboard(ClipboardItem::new_image(&image));
        Ok("Setup QR copied.")
    })();
    app.report(result);
    cx.notify();
}

#[cfg(test)]
mod tests {
    use super::{account_from_pixels, qr_image};
    use crate::otp::{Account, Algorithm, Mode};

    #[test]
    fn generated_account_qr_round_trips() {
        let account = Account::new(
            "Test + Team",
            "alice@example.test",
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
            Algorithm::Sha1,
            6,
            Mode::Hotp { counter: 7 },
        )
        .unwrap();
        let uri = account.uri().unwrap();
        let pixels = qr_image(&uri).unwrap();
        let parsed = account_from_pixels(pixels).unwrap();
        assert_eq!(parsed.issuer, account.issuer);
        assert_eq!(parsed.name, account.name);
        assert_eq!(parsed.code_at(0), account.code_at(0));
    }
}
