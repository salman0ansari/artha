use super::*;
use crate::lab::{HistoryStatus, Library};

pub(super) const PAGE: usize = 6;

pub(super) fn path_panel(
    path: &str,
    selected: bool,
    loading: bool,
    error: Option<&str>,
    cx: &Context<Desk>,
) -> Div {
    let title = strip("Strategy Lab")
        .child(rule())
        .child(label("Preview a local JSON bundle", 12., COPPER))
        .child(spacer())
        .child(control(
            "cancel-json",
            "Cancel",
            LabCommand::CancelPath,
            false,
            cx,
        ));
    let line = row()
        .h(px(34.))
        .gap_2()
        .px_2()
        .bg(rgb(BASE))
        .border_1()
        .border_color(rgb(COPPER))
        .child(
            number(
                if path.is_empty() {
                    "Paste an absolute path to a .json file"
                } else {
                    path
                },
                13.,
                if path.is_empty() { QUIET } else { INK },
            )
            .truncate()
            .when(selected && !path.is_empty(), |s| s.bg(rgb(TINT))),
        )
        .child(div().h(px(15.)).w(px(1.)).bg(rgb(COPPER)));
    let controls = row()
        .gap_2()
        .child(button(
            "browse-recipes",
            "Choose file…",
            Action::Lab(LabCommand::Browse),
            Tone::Secondary,
            cx,
        ))
        .child(spacer())
        .child(caption("Read only  /  64 KiB maximum"))
        .child(button(
            "read-recipes",
            if loading {
                "Reading…"
            } else {
                "Preview JSON   ↵"
            },
            Action::Lab(LabCommand::PreviewPath),
            if loading || path.is_empty() {
                Tone::Disabled
            } else {
                Tone::Primary
            },
            cx,
        ));
    let help = "Choose one file, paste its full path or drop it here. Only version 1 recipe bundles are accepted. A recipe names a built-in strategy and its settings. No executable code, prices or orders are imported.";
    let content = col().w_full().max_w(px(780.)).p_4().gap_3()
        .child(label("Strategy bundle", 16., INK).font_weight(FontWeight::SEMIBOLD))
        .child(paragraph(help, MUTED))
        .child(line)
        .child(controls)
        .when_some(error, |s, error| s.child(paragraph(error, DOWN)))
        .child(paragraph("Preview does not run a test. The simulator reads history only when you explicitly start a test.", QUIET));
    col().flex_1().min_h_0().child(title).child(content)
}

