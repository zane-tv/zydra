//! Native macOS `+ New Instance` modal with ARM64 Android 14 presets (Light & Dark aware).

use gpui::{
    AnimationExt, AnyElement, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::collections::HashSet;
use zydra_device::DevicePreset;
use zydra_theme::{
    Locale, ZydraFonts, ZydraPalette, blinking_caret, command_palette_animation,
    desktop_coral_badge, desktop_outlined_button, desktop_primary_button, desktop_section_label,
    desktop_segmented_item,
};
use zydra_types::DeviceIdentity;

/// Reactive form state for creating a new virtual Android 14 instance with a chosen preset.
#[derive(Debug, Clone)]
pub struct CreateInstanceModalState {
    pub name: String,
    pub name_touched: bool,
    pub preset: DevicePreset,
    pub auto_start: bool,
    pub headless: bool,
    pub existing_names_lower: HashSet<String>,
}

impl CreateInstanceModalState {
    pub fn new(existing_names: impl IntoIterator<Item = String>) -> Self {
        let existing_names_lower: HashSet<String> = existing_names
            .into_iter()
            .map(|n| n.to_ascii_lowercase())
            .collect();
        let preset = DevicePreset::Pixel8;
        let name = suggest_unique_name(preset.display_name(), &existing_names_lower);
        Self {
            name,
            name_touched: false,
            preset,
            auto_start: true,
            headless: false,
            existing_names_lower,
        }
    }

    pub fn select_preset(&mut self, preset: DevicePreset) {
        self.preset = preset;
        if !self.name_touched {
            self.name = suggest_unique_name(preset.display_name(), &self.existing_names_lower);
        }
    }

    pub fn build_payload(&self) -> (String, DeviceIdentity, bool, bool) {
        let trimmed = self.name.trim();
        let final_name = if trimmed.is_empty() {
            suggest_unique_name(self.preset.display_name(), &self.existing_names_lower)
        } else {
            trimmed.to_string()
        };
        (
            final_name,
            self.preset.build_identity(),
            self.auto_start,
            self.headless,
        )
    }

    pub fn handle_key_input(&mut self, event: &KeyDownEvent) -> ModalKeyOutcome {
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => ModalKeyOutcome::Cancel,
            "enter" | "return" => ModalKeyOutcome::Submit,
            "backspace" => {
                if event.keystroke.modifiers.platform {
                    self.name.clear();
                } else {
                    self.name.pop();
                }
                self.name_touched = true;
                ModalKeyOutcome::Updated
            }
            _ => {
                if !event.keystroke.modifiers.control && !event.keystroke.modifiers.platform {
                    if let Some(ch) = &event.keystroke.key_char {
                        if !ch.chars().all(|c| c.is_control()) && self.name.len() < 80 {
                            self.name.push_str(ch);
                            self.name_touched = true;
                            return ModalKeyOutcome::Updated;
                        }
                    }
                }
                ModalKeyOutcome::None
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalKeyOutcome {
    None,
    Updated,
    Submit,
    Cancel,
}

fn suggest_unique_name(base: &str, existing_lower: &HashSet<String>) -> String {
    if !existing_lower.contains(&base.to_ascii_lowercase()) {
        return base.to_string();
    }
    for n in 2..10_000 {
        let candidate = format!("{base} {n}");
        if !existing_lower.contains(&candidate.to_ascii_lowercase()) {
            return candidate;
        }
    }
    format!("{base} Copy")
}

/// Callback bundle connecting the modal renderer back into `ZydraShellView`.
pub struct CreateModalCallbacks<FSel, FAuto, FHead, FKey, FCancel, FSubmit> {
    pub on_select_preset: FSel,
    pub on_toggle_auto_start: FAuto,
    pub on_toggle_headless: FHead,
    pub on_key_down: FKey,
    pub on_cancel: FCancel,
    pub on_submit: FSubmit,
}

/// Render the centered macOS native dialog for `+ New Instance` creation (Light, Dark & 6-lang aware).
pub fn render_create_instance_modal<FSel, FAuto, FHead, FKey, FCancel, FSubmit>(
    modal: &CreateInstanceModalState,
    input_focus: &FocusHandle,
    window: &Window,
    locale: Locale,
    p: &ZydraPalette,
    cb: CreateModalCallbacks<FSel, FAuto, FHead, FKey, FCancel, FSubmit>,
) -> AnyElement
where
    FSel: Fn(DevicePreset, &mut Window, &mut gpui::App) + Clone + 'static,
    FAuto: Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    FHead: Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    FKey: Fn(&KeyDownEvent, &mut Window, &mut gpui::App) + 'static,
    FCancel: Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + Clone + 'static,
    FSubmit: Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
{
    let t = locale.strings();
    let focused = input_focus.is_focused(window);
    let preview_id = modal.preset.build_identity();
    let name_display = if modal.name.is_empty() {
        t.create_name_placeholder.to_string()
    } else {
        modal.name.clone()
    };
    let name_color = if modal.name.is_empty() {
        p.text_muted
    } else {
        p.text_primary
    };
    let submit_label = if modal.auto_start {
        if modal.headless {
            t.create_submit_headless
        } else {
            t.create_submit_boot
        }
    } else {
        t.create_submit_only
    };
    let cancel_backdrop = cb.on_cancel.clone();

    div()
        .id("create-instance-backdrop")
        .absolute()
        .inset_0()
        .bg(p.overlay_scrim)
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .on_click(move |ev, win, cx| cancel_backdrop(ev, win, cx))
        .child(
            div()
                .id("create-instance-dialog")
                .w(px(520.0))
                .rounded(px(12.0))
                .bg(p.modal_bg)
                .border_1()
                .border_color(p.border_strong)
                .overflow_hidden()
                .flex()
                .flex_col()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    // Header bar
                    div()
                        .px(px(20.0))
                        .py(px(16.0))
                        .bg(p.sidebar_bg)
                        .border_b_1()
                        .border_color(p.border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                        .text_size(px(15.0))
                                        .text_color(p.text_primary)
                                        .child(t.create_title),
                                )
                                .child(
                                    div()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(11.0))
                                        .text_color(p.text_muted)
                                        .child(t.create_subtitle),
                                ),
                        )
                        .child(desktop_coral_badge("API 34", p)),
                )
                .child(
                    // Form body
                    div()
                        .p(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(16.0))
                        .child(
                            // Name input
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(desktop_section_label(t.create_name_label, p))
                                .child(
                                    div()
                                        .id("create-instance-name-input")
                                        .track_focus(input_focus)
                                        .w_full()
                                        .h(px(34.0))
                                        .px(px(10.0))
                                        .rounded(px(7.0))
                                        .bg(p.input_bg)
                                        .border_1()
                                        .border_color(if focused { p.coral } else { p.border })
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(2.0))
                                        .overflow_hidden()
                                        .cursor_text()
                                        .on_key_down(cb.on_key_down)
                                        .child(
                                            div()
                                                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                                                .text_size(px(13.0))
                                                .text_color(name_color)
                                                .overflow_hidden().whitespace_nowrap()
                                                .child(name_display),
                                        )
                                        .children(focused.then(|| {
                                            blinking_caret("create-name-caret", px(14.0), p)
                                        })),
                                ),
                        )
                        .child(
                            // Hardware presets
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(desktop_section_label(t.create_preset_label, p))
                                        .child(
                                            div()
                                                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                                .text_size(px(11.0))
                                                .text_color(p.text_secondary)
                                                .child(format!(
                                                    "{}×{} · {}dpi · {}",
                                                    preview_id.screen_width,
                                                    preview_id.screen_height,
                                                    preview_id.density_dpi,
                                                    preview_id.manufacturer
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .p(px(3.0))
                                        .rounded(px(8.0))
                                        .bg(p.surface_bg)
                                        .border_1()
                                        .border_color(p.border)
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .gap(px(4.0))
                                        .children(DevicePreset::ALL.iter().copied().map(
                                            |preset| {
                                                let active = modal.preset == preset;
                                                let on_sel = cb.on_select_preset.clone();
                                                desktop_segmented_item(
                                                    SharedString::from(format!(
                                                        "create-preset-{preset:?}"
                                                    )),
                                                    preset.display_name(),
                                                    active,
                                                    p,
                                                )
                                                .on_click(move |_, win, cx| {
                                                    on_sel(preset, win, cx);
                                                })
                                            },
                                        )),
                                ),
                        )
                        .child(
                            // Launch toggles
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(10.0))
                                .child(modal_toggle_tile(
                                    "create-toggle-autostart",
                                    t.create_boot_immediately,
                                    modal.auto_start,
                                    p,
                                    cb.on_toggle_auto_start,
                                ))
                                .child(modal_toggle_tile(
                                    "create-toggle-headless",
                                    t.create_headless_mode,
                                    modal.headless,
                                    p,
                                    cb.on_toggle_headless,
                                )),
                        ),
                )
                .child(
                    // Footer bar
                    div()
                        .px(px(20.0))
                        .py(px(12.0))
                        .bg(p.sidebar_bg)
                        .border_t_1()
                        .border_color(p.border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap(px(8.0))
                        .child(
                            desktop_outlined_button("create-cancel", t.btn_cancel, p)
                                .on_click(cb.on_cancel),
                        )
                        .child(
                            desktop_primary_button("create-submit", submit_label, p)
                                .on_click(cb.on_submit),
                        ),
                )
                .with_animation(
                    "create-instance-modal-enter",
                    command_palette_animation(),
                    |el, d| el.opacity(0.3 + 0.7 * d).mt(px((1.0 - d) * 8.0)),
                ),
        )
        .into_any_element()
}

fn modal_toggle_tile(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    p: &ZydraPalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_1()
        .bg(p.surface_bg)
        .rounded(px(8.0))
        .border_1()
        .border_color(if enabled { p.coral_border } else { p.border })
        .px(px(11.0))
        .py(px(8.0))
        .cursor_pointer()
        .on_click(on_click)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                .text_size(px(12.0))
                .text_color(p.text_primary)
                .child(label),
        )
        .child(
            div()
                .rounded(px(9999.0))
                .px(px(7.0))
                .py(px(1.5))
                .bg(if enabled { p.coral_soft } else { p.badge_bg })
                .text_color(if enabled { p.coral } else { p.text_muted })
                .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                .text_size(px(10.0))
                .child(if enabled { "ON" } else { "OFF" }),
        )
}
