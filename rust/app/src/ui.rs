use crate::theme::{Palette, hard_shadow};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    assets::IconName,
    base::input::{self, Input, InputAccessibility, InputEditorStyle, InputState},
    *,
};
use std::rc::Rc;

pub fn label(text: impl Into<SharedString>) -> Div {
    div().child(text.into())
}

type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type MenuAction = fn() -> Box<dyn Action>;

pub fn normal(palette: Palette, id: impl Into<ElementId>, text: impl Into<SharedString>) -> Button {
    Button::new(palette, id, text)
}

pub fn primary(
    palette: Palette,
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
) -> Button {
    normal(palette, id, text).primary()
}

pub fn choice(palette: Palette, id: &'static str, text: &'static str, selected: bool) -> Button {
    normal(palette, id, text).selected(selected)
}

pub fn appearance_tile(
    palette: Palette,
    id: &'static str,
    text: &'static str,
    mode: crate::vault::Appearance,
    selected: bool,
) -> Stateful<Div> {
    use crate::vault::Appearance;
    let light = Palette::new(false);
    let dark = Palette::new(true);
    let (first, second) = match mode {
        Appearance::System => (light.paper, dark.paper),
        Appearance::Light => (light.paper, light.surface_alt),
        Appearance::Dark => (dark.paper, dark.surface_alt),
    };
    div()
        .id(id)
        .role(Role::RadioButton)
        .aria_label(text)
        .aria_toggled(if selected {
            Toggled::True
        } else {
            Toggled::False
        })
        .tab_index(0)
        .cursor_pointer()
        .flex()
        .flex_col()
        .items_start()
        .gap_2()
        .w(px(112.))
        .p_2()
        .rounded(px(10.))
        .border_2()
        .border_color(if selected {
            palette.accent
        } else {
            palette.ink
        })
        .bg(palette.surface)
        .shadow(hard_shadow(
            if selected {
                palette.accent
            } else {
                palette.shadow
            },
            4.,
        ))
        .hover(move |style| style.shadow(hard_shadow(palette.shadow, 6.)))
        .focus_visible(move |style| style.shadow(hard_shadow(palette.accent, 6.)))
        .child(
            div()
                .flex()
                .h(px(27.))
                .w_full()
                .overflow_hidden()
                .rounded(px(3.))
                .border_2()
                .border_color(palette.ink)
                .child(div().flex_1().bg(first))
                .child(div().flex_1().bg(second)),
        )
        .child(label(text).font_weight(FontWeight::BOLD))
}

#[derive(Clone, Copy)]
enum Variant {
    Normal,
    Primary,
    Selected,
    Danger,
    Switch(bool),
}

#[derive(IntoElement)]
pub struct Button {
    palette: Palette,
    id: ElementId,
    text: SharedString,
    variant: Variant,
    compact: bool,
    wide: bool,
    icon: Option<IconName>,
    detail: Option<&'static str>,
    disabled: bool,
    action: Option<Click>,
}

impl Button {
    pub fn new(palette: Palette, id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self {
            palette,
            id: id.into(),
            text: text.into(),
            variant: Variant::Normal,
            compact: false,
            wide: false,
            icon: None,
            detail: None,
            disabled: false,
            action: None,
        }
    }

