//! Native Light & Dark toast notification banner.

use crate::bridge::ToastKind;
use gpui::{
    AnimationExt, AnyElement, ClickEvent, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::time::Duration;
use zydra_theme::{
    ZydraFonts, ZydraPalette, desktop_panel_animation, status_dot_animated,
};

/// Default auto-dismiss window for transient toast banners.
pub const TOAST_AUTO_DISMISS_DURATION: Duration = Duration::from_secs(4);

/// Ephemeral toast notification owned by `ZydraShellView` or `PopOutPlayerWindow`.
#[derive(Debug, Clone)]
pub struct ToastMessage {
    pub id: u64,
    pub kind: ToastKind,
    pub title: String,
    pub detail: Option<String>,
}

/// Render a crisp bottom-right toast banner above the 26px status bar (Light & Dark aware).
pub fn render_toast_banner<F>(toast: &ToastMessage, p: &ZydraPalette, on_dismiss: F) -> AnyElement
where
    F: Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
{
    let (dot_color, pulsing) = match toast.kind {
        ToastKind::Success => (p.sprout, false),
        ToastKind::Info => (p.coral, false),
        ToastKind::Error => (p.ember, true),
    };

    let mut content = div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .flex_1()
        .overflow_hidden()
        .child(
            div()
                .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                .text_size(px(12.0))
                .line_height(px(16.0))
                .text_color(p.text_primary)
                .overflow_hidden().whitespace_nowrap()
                .child(toast.title.clone()),
        );

    if let Some(detail) = &toast.detail {
        content = content.child(
            div()
                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                .text_size(px(10.5))
                .line_height(px(14.0))
                .text_color(p.text_secondary)
                .overflow_hidden().whitespace_nowrap()
                .child(detail.clone()),
        );
    }

    let toast_id = toast.id;
    let hover_fg = p.text_primary;
    let hover_bg = p.surface_hover;

    div()
        .absolute()
        .right(px(16.0))
        .bottom(px(36.0))
        .max_w(px(380.0))
        .child(
            div()
                .id(SharedString::from(format!("toast-banner-{toast_id}")))
                .rounded(px(10.0))
                .bg(p.modal_bg)
                .border_1()
                .border_color(p.border_strong)
                .px(px(12.0))
                .py(px(9.0))
                .flex()
                .flex_row()
                .items_start()
                .gap(px(9.0))
                .child(
                    div().pt(px(3.5)).child(status_dot_animated(
                        SharedString::from(format!("toast-dot-{toast_id}")),
                        dot_color,
                        pulsing,
                    )),
                )
                .child(content)
                .child(
                    div()
                        .id(SharedString::from(format!("toast-dismiss-{toast_id}")))
                        .rounded(px(5.0))
                        .px(px(5.0))
                        .py(px(1.0))
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(px(11.0))
                        .text_color(p.text_muted)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(hover_fg).bg(hover_bg))
                        .on_click(on_dismiss)
                        .child("×"),
                )
                .with_animation(
                    SharedString::from(format!("toast-enter-{toast_id}")),
                    desktop_panel_animation(),
                    |el, d| el.opacity(0.25 + 0.75 * d).mt(px((1.0 - d) * 6.0)),
                ),
        )
        .into_any_element()
}
