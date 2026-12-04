use super::*;
use crate::theme::hard_shadow;
use gpui_kit::{assets::IconName, prelude::FluentBuilder};

const HOVER_TIME: Duration = Duration::from_millis(145);
const PRESS_TIME: Duration = Duration::from_millis(100);
const RECOIL_TIME: Duration = Duration::from_millis(175);
const FEEDBACK_TIME: Duration = Duration::from_millis(1_100);

static TABULAR_DIGITS: std::sync::LazyLock<FontFeatures> =
    std::sync::LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));

struct Transition {
    from: f32,
    active: bool,
    start: Instant,
}

impl Transition {
    fn value(&self, now: Instant, duration: Duration) -> f32 {
        let target = if self.active { 1. } else { 0. };
        let elapsed = progress(now - self.start, duration);
        self.from + (target - self.from) * (1. - (1. - elapsed).powi(3))
    }

    fn set(state: &mut Option<Self>, active: bool, now: Instant, duration: Duration) {
        if state.as_ref().is_some_and(|state| state.active == active) {
            return;
        }
        *state = Some(Self {
            from: state
                .as_ref()
                .map_or(0., |state| state.value(now, duration)),
            active,
            start: now,
        });
    }
}

#[derive(Default)]
pub(super) struct Interaction {
    hover: Option<Transition>,
    press: Option<Transition>,
    copied_at: Option<Instant>,
}

impl Interaction {
    pub(super) fn copied(&mut self, now: Instant) {
        self.copied_at = Some(now);
    }

    pub(super) fn is_live(&self, now: Instant) -> bool {
        let live = |transition: &Transition, duration| {
            transition.active || now - transition.start < duration
        };
        self.hover
            .as_ref()
            .is_some_and(|state| live(state, HOVER_TIME))
            || self
                .press
                .as_ref()
                .is_some_and(|state| live(state, PRESS_TIME))
            || self
                .copied_at
                .is_some_and(|start| now - start < FEEDBACK_TIME)
    }
}

fn progress(elapsed: Duration, total: Duration) -> f32 {
    (elapsed.as_secs_f32() / total.as_secs_f32()).min(1.)
}

impl Motp {
    fn release_code(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if let Some(state) = self.code_interactions.get_mut(&id) {
            Transition::set(&mut state.press, false, Instant::now(), PRESS_TIME);
            cx.notify();
        }
    }