    pub fn primary(mut self) -> Self {
        self.variant = Variant::Primary;
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        if selected {
            self.variant = Variant::Selected;
        }
        self
    }
    pub fn switch(mut self, checked: bool) -> Self {
        self.variant = Variant::Switch(checked);
        self
    }
    pub fn danger(mut self) -> Self {
        self.variant = Variant::Danger;
        self
    }
    pub fn small(mut self) -> Self {
        self.compact = true;
        self
    }
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn detail(mut self, detail: &'static str) -> Self {
        self.detail = Some(detail);
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_click(
        mut self,
        action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some(Rc::new(action));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let palette = self.palette;
        let element = div()
            .id(self.id)
            .flex()
            .items_center()
            .flex_shrink_0()
            .font_weight(FontWeight::BOLD)
            .text_size(px(13.))
            .when(self.wide, |element| element.w_full())
            .aria_label(if self.disabled {
                format!("{} (unavailable)", self.text).into()
            } else {
                self.text.clone()
            })
            .when(self.disabled, |element| element.opacity(0.4))
            .when(!self.disabled, |element| {
                element
                    .tab_index(0)
                    .cursor_pointer()
                    .focus_visible(move |style| style.shadow(hard_shadow(palette.accent, 3.)))
                    .when_some(self.action, |element, action| {
                        element.on_click(move |event, window, cx| action(event, window, cx))
                    })
            });

        match self.variant {
            Variant::Switch(checked) => element
                .role(Role::Switch)
                .aria_toggled(if checked {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .gap_3()
                .min_h(px(38.))
                .px_1()
                .rounded(px(6.))
                .when(self.wide, |element| element.justify_between())
                .when(!self.disabled, |element| {
                    element
                        .hover(move |style| style.bg(palette.hover))
                        .active(move |style| style.bg(palette.pressed))
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(self.text)
                        .when_some(self.detail, |label, detail| {
                            label.child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(palette.muted)
                                    .child(detail),
                            )
                        }),
                )
                .child(
                    div()
                        .relative()
                        .w(px(44.))
                        .h(px(24.))
                        .flex_shrink_0()
                        .rounded(px(6.))
                        .border_2()
                        .border_color(palette.ink)
                        .bg(if checked {
                            palette.yellow
                        } else {
                            palette.field
                        })
                        .child(
                            div()
                                .absolute()
                                .top(px(2.))
                                .left(px(if checked { 22. } else { 2. }))
                                .size(px(16.))
                                .rounded(px(3.))
                                .border_2()
                                .border_color(palette.ink)
                                .bg(palette.surface),
                        ),
                ),
            variant => {
                let (background, ink, border, shadow, hover) = match variant {
                    Variant::Primary => (
                        palette.ink,
                        palette.paper,
                        palette.ink,
                        Some(palette.yellow),
                        palette.ink,
                    ),
                    Variant::Selected => (
                        palette.mint,
                        palette.on_category,
                        palette.ink,
                        Some(palette.shadow),
                        palette.mint,
                    ),
                    Variant::Danger => (
                        palette.surface,
                        palette.danger,
                        palette.danger,
                        None,
                        palette.danger_soft,
                    ),
                    _ => (
                        palette.surface,
                        palette.ink,
                        palette.ink,
                        Some(palette.shadow),
                        palette.surface_alt,
                    ),
                };
                let height = if self.compact { 28. } else { 36. };
                let hint = self.text.clone();
                element
                    .role(Role::Button)
                    .when(matches!(variant, Variant::Selected), |element| {
                        element.aria_toggled(Toggled::True)
                    })
                    .justify_center()
                    .h(px(height))
                    .when(self.icon.is_some(), |element| element.w(px(height)))
                    .when(self.icon.is_none(), |element| {
                        element.px(px(if self.compact { 9. } else { 14. }))
                    })
                    .rounded(px(6.))
                    .border_2()
                    .border_color(border)
                    .bg(background)
                    .text_color(ink)
                    .whitespace_nowrap()
                    .when_some(shadow.filter(|_| !self.disabled), |element, color| {
                        element.shadow(hard_shadow(color, 2.))
                    })
                    .when(!self.disabled, |element| {
                        element
                            .hover(move |style| {
                                style.bg(hover).shadow(
                                    shadow.map_or_else(Vec::new, |color| hard_shadow(color, 3.)),
                                )
                            })
                            .active(move |style| style.bg(hover).shadow(Vec::new()))
                    })
                    .when(self.icon.is_some() && !self.disabled, |element| {
                        element.tooltip(move |_, cx| {
                            cx.new(|_| ActionHint(palette, hint.clone())).into()
                        })
                    })
                    .child(match self.icon {
                        Some(icon) => svg()
                            .path(icon.path())
                            .size(px(if self.compact { 15. } else { 19. }))
                            .text_color(ink)
                            .into_any_element(),
                        None => self.text.into_any_element(),
                    })
            }
        }
    }
}

struct ActionHint(Palette, SharedString);

impl Render for ActionHint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Self(palette, hint) = self;
        div()
            .font_family(crate::theme::FONT_FAMILY)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(12.))
            .text_color(palette.ink)
            .bg(palette.surface)
            .border_2()
            .border_color(palette.ink)
            .rounded(px(6.))
            .shadow(hard_shadow(palette.shadow, 2.))
            .px_2()
            .py_1()
            .child(hint.clone())
    }
}

#[derive(IntoElement)]
pub struct TextField {
    id: &'static str,
    state: Entity<InputState>,
    palette: Palette,
    clearable: bool,
}

impl TextField {
    pub fn new(id: &'static str, state: &Entity<InputState>, palette: Palette) -> Self {
        Self {
            id,
            state: state.clone(),
            palette,
            clearable: false,
        }
    }

