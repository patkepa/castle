//! Structured inspector drafts live with the board and use its leave guards.
use super::super::{TextInput, TextInputKind};
use super::*;
use crate::ui::actions::SaveNote;
use gpui::{Entity, Focusable};

type Apply = Box<dyn Fn(&mut Value, &[String]) -> Result<()>>;
pub(in crate::ui::canvas) struct Form {
    node: String,
    title: &'static str,
    fields: Vec<(&'static str, Entity<TextInput>)>,
    apply: Apply,
    error: Option<String>,
}

impl CastleApp {
    pub(super) fn widget_form(
        &mut self,
        title: &'static str,
        fields: impl IntoIterator<Item = (&'static str, String)>,
        apply: Apply,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(live) = &active.live else { return };
        if active.form.is_some() {
            return;
        }
        let mut form = Form {
            node: live.id.clone(),
            title,
            fields: vec![],
            apply,
            error: None,
        };
        for (name, value) in fields {
            let input = cx.new(|cx| {
                let mut input =
                    TextInput::new(cx, TextInputKind::FormField(name), name).fill_width();
                input.set_text_at_end(value, cx);
                input
            });
            form.fields.push((name, input));
        }
        if let Some((_, input)) = form.fields.first() {
            input.focus_handle(cx).focus(window, cx);
        }
        active.form = Some(form);
        cx.notify();
    }

    pub(in crate::ui::canvas) fn submit_widget_form(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(mut form) = self.canvas.active.as_mut().and_then(|a| a.form.take()) else {
            return false;
        };
        let values = form
            .fields
            .iter()
            .map(|(_, i)| i.read(cx).text().trim().to_owned())
            .collect::<Vec<_>>();
        let result = self.edit_widget(&form.node, |data| (form.apply)(data, &values), cx);
        cx.notify();
        if let Err(error) = result {
            form.error = Some(error.to_string());
            if let Some(active) = &mut self.canvas.active {
                active.form = Some(form);
            }
            return false;
        }
        true
    }

    fn finish_widget_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submit_widget_form(cx)
            && let Some(live) = self.canvas.active.as_ref().and_then(|a| a.live.as_ref())
        {
            live.focus.focus(window, cx);
        }
    }

    pub(in crate::ui::canvas) fn render_widget_form(
        &self,
        form: &Form,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .p_3()
            .gap_2()
            .bg(rgb(NAV))
            .on_action(cx.listener(|this, _: &SaveNote, w, cx| this.finish_widget_form(w, cx)))
            .child(form.title)
            .children(form.fields.iter().map(|(name, input)| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_xs().text_color(rgb(MUTED)).child(*name))
                    .child(input.clone())
            }))
            .when_some(form.error.clone(), |form, error| {
                form.child(div().text_sm().text_color(rgb(DANGER)).child(error))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(action("cancel-widget-form", "Cancel").on_click(cx.listener(
                        |this, _, w, cx| {
                            this.cancel_widget_action(w, cx);
                        },
                    )))
                    .child(
                        action("apply-widget-form", "Apply")
                            .primary()
                            .on_click(cx.listener(|this, _, w, cx| this.finish_widget_form(w, cx))),
                    ),
            )
    }
}
