//! Help > About: which build this is.

use super::*;
use crate::actions::About;
use crate::channel::{self, Channel};

#[derive(Default)]
pub(crate) struct AboutDialog {
    /// The version has gone to the clipboard from here.
    copied: bool,
}

impl Workspace {
    pub(crate) fn show_about(&mut self, _: &About, _: &mut Window, cx: &mut Context<Self>) {
        self.about = Some(AboutDialog::default());
        cx.notify();
    }

    pub(crate) fn close_about(&mut self, cx: &mut Context<Self>) -> bool {
        if self.about.take().is_none() {
            return false;
        }
        self.refocus_front();
        cx.notify();
        true
    }

    /// The dialog's button `choice`, counted from the right; the copy beside
    /// the version, above them, is the last.
    pub(crate) fn answer_about(
        &mut self,
        choice: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match choice {
            0 => _ = self.close_about(cx),
            _ => self.copy_version(cx),
        }
    }

    /// The name with the version, as a bug report wants them.
    fn copy_version(&mut self, cx: &mut Context<Self>) {
        let name = Channel::current().display_name();
        cx.write_to_clipboard(ClipboardItem::new_string(format!(
            "{name} {}",
            channel::VERSION
        )));
        if let Some(about) = &mut self.about {
            about.copied = true;
        }
        cx.notify();
    }

    pub(crate) fn render_about(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let about = self.about.as_ref()?;
        let t = popup_theme(cx);
        let name = Channel::current().display_name();
        let small = px(layout::chrome(layout::TEXT_SM));
        let answered = |choice: usize| {
            cx.listener(move |workspace: &mut Self, _: &ClickEvent, window, cx| {
                workspace.answer_about(choice, window, cx);
            })
        };
        let close = self.choice(
            "about",
            0,
            button("about-close", "Close", Tone::Primary, Control::Standard, t)
                .on_click(answered(0)),
            t,
        );
        let card = dialog(t)
            .child(
                div()
                    .pt(px(layout::SPACE_SM))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(layout::SPACE_XS))
                    .text_size(small)
                    .child(
                        gpui::img(crate::icons::BRAND)
                            .size(px(layout::WELCOME_MARK_SIZE))
                            .mb(px(layout::SPACE_SM)),
                    )
                    .child(
                        div()
                            .text_size(px(layout::chrome(layout::WELCOME_TITLE_SIZE)))
                            .line_height(px(layout::chrome(layout::WELCOME_TITLE_LINE)))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(layout::SPACE_XS))
                            .child(
                                div()
                                    .text_color(t.text_muted)
                                    .child(format!("Version {}", channel::VERSION)),
                            )
                            .child(
                                self.choice(
                                    "about",
                                    1,
                                    icon_button(
                                        "about-copy-version",
                                        if about.copied {
                                            icon::CHECK
                                        } else {
                                            icon::COPY
                                        },
                                        Tone::Quiet,
                                        Control::Inline,
                                        t,
                                    )
                                    .tooltip(if about.copied {
                                        "Copied"
                                    } else {
                                        "Copy version"
                                    })
                                    .on_click(answered(1)),
                                    t,
                                ),
                            ),
                    ),
            )
            .child(div().flex().justify_end().child(close));
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .child(card)
                .into_any_element(),
        )
    }
}