    pub fn clearable(mut self) -> Self {
        self.clearable = true;
        self
    }
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = self.palette;
        let mut selection: Hsla = palette.accent.into();
        selection.a = 0.28;
        self.state.update(cx, |state, _| {
            state.set_editor_style(InputEditorStyle {
                foreground: palette.ink.into(),
                muted_foreground: palette.muted.into(),
                background: palette.field.into(),
                border: palette.ink.into(),
                selection,
                caret: palette.ink.into(),
                ..Default::default()
            });
            state.set_accessibility(
                InputAccessibility::new(Some(Role::TextInput)).with_label(Some(self.id.into())),
            );
        });
        let focus = self.state.read(cx).focus_handle(cx);
        let focused = focus.is_focused(window);
        let can_clear = self.clearable && !self.state.read(cx).value().is_empty();
        let state = self.state.clone();
        div()
            .id((ElementId::from("jelly-field"), self.id))
            .flex()
            .w_full()
            .items_center()
            .gap_2()
            .h(px(40.))
            .px_3()
            .rounded(px(6.))
            .bg(palette.field)
            .text_color(palette.ink)
            .border_2()
            .border_color(palette.ink)
            .when(focused, |field| {
                field.shadow(hard_shadow(palette.accent, 3.))
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus.focus(window, cx)
            })
            .child(div().flex_1().min_w_0().child(Input::new(&self.state)))
            .when(can_clear, |field| {
                field.child(
                    div()
                        .id("clear-field")
                        .role(Role::Button)
                        .aria_label("Clear search")
                        .tab_index(0)
                        .cursor_pointer()
                        .rounded(px(3.))
                        .size(px(24.))
                        .flex()
                        .justify_center()
                        .items_center()
                        .hover(move |style| style.bg(palette.hover))
                        .focus_visible(move |style| style.shadow(hard_shadow(palette.accent, 2.)))
                        .on_click(move |_, window, cx| {
                            state.update(cx, |state, cx| state.set_value("", window, cx))
                        })
                        .child("×"),
                )
            })
    }
}

#[derive(Clone)]
struct InputMenu {
    window: WindowId,
    point: Point<Pixels>,
    field: WeakEntity<InputState>,
    editable: bool,
    copyable: bool,
}

#[derive(Default)]
struct OpenInputMenu(Option<InputMenu>);
impl Global for OpenInputMenu {}

pub fn wire_input_menu(field: &Entity<InputState>, cx: &mut App) {
    let weak = field.downgrade();
    field.update(cx, |state, _| {
        state.on_context_menu(Rc::new(move |_, capabilities, point, window, cx| {
            let window_id = window.window_handle().window_id();
            cx.set_global(OpenInputMenu(Some(InputMenu {
                window: window_id,
                point,
                field: weak.clone(),
                editable: !capabilities.is_readonly() && !capabilities.is_disabled(),
                copyable: capabilities.is_copyable(),
            })));
            window.refresh();
        }))
    });
}

pub fn dismiss_input_menu(window: &mut Window, cx: &mut App) -> bool {
    if cx
        .try_global::<OpenInputMenu>()
        .and_then(|menu| menu.0.as_ref())
        .is_some_and(|menu| menu.window == window.window_handle().window_id())
    {
        cx.set_global(OpenInputMenu::default());
        window.refresh();
        true
    } else {
        false
    }
}

pub fn input_menu(window: &Window, cx: &App, palette: Palette) -> Option<Div> {
    let menu = cx.try_global::<OpenInputMenu>()?.0.clone()?;
    if menu.window != window.window_handle().window_id() {
        return None;
    }
    let viewport = window.viewport_size();
    let at = point(
        menu.point
            .x
            .clamp(px(0.), (viewport.width - px(174.)).max(px(0.))),
        menu.point
            .y
            .clamp(px(0.), (viewport.height - px(160.)).max(px(0.))),
    );
    let cut = menu.editable && menu.copyable;
    let items: [(&str, &str, bool, MenuAction); 4] = [
        ("field-cut", "Cut", cut, || Box::new(input::Cut)),
        ("field-copy", "Copy", menu.copyable, || {
            Box::new(input::Copy)
        }),
        ("field-paste", "Paste", menu.editable, || {
            Box::new(input::Paste)
        }),
        ("field-select-all", "Select all", true, || {
            Box::new(input::SelectAll)
        }),
    ];
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                div()
                    .id("jelly-menu-scrim")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        dismiss_input_menu(window, cx);
                    })
                    .on_mouse_down(MouseButton::Right, |_, window, cx| {
                        dismiss_input_menu(window, cx);
                    }),
            )
            .child(
                div()
                    .id("jelly-edit-menu")
                    .occlude()
                    .absolute()
                    .left(at.x)
                    .top(at.y)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w(px(164.))
                    .p_2()
                    .rounded(px(6.))
                    .border_2()
                    .border_color(palette.ink)
                    .bg(palette.surface)
                    .shadow(hard_shadow(palette.shadow, 4.))
                    .children(items.into_iter().map(|(id, caption, enabled, action)| {
                        let field = menu.field.clone();
                        normal(palette, id, caption)
                            .small()
                            .disabled(!enabled)
                            .on_click(move |_, window, cx| {
                                dismiss_input_menu(window, cx);
                                if let Some(field) = field.upgrade() {
                                    field.read(cx).focus_handle(cx).focus(window, cx);
                                    window.dispatch_action(action(), cx);
                                }
                            })
                    })),
            ),
    )
}
