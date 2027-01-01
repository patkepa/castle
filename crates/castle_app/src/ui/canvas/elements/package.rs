//! First declarative package adapter. Only bundled, validated manifests
//! enter the registry. A document can supply state, never a manifest.
use super::*;
use anyhow::ensure;
use gpui_kit::component::Disableable;
use serde::Deserialize;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

pub(super) static TALLY: LazyLock<Package> = LazyLock::new(|| {
    Package::load(include_str!("field-tally.json")).expect("bundled tally manifest")
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Package {
    api: u32,
    id: String,
    version: u32,
    title: String,
    field: String,
    initial: i64,
    minimum: i64,
    maximum: i64,
    buttons: Vec<Step>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    label: String,
    delta: i64,
}

impl Package {
    fn load(source: &str) -> Result<Self> {
        ensure!(source.len() <= 4096, "Manifest too large");
        let p: Self = serde_json::from_str(source)?;
        ensure!(
            p.api == 1
                && p.version > 0
                && !p.id.starts_with("castle.")
                && p.id.contains('.')
                && p.id.len() <= 128,
            "Unsupported package"
        );
        ensure!(
            !p.field.is_empty()
                && p.field.len() <= 64
                && !p.title.is_empty()
                && p.title.len() <= 64
                && (p.minimum..=p.maximum).contains(&p.initial),
            "Invalid field"
        );
        ensure!(
            (1..=4).contains(&p.buttons.len())
                && p.buttons
                    .iter()
                    .all(|b| !b.label.is_empty() && b.label.len() <= 24 && b.delta != 0),
            "Invalid controls"
        );
        Ok(p)
    }
    fn value(&self, data: &Value) -> Result<i64> {
        data[&self.field]
            .as_i64()
            .filter(|v| (self.minimum..=self.maximum).contains(v))
            .context("Value outside the allowed range")
    }
    fn apply(&self, data: &mut Value, index: usize) -> Result<()> {
        let button = self.buttons.get(index).context("Unknown action")?;
        let next = self
            .value(data)?
            .checked_add(button.delta)
            .context("Number too large")?;
        ensure!(
            (self.minimum..=self.maximum).contains(&next),
            "Value outside the allowed range"
        );
        data[&self.field] = next.into();
        Ok(())
    }
}

impl Widget for Package {
    fn id(&'static self) -> &'static str {
        &self.id
    }
    fn version(&self) -> u32 {
        self.version
    }
    fn spec(&'static self) -> InsertSpec {
        InsertSpec::widget(self.id(), &self.title, "tick-circle", (300, 190))
    }
    fn initial(&self) -> Value {
        serde_json::json!({(self.field.as_str()):self.initial})
    }
    fn validate(&self, data: &Value) -> Result<()> {
        ensure!(
            serde_json::to_vec(data)?.len() <= 4096,
            "Package data too large"
        );
        self.value(data).map(|_| ())
    }
    fn preview(&self, data: &Value, zoom: f32) -> Div {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(TEXT))
            .text_size(px(44. * zoom))
            .line_height(px(52. * zoom))
            .child(super::super::CanvasText::new(
                data[&self.field].to_string(),
                zoom.into(),
            ))
    }
    fn mount(
        &'static self,
        _: &str,
        _: &Value,
        _: &CastleApp,
        _: &mut Context<CastleApp>,
    ) -> Box<dyn Instance> {
        Box::new(Controls {
            package: self,
            last: Default::default(),
        })
    }
}
struct Controls {
    package: &'static Package,
    last: Rc<Cell<Option<Instant>>>,
}
impl Instance for Controls {
    fn render(&self, node: &CanvasNode, cx: &mut Context<CastleApp>) -> Div {
        let package = self.package;
        let data = node.element().unwrap().unwrap().data;
        let value = package.value(data).unwrap();
        div()
            .flex()
            .flex_col()
            .size_full()
            .items_center()
            .pb_2()
            .child(package.preview(data, 1.))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .children(package.buttons.iter().enumerate().map(|(index, button)| {
                        let id = node.id.clone();
                        let last = self.last.clone();
                        let enabled = value
                            .checked_add(button.delta)
                            .is_some_and(|n| (package.minimum..=package.maximum).contains(&n));
                        action(("widget-button", index), button.label.clone())
                            .when(enabled, |b| {
                                b.on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if last
                                        .get()
                                        .is_some_and(|at| at.elapsed() < Duration::from_millis(40))
                                    {
                                        return;
                                    }
                                    last.set(Some(Instant::now()));
                                    if let Err(error) =
                                        this.edit_widget(&id, |data| package.apply(data, index), cx)
                                    {
                                        this.canvas.error = Some(error.to_string());
                                        cx.notify();
                                    }
                                }))
                            })
                            .disabled(!enabled)
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_has_no_code_or_project_access_and_changes_only_its_integer() {
        let src = include_str!("field-tally.json");
        assert!(Package::load(&src.replacen('{', r#"{"script":"test","#, 1)).is_err());
        assert!(Package::load(&src.replace("atlas.", "castle.")).is_err());
        let mut data = serde_json::json!({"count":0,"other":"preserved"});
        assert!(TALLY.apply(&mut data, 0).is_err());
        TALLY.apply(&mut data, 1).unwrap();
        assert_eq!(data, serde_json::json!({"count":1,"other":"preserved"}));
        assert!(TALLY.apply(&mut data, 10).is_err());
    }
}