fn safe_label(text: &str) -> String {
    // Keep untrusted display labels separate from canonical algorithm IDs.
    text.chars().filter(|c| !matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')).collect()
}

fn fact(name: &str, value: impl Into<String>, ink: u32) -> Div {
    row()
        .h(px(29.))
        .gap_2()
        .px_3()
        .border_b_1()
        .border_color(rgb(GRID))
        .child(caption(name).w(px(117.)).flex_none())
        .child(number(value, 12., ink).truncate())
}

fn id_column(id: &str, compact: bool, active: bool) -> Div {
    let length = if compact { 14 } else { 23 };
    let id = if id.len() > length {
        format!("{}…", &id[..length - 1])
    } else {
        id.to_owned()
    };
    number(id, 12., if active { COPPER } else { MUTED })
        .w(px(if compact { 114. } else { 180. }))
        .truncate()
}

fn trials(lab: &Lab, library: &Library, compact: bool, cx: &Context<Desk>) -> Div {
    let mut rows = col()
        .flex_none()
        .child(
            strip("Tested in this window")
                .child(spacer())
                .child(caption(&library.observed)),
        )
        .child(
            row()
                .flex_none()
                .px_3()
                .gap_2()
                .h(px(26.))
                .bg(rgb(PANEL))
                .child(caption("RECIPE ID").w(px(if compact { 114. } else { 180. })))
                .child(col_head("RETURN"))
                .child(col_head("HOLD"))
                .child(col_head("EXCESS"))
                .child(col_head("MAX DD"))
                .when(!compact, |s| {
                    s.child(col_head("EXPOSURE")).child(col_head("FEES INR"))
                })
                .child(col_head("FILLS")),
        );
    for (&at, result) in &library.trials {
        let active = at == lab.selected;
        rows = rows.child(
            row()
                .id(("trial", at))
                .flex_none()
                .px_3()
                .gap_2()
                .h(px(29.))
                .border_b_1()
                .border_color(rgb(GRID))
                .cursor_pointer()
                .when(active, |s| s.bg(rgb(FOCUS)))
                .hover(|s| s.bg(rgb(HOVER)))
                .on_click(
                    cx.listener(move |d, _, _, cx| d.lab_command(LabCommand::Strategy(at), cx)),
                )
                .child(id_column(
                    &library.bundle.strategies[at].id,
                    compact,
                    active,
                ))
                .child(cell(percent(Some(result.net)), movement(Some(result.net))))
                .child(cell(percent(Some(result.benchmark)), BLUE))
                .child(cell(
                    format!("{:+.2} pp", result.excess),
                    movement(Some(result.excess)),
                ))
                .child(cell(decline(result.drawdown), DOWN))
                .when(!compact, |s| {
                    s.child(cell(format!("{:.1}%", result.exposure), MUTED))
                        .child(cell(&result.fees, MUTED))
                })
                .child(cell(result.fills.to_string(), INK)),
        );
    }
    rows
}

fn definitions(lab: &Lab, library: &Library, compact: bool, cx: &Context<Desk>) -> Div {
    let entries = &library.bundle.strategies;
    let start = lab.selected / PAGE * PAGE;
    let end = (start + PAGE).min(entries.len());
    let mut group = col()
        .flex_none()
        .child(
            strip("Bundle contents")
                .child(caption(format!("{}–{end} of {}", start + 1, entries.len())))
                .child(spacer())
                .child(caption("Costs per fill  /  100 bp = 1%")),
        )
        .child(
            row()
                .flex_none()
                .px_3()
                .gap_2()
                .bg(rgb(PANEL))
                .h(px(26.))
                .child(caption("RECIPE ID").w(px(if compact { 114. } else { 180. })))
                .child(caption("STRATEGY").w(px(112.)))
                .when(!compact, |s| s.child(col_head("MIN BARS")))
                .child(col_head("CASH INR"))
                .child(col_head("ALLOC BP"))
                .child(col_head("FEE BP"))
                .child(col_head("SLIP BP")),
        );
    for (offset, recipe) in entries[start..end].iter().enumerate() {
        let at = start + offset;
        let active = at == lab.selected;
        group = group.child(
            row()
                .id(("recipe-line", at))
                .px_3()
                .gap_2()
                .h(px(31.))
                .flex_none()
                .cursor_pointer()
                .border_b_1()
                .border_color(rgb(GRID))
                .when(active, |s| s.bg(rgb(FOCUS)))
                .hover(|s| s.bg(rgb(HOVER)))
                .on_click(
                    cx.listener(move |d, _, _, cx| d.lab_command(LabCommand::Strategy(at), cx)),
                )
                .child(id_column(&recipe.id, compact, active))
                .child(
                    label(title(recipe.strategy), 12., INK)
                        .w(px(112.))
                        .truncate(),
                )
                .when(!compact, |s| {
                    s.child(cell(
                        recipe
                            .strategy
                            .minimum_bars()
                            .map_or_else(|_| "—".into(), |n| n.to_string()),
                        MUTED,
                    ))
                })
                .child(cell(format_inr(recipe.config.initial_cash_paise), INK))
                .child(cell(recipe.config.allocation_bps.to_string(), MUTED))
                .child(cell(recipe.config.fee_bps.to_string(), MUTED))
                .child(cell(recipe.config.slippage_bps.to_string(), MUTED)),
        );
    }
    group
}

fn history(lab: &Lab, cx: &Context<Desk>) -> Div {
    let mut content = col().flex_1().min_w_0();
    if let Some(check) = lab.recipe_history() {
        let color = match check.status {
            HistoryStatus::Enough => UP,
            HistoryStatus::ResearchOnly => DOWN,
            HistoryStatus::Partial | HistoryStatus::Short => COPPER,
        };
        content = content
            .child(paragraph(&check.headline, color).font_weight(FontWeight::SEMIBOLD))
            .child(paragraph(&check.detail, MUTED));
    } else {
        content = content.child(paragraph(
            "Check whether these dates include enough daily bars. No simulation runs.",
            MUTED,
        ));
    }
    row()
        .px_3()
        .py_2()
        .gap_3()
        .flex_none()
        .bg(rgb(PANEL))
        .border_b_1()
        .border_color(rgb(EDGE))
        .child(content)
        .child(button(
            "recipe-history",
            "Check history   H",
            Action::Lab(LabCommand::CheckHistory),
            Tone::Secondary,
            cx,
        ))
}

pub(super) fn preview(
    lab: &Lab,
    library: &Library,
    width: f32,
    error: Option<&str>,
    cx: &Context<Desk>,
) -> Div {
    let bundle = &library.bundle;
    let entry = &bundle.strategies[lab.selected];
    let parameters = lab.form.fields[7..]
        .iter()
        .filter_map(|input| {
            input
                .key
                .as_ref()
                .map(|key| format!("{key} = {}", input.value))
        })
        .collect::<Vec<_>>();
    let top = strip("Recipe preview")
        .child(rule())
        .child(label(
            if library.trials.contains_key(&lab.selected) {
                "Tested"
            } else {
                "Not run"
            },
            12.,
            COPPER,
        ))
        .child(spacer())
        .child(caption(format!(
            "JSON v{}   /   {} recipes",
            bundle.version,
            bundle.strategies.len()
        )))
        .child(rule())
        .child(control(
            "copy-recipe",
            "Use editable copy",
            LabCommand::Builtins(true),
            false,
            cx,
        ));
    let name = col()
        .flex_none()
        .px_3()
        .py_3()
        .gap_1()
        .child(caption(safe_label(&bundle.name)))
        .child(
            label(safe_label(&entry.label), 17., INK)
                .font_weight(FontWeight::SEMIBOLD)
                .truncate(),
        );
    let details = col()
        .flex_none()
        .child(fact("Bundle ID", &bundle.id, MUTED))
        .child(fact("Recipe ID", &entry.id, COPPER))
        .child(fact("Built-in algorithm", entry.strategy.name(), BLUE))
        .child(fact(
            "Parameters",
            if parameters.is_empty() {
                "None".into()
            } else {
                parameters.join("   /   ")
            },
            INK,
        ))
        .child(fact(
            "Market input",
            format!(
                "{}   /   {} → {}",
                if lab.form.fields[0].value.is_empty() {
                    "Set a ticker"
                } else {
                    &lab.form.fields[0].value
                },
                if lab.form.fields[1].value.is_empty() {
                    "First available"
                } else {
                    &lab.form.fields[1].value
                },
                if lab.form.fields[2].value.is_empty() {
                    "Last available"
                } else {
                    &lab.form.fields[2].value
                }
            ),
            MUTED,
        ));
    let test_help = "Test recipe or Ctrl/Cmd+Enter runs only the selected recipe. Changing the ticker or dates clears this comparison.";
    let limits = "Daily closes signal the next observed open. Each benchmark uses its recipe's sizing and costs. No script runs, no external data is fetched and no order is placed.";
    let notes = col()
        .flex_none()
        .p_3()
        .gap_2()
        .child(paragraph(test_help, INK))
        .child(paragraph(limits, MUTED));
    let content = col()
        .id(("recipe-details", lab.selected))
        .size_full()
        .overflow_y_scroll()
        .child(top)
        .child(name)
        .when_some(error, |s, issue| {
            s.child(paragraph(issue, DOWN).px_3().py_2().flex_none())
        })
        .child(details)
        .child(history(lab, cx))
        .when(!library.trials.is_empty(), |s| {
            s.child(trials(lab, library, width < 820., cx))
        })
        .child(definitions(lab, library, width < 820., cx))
        .child(notes);
    col().flex_1().min_h_0().min_w_0().child(content)
}
