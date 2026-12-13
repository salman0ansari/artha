use super::*;
use crate::price_import::{Command, Prompt};

impl Desk {
    pub(super) fn price_dialog(&self, prompt: &Prompt, cx: &Context<Self>) -> Div {
        let modifier = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl"
        };
        let cancel = button(
            "price-cancel",
            "Cancel",
            Action::PricePath(Command::Cancel),
            Tone::Quiet,
            cx,
        );
        let mut card = col()
            .w(px(580.))
            .p_5()
            .gap_3()
            .shadow_lg()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(EDGE))
            .rounded(px(5.))
            .child(
                row()
                    .justify_between()
                    .child(label("Import daily prices", 18., INK).font_weight(FontWeight::SEMIBOLD))
                    .child(number("LOCAL  /  CSV", 11., COPPER)),
            );
        if self.loading {
            card = card.child(label("Validating and importing prices…", 14., MUTED));
        } else if let Some(name) = &prompt.filename {
            card = card
                .child(label(
                    "Review the filename. Artha hasn’t opened the file yet.",
                    13.,
                    MUTED,
                ))
                .child(
                    number(name, 15., INK)
                        .whitespace_normal()
                        .p_3()
                        .bg(rgb(BASE)),
                )
                .child(label(
                    "Import adds daily bars to this workspace. It won’t overwrite existing prices.",
                    13.,
                    MUTED,
                ))
                .child(
                    row()
                        .gap_2()
                        .child(button(
                            "price-confirm",
                            "Import prices",
                            Action::PricePath(Command::Confirm),
                            Tone::Primary,
                            cx,
                        ))
                        .child(number(format!("{modifier} + Enter"), 11., MUTED))
                        .child(div().flex_1())
                        .child(button(
                            "price-edit",
                            "Edit path",
                            Action::PricePath(Command::Edit),
                            Tone::Secondary,
                            cx,
                        ))
                        .child(cancel),
                )
                .child(label("Backspace   Edit path      Esc   Cancel", 11., QUIET));
        } else {
            let path = prompt.display_path();
            let (text, color) = if path.is_empty() {
                ("Absolute file path".into(), QUIET)
            } else {
                (format!("{path}▏"), INK)
            };
            let (hint, ink) = if let Some(error) = prompt.problem {
                (error.into(), DOWN)
            } else {
                (
                    format!(
                        "{modifier} + V   Paste      {modifier} + A   Select all      Enter   Review      Esc   Cancel"
                    ),
                    MUTED,
                )
            };
            card = card
                .child(label(
                    "File picker unavailable. Type or paste the absolute path to a local .csv file.",
                    13.,
                    MUTED,
                ))
                .child(
                    number(text, 14., color)
                        .whitespace_normal()
                        .p_3()
                        .bg(rgb(if prompt.replace && !path.is_empty() { GRID } else { BASE }))
                        .border_1()
                        .border_color(rgb(COPPER)),
                )
                .child(label(hint, 12., ink))
                .child(
                    row()
                        .gap_2()
                        .child(label("Reviewing the name doesn’t read the file.", 12., QUIET))
                        .child(div().flex_1())
                        .child(cancel)
                        .child(button(
                            "price-review",
                            "Review file",
                            Action::PricePath(Command::Review),
                            Tone::Primary,
                            cx,
                        )),
                );
        }
        col()
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui::rgba(0x030711b8))
            .items_center()
            .justify_center()
            .child(card)
    }
}
