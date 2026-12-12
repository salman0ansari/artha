use super::*;

impl Desk {
    pub(in crate::ui) fn launch_field(&self, width: f32, cx: &Context<Self>) -> impl IntoElement {
        let modifier = if cfg!(target_os = "macos") {
            "⌘ K"
        } else {
            "Ctrl K"
        };
        row()
            .id("launcher-field")
            .flex_1()
            .min_w_0()
            .max_w(px(440.))
            .h(px(29.))
            .gap_2()
            .px_2()
            .bg(rgb(BASE))
            .border_1()
            .border_color(rgb(EDGE))
            .hover(|s| s.border_color(rgb(BLUE)))
            .cursor_pointer()
            .on_click(cx.listener(|d, _, _, cx| d.open_launcher(false, cx)))
            .child(number("›", 18., COPPER))
            .when(width > 1100., |s| {
                s.child(label("Find symbol or command", 12., MUTED).truncate())
            })
            .child(spacer())
            .child(number(modifier, 11., QUIET).flex_none())
    }

    pub(in crate::ui) fn launcher(&self, menu: &Palette, cx: &Context<Self>) -> Div {
        let prompt = if menu.compare {
            "Choose comparison symbol"
        } else {
            "Find a symbol or command"
        };
        let field = row()
            .h(px(55.))
            .px_4()
            .gap_3()
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(number(if menu.compare { "VS" } else { "›" }, 17., COPPER))
            .child(number(&menu.text, 17., INK).truncate())
            .child(div().h(px(19.)).w(px(1.)).bg(rgb(COPPER)))
            .when(menu.text.is_empty(), |s| s.child(label(prompt, 15., QUIET)))
            .child(spacer())
            .child(number("ESC", 11., MUTED));
        let choices = menu.picks.iter().enumerate().map(|(index, pick)| {
            let (kind, name, hint) = match pick {
                Pick::Symbol(key) => ("SYMBOL", key.as_str(), "Open desk"),
                Pick::Compare(key) => ("COMPARE", key.as_str(), "Set peer"),
                Pick::Command(title, keys, _) => ("COMMAND", *title, *keys),
            };
            let active = menu.at == index;
            row()
                .id(("launch-choice", index))
                .h(px(40.))
                .gap_3()
                .px_4()
                .border_l_2()
                .border_color(rgb(if active { COPPER } else { PANEL }))
                .when(active, |s| s.bg(rgb(FOCUS)))
                .hover(|s| s.bg(rgb(HOVER)))
                .cursor_pointer()
                .on_click(cx.listener(move |d, _, _, cx| d.choose_result(index, cx)))
                .child(number(kind, 11., if active { COPPER } else { QUIET }).w(px(70.)))
                .child(label(name, 14., INK).flex_1().truncate())
                .child(number(hint, 12., if active { BLUE } else { QUIET }))
        });
        let can_compare = self.explorer.panel.is_none()
            && self.pane.is_none()
            && !self.presets.open
            && !self.data.bars.is_empty();
        let panel = col()
            .id("launcher-panel")
            .w(px(574.))
            .bg(rgb(PANEL))
            .shadow_lg()
            .border_1()
            .border_color(rgb(EDGE))
            .on_mouse_down_out(cx.listener(|d, _, _, cx| {
                d.controls.palette = None;
                cx.notify()
            }))
            .child(field)
            .children(choices)
            .when(menu.picks.is_empty(), |s| {
                s.child(label("No matching local instruments or actions", 13., MUTED).p_4())
            })
            .child(
                row()
                    .h(px(34.))
                    .px_4()
                    .gap_3()
                    .bg(rgb(STRIP))
                    .child(caption("↑ ↓   Select"))
                    .child(caption("Enter   Open"))
                    .when(can_compare, |s| {
                        s.child(caption("Tab   Switch symbol / peer"))
                    })
                    .child(spacer())
                    .child(caption("Esc   Close")),
            );
        col()
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui::rgba(0x030711b8))
            .pt(px(86.))
            .items_center()
            .child(panel)
    }
}