    pub(super) fn code_button(
        &self,
        account: &Account,
        seconds: u64,
        palette: Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let now = Instant::now();
        let id = account.id;
        let concealed = self.code_concealed(id, now);
        let reduce_motion = cx.reduce_motion();
        let mut hover = 0.;
        let mut press: f32 = 0.;
        let mut recoil: f32 = 0.;
        let mut copied = false;
        if let Some(interaction) = self.code_interactions.get(&id) {
            let mut animating = false;
            if let Some(state) = &interaction.hover {
                hover = if reduce_motion {
                    if state.active { 1. } else { 0. }
                } else {
                    state.value(now, HOVER_TIME)
                };
                animating |= now - state.start < HOVER_TIME;
            }
            if let Some(state) = &interaction.press {
                press = if reduce_motion {
                    if state.active { 1. } else { 0. }
                } else {
                    state.value(now, PRESS_TIME)
                };
                animating |= now - state.start < PRESS_TIME;
            }
            if let Some(start) = interaction.copied_at {
                let elapsed = now - start;
                copied = !concealed && elapsed < FEEDBACK_TIME;
                recoil = (1. - progress(elapsed, RECOIL_TIME)).powi(2);
                animating |= elapsed < RECOIL_TIME;
            }
            if !reduce_motion && animating {
                window.request_animation_frame();
            }
        }
        let depth = press.max(recoil);
        let code = if concealed {
            "•".repeat(account.digits as usize)
        } else {
            account.code_at(seconds)
        };
        let clipboard_code = (!concealed).then(|| Zeroizing::new(code.clone()));
        let background = if copied {
            palette.mint
        } else {
            palette
                .surface
                .blend(palette.surface_alt.alpha(hover.max(press)))
        };
        let ink = if copied {
            palette.on_category
        } else {
            palette.ink
        };
        let offset = if reduce_motion {
            0.
        } else {
            3. * depth - 1.5 * hover
        };
        let label = if account.issuer.is_empty() {
            &account.name
        } else {
            &account.issuer
        };
        div()
            .id(format!("otp-code-{id}"))
            .role(Role::Button)
            .aria_label(if concealed {
                format!("Reveal code for {label}")
            } else {
                format!("Copy code {code} for {label}")
            })
            .tab_index(0)
            .cursor_pointer()
            .relative()
            .h(px(40.))
            .w(px(180.))
            .focus_visible(move |style| {
                style
                    .rounded(px(6.))
                    .shadow(hard_shadow(palette.accent, 3.))
            })
            .on_hover(cx.listener(move |app, hovered, _, cx| {
                let state = app.code_interactions.entry(id).or_default();
                Transition::set(&mut state.hover, *hovered, Instant::now(), HOVER_TIME);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, _, cx| {
                    let state = app.code_interactions.entry(id).or_default();
                    Transition::set(&mut state.press, true, Instant::now(), PRESS_TIME);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |app, _, _, cx| app.release_code(id, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |app, _, _, cx| app.release_code(id, cx)),
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                app.activate_code(id, clipboard_code.as_deref().map(String::as_str), cx)
            }))
            .child(
                div()
                    .id("keycap")
                    .absolute()
                    .inset_0()
                    .top(px(offset))
                    .bottom(px(-offset))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .border_2()
                    .border_color(if copied {
                        palette.ink
                    } else {
                        palette.ink.alpha(hover)
                    })
                    .bg(background)
                    .text_color(ink)
                    .when(hover > 0. || copied, |body| {
                        body.shadow(hard_shadow(
                            if copied {
                                palette.shadow
                            } else {
                                palette.yellow
                            },
                            if reduce_motion {
                                2.
                            } else {
                                (3. * (hover - depth)).max(0.)
                            },
                        ))
                    })
                    .child(
                        div()
                            .font_features(TABULAR_DIGITS.clone())
                            .text_size(px(26.))
                            .line_height(px(30.))
                            .font_weight(FontWeight::BLACK)
                            .child(code),
                    )
                    .when(hover > 0. || copied, |body| {
                        let icon = if copied {
                            IconName::Check
                        } else if concealed {
                            IconName::Eye
                        } else {
                            IconName::Copy
                        };
                        body.child(
                            svg()
                                .path(icon.path())
                                .absolute()
                                .right(px(9.))
                                .size(px(14.))
                                .opacity(if copied { 1. } else { hover })
                                .text_color(ink),
                        )
                    }),
            )
    }
}

pub(super) fn countdown(remaining: u64, period: u32, palette: Palette) -> Stateful<Div> {
    use std::f32::consts::TAU;

    let progress = remaining as f32 / period as f32;
    div()
        .id("countdown")
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .size(px(44.))
        .flex_shrink_0()
        .rounded_full()
        .border_2()
        .border_color(palette.border)
        .bg(palette.field)
        .aria_label(format!("{remaining} seconds remaining"))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let center = bounds.center();
                    let radius = px(16.5);
                    let radii = point(radius, radius);
                    let top = center - point(px(0.), radius);
                    let bottom = center + point(px(0.), radius);
                    let mut path = PathBuilder::stroke(px(3.));
                    path.move_to(top);
                    if progress >= 1. {
                        path.arc_to(radii, px(0.), false, true, bottom);
                        path.arc_to(radii, px(0.), false, true, top);
                    } else {
                        let (sin, cos) = (TAU * progress).sin_cos();
                        path.arc_to(
                            radii,
                            px(0.),
                            progress > 0.5,
                            true,
                            center + point(radius * sin, -radius * cos),
                        );
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, palette.accent);
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .font_features(TABULAR_DIGITS.clone())
                .text_size(px(13.))
                .font_weight(FontWeight::BOLD)
                .child(remaining.to_string()),
        )
}
