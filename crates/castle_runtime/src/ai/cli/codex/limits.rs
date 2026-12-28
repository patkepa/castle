use super::super::{AccountUsage, ResetCredits, UsageLimit, UsageWindow};
use super::{Connection, Pending};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Limits {
    last_read: Option<Instant>,
    groups: Vec<(String, UsageLimit)>,
    resets: Option<ResetCredits>,
}

fn reset_credits(summary: &Value) -> Option<ResetCredits> {
    let available = usize::try_from(summary["availableCount"].as_u64()?).ok()?;
    let expirations = summary["credits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|credit| credit["status"] == "available")
        .filter_map(|credit| match credit.get("expiresAt")? {
            Value::Null => Some(None),
            time => time.as_i64().map(Some),
        })
        .take(available)
        .collect();
    Some(ResetCredits {
        available,
        expirations,
    })
}

impl<P> Connection<P> {
    pub(crate) fn read_limits(&mut self, force: bool) {
        // Hover can refresh usage from other clients without reloading models.
        if !force
            && self
                .limits
                .last_read
                .is_some_and(|at| at.elapsed() < Duration::from_secs(60))
        {
            return;
        }
        if self
            .pending
            .values()
            .any(|(_, op)| matches!(op, Pending::Limits))
        {
            return;
        }
        self.limits.last_read = Some(Instant::now());
        self.request(Pending::Limits, "account/rateLimits/read", json!({}));
    }

    pub(super) fn replace_limits(&mut self, result: &Value) -> AccountUsage {
        self.limits.groups.clear();
        // Credits belong to the account. Rolling window updates omit them.
        self.limits.resets = reset_credits(&result["rateLimitResetCredits"]);
        // The legacy snapshot is also present in the map on newer CLIs.
        self.limits.merge("codex", &result["rateLimits"]);
        if let Some(groups) = result["rateLimitsByLimitId"].as_object() {
            for (id, group) in groups {
                self.limits.merge(id, group);
            }
        }
        self.usage()
    }

    pub(super) fn update_limits(&mut self, group: &Value) -> AccountUsage {
        // Rolling updates can include just one window of one limit.
        self.limits.merge("codex", group);
        self.usage()
    }

    fn usage(&self) -> AccountUsage {
        let groups = self
            .limits
            .groups
            .iter()
            .filter(|(_, group)| group.primary.is_some() || group.secondary.is_some())
            .map(|(_, group)| group.clone())
            .collect();
        AccountUsage {
            groups,
            resets: self.limits.resets.clone(),
        }
    }
}

impl Limits {
    fn merge(&mut self, fallback: &str, data: &Value) {
        if !data.is_object() {
            return;
        }
        let id = data["limitId"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback);
        let group = match self.groups.iter_mut().find(|(key, _)| key == id) {
            Some((_, group)) => group,
            None => {
                let name = if id == "codex" {
                    "Codex".into()
                } else {
                    id.replace('_', " ")
                };
                self.groups.push((
                    id.into(),
                    UsageLimit {
                        name,
                        ..Default::default()
                    },
                ));
                &mut self.groups.last_mut().unwrap().1
            }
        };
        if let Some(name) = data["limitName"].as_str().filter(|s| !s.is_empty()) {
            group.name = name.into();
        }
        for (key, slot) in [
            ("primary", &mut group.primary),
            ("secondary", &mut group.secondary),
        ] {
            let window = &data[key];
            let Some(used) = window["usedPercent"].as_u64() else {
                continue;
            };
            let label = match window["windowDurationMins"].as_u64() {
                Some(0) | None => slot
                    .as_ref()
                    .map_or_else(|| key.into(), |w| w.label.clone()),
                Some(n) if n % 1440 == 0 => format!("{}d", n / 1440),
                Some(n) if n % 60 == 0 => format!("{}h", n / 60),
                Some(n) => format!("{n} min"),
            };
            let resets_at = window["resetsAt"].as_i64().filter(|&t| t > 0).or_else(|| {
                slot.as_ref()
                    .filter(|w| w.label == label)
                    .and_then(|w| w.resets_at)
            });
            *slot = Some(UsageWindow {
                label,
                remaining_percent: 100_u64.saturating_sub(used) as u8,
                resets_at,
            });
        }
    }
}
