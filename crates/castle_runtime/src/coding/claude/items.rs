//! Claude's tool calls as transcript rows. Live events and stored history
//! share them, so a reopened thread looks the way it did while it ran.
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::coding::{Content, StepKind, Workspace, git, transcript::trim_output};

/// The reply Castle gives Claude when a person declines a tool call.
/// History recognizes a declined call by it.
pub(super) const DECLINED: &str = "The user declined this in Castle.";

/// How the CLI ends a call that was running when its turn was stopped. The
/// rest of that text is an instruction for the model.
const INTERRUPTED: [&str; 2] = [
    "The user doesn't want to proceed with this tool use.",
    "[Request interrupted by user",
];

pub(super) enum Outcome<'a> {
    Running,
    /// The result block, and the CLI's structured form of the same result.
    Finished(&'a Value, &'a Value),
}

fn relative(root: &Path, path: &str) -> String {
    Path::new(path)
        .strip_prefix(root)
        .map_or_else(|_| path.to_owned(), |p| p.display().to_string())
}

fn output(block: &Value) -> String {
    let content = &block["content"];
    let mut text = match content.as_str() {
        Some(text) => text.to_owned(),
        None => content
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
    };
    trim_output(&mut text);
    text
}

pub(super) fn edits_files(name: &str) -> bool {
    matches!(name, "Edit" | "MultiEdit" | "Write" | "NotebookEdit")
}

pub(super) fn edited_path(input: &Value) -> &str {
    input["file_path"]
        .as_str()
        .or_else(|| input["notebook_path"].as_str())
        .unwrap_or_default()
}

fn lines(sign: char, text: &Value) -> String {
    text.as_str()
        .unwrap_or_default()
        .lines()
        .map(|line| format!("{sign}{line}\n"))
        .collect()
}

/// The change a tool asks for, before it has run.
pub(super) fn proposal(name: &str, input: &Value, root: &Path) -> String {
    let path = relative(root, edited_path(input));
    let replace =
        |edit: &Value| lines('-', &edit["old_string"]) + lines('+', &edit["new_string"]).as_str();
    let change = match name {
        "Write" => lines('+', &input["content"]),
        "NotebookEdit" => lines('+', &input["new_source"]),
        "MultiEdit" => input["edits"]
            .as_array()
            .into_iter()
            .flatten()
            .map(replace)
            .collect(),
        _ => replace(input),
    };
    format!("{} {path}\n{change}", name.to_lowercase())
}

fn applied(name: &str, input: &Value, result: &Value, root: &Path) -> String {
    let hunks = result["structuredPatch"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|hunk| {
            let body = hunk["lines"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n");
            Some(format!(
                "@@ -{},{} +{},{} @@\n{body}\n",
                hunk["oldStart"], hunk["oldLines"], hunk["newStart"], hunk["newLines"]
            ))
        })
        .collect::<String>();
    if hunks.is_empty() {
        return proposal(name, input, root);
    }
    format!("update {}\n{hunks}", relative(root, edited_path(input)))
}

/// A row for one tool call. Tools with their own place in Castle have none.
/// Whether a person declined the call, so that it never ran.
pub(super) fn declined(block: &Value) -> bool {
    block["is_error"] == true && output(block).contains(DECLINED)
}

pub(super) fn tool(name: &str, input: &Value, outcome: &Outcome, root: &Path) -> Option<Content> {
    let (status, output, result) = match outcome {
        Outcome::Running => ("Running", String::new(), &Value::Null),
        Outcome::Finished(block, result) => {
            let mut output = output(block);
            let status = if block["is_error"] != true {
                "Done"
            } else if INTERRUPTED.iter().any(|text| output.starts_with(text)) {
                output.clear();
                "Stopped"
            } else if declined(block) {
                "Declined"
            } else {
                "Failed"
            };
            (status, output, *result)
        }
    };
    let done = status == "Done";
    let field = |key: &str| input[key].as_str().unwrap_or_default();
    let activity = |kind: StepKind, label: String, detail: String| {
        Some(Content::Activity {
            kind,
            label,
            detail,
            diff: false,
        })
    };
    if edits_files(name) {
        let label = format!("{status} · {}", relative(root, edited_path(input)));
        if matches!(status, "Failed" | "Declined" | "Stopped") {
            return activity(StepKind::Edit, label, output);
        }
        let detail = if done {
            applied(name, input, result, root)
        } else {
            proposal(name, input, root)
        };
        return Some(Content::Activity {
            kind: StepKind::Edit,
            label,
            detail,
            diff: true,
        });
    }
    let inspected = match name {
        "Read" => Some(format!("Read {}", relative(root, field("file_path")))),
        "Glob" => Some(format!("Find {}", field("pattern"))),
        "Grep" => Some(format!("Search {}", field("pattern"))),
        "ToolSearch" => Some("Find tools".into()),
        _ => None,
    };
    if let Some(label) = inspected {
        let label = format!("{status} · {label}");
        return if done {
            Some(Content::Inspection {
                label,
                detail: output,
            })
        } else {
            activity(StepKind::Explore, label, output)
        };
    }
    match name {
        "Bash" => {
            let command = field("command");
            activity(
                StepKind::Command,
                format!("{status} · {}", command.lines().next().unwrap_or_default()),
                format!("$ {command}\n{output}"),
            )
        }
        "WebSearch" => activity(
            StepKind::Web,
            format!("Search · {}", field("query")),
            String::new(),
        ),
        "WebFetch" => activity(
            StepKind::Web,
            format!("Fetch · {}", field("url")),
            String::new(),
        ),
        "Agent" | "Task" => {
            let label = format!("Agent · {}", field("description"));
            activity(
                StepKind::Agent,
                label,
                if done { output } else { field("prompt").into() },
            )
        }
        "Skill" => activity(
            StepKind::Tool,
            format!("Skill · {}", field("skill")),
            String::new(),
        ),
        "ExitPlanMode" => input["plan"].as_str().map(|p| Content::Message(p.into())),
        "AskUserQuestion" | "EnterPlanMode" | "TodoWrite" | "TaskCreate" | "TaskUpdate"
        | "TaskList" | "TaskGet" => None,
        _ => {
            let tool = name.rsplit("__").next().unwrap_or(name);
            activity(
                StepKind::Tool,
                format!("{status} · {tool}"),
                if done { String::new() } else { output },
            )
        }
    }
}

/// Claude's own to-do list. Older CLIs replace it whole, newer ones edit it.
#[derive(Default)]
pub(super) struct Plan(Vec<(String, String, String)>);

impl Plan {
    /// Applies a finished call and returns the steps if they changed.
    pub(super) fn apply(
        &mut self,
        name: &str,
        input: &Value,
        result: &Value,
    ) -> Option<Vec<(String, String)>> {
        let status = |value: &Value| match value.as_str() {
            Some("in_progress") => "inProgress".to_owned(),
            Some(status) => status.to_owned(),
            None => "pending".to_owned(),
        };
        match name {
            "TodoWrite" => {
                self.0 = input["todos"]
                    .as_array()?
                    .iter()
                    .filter_map(|todo| {
                        let step = todo["content"].as_str()?;
                        Some((String::new(), step.into(), status(&todo["status"])))
                    })
                    .collect();
            }
            "TaskCreate" => self.0.push((
                result["task"]["id"].as_str()?.into(),
                input["subject"].as_str()?.into(),
                "pending".into(),
            )),
            "TaskUpdate" => {
                let id = input["taskId"].as_str()?;
                let index = self.0.iter().position(|(key, ..)| key == id)?;
                if input["status"] == "deleted" {
                    self.0.remove(index);
                } else {
                    let (_, step, state) = &mut self.0[index];
                    if let Some(subject) = input["subject"].as_str() {
                        *step = subject.into();
                    }
                    if !input["status"].is_null() {
                        *state = status(&input["status"]);
                    }
                }
            }
            _ => return None,
        }
        Some(self.steps())
    }

    fn steps(&self) -> Vec<(String, String)> {
        let steps = self.0.iter();
        steps
            .map(|(_, s, state)| (s.clone(), state.clone()))
            .collect()
    }

    /// A finished list belongs to the turn that finished it.
    pub(super) fn next_turn(&mut self) -> Option<Vec<(String, String)>> {
        if self.0.iter().all(|(.., state)| state == "completed") {
            self.0.clear();
        }
        (!self.0.is_empty()).then(|| self.steps())
    }
}

struct Edit {
    path: PathBuf,
    before: String,
    after: String,
}

/// What a turn's own edits did to each file, as reported by the edit tools.
/// Never read the file back: it may hold changes made by someone else since.
#[derive(Default)]
pub(super) struct Edits(Vec<Edit>);

impl Edits {
    pub(super) fn record(&mut self, result: &Value) {
        let Some(path) = result["filePath"].as_str().map(Path::new) else {
            return;
        };
        let original = result["originalFile"].as_str();
        let after = match (
            original,
            result["oldString"].as_str(),
            result["newString"].as_str(),
        ) {
            (Some(file), Some(old), Some(new)) if !old.is_empty() && file.contains(old) => {
                if result["replaceAll"] == true {
                    Some(file.replace(old, new))
                } else {
                    Some(file.replacen(old, new, 1))
                }
            }
            _ => result["content"].as_str().map(String::from),
        };
        let index = self.0.iter().position(|e| e.path == path);
        match (index, after) {
            (Some(i), Some(after)) => self.0[i].after = after,
            (None, Some(after)) => self.0.push(Edit {
                path: path.into(),
                before: original.unwrap_or_default().into(),
                after,
            }),
            // The result is unknown, so this file cannot be offered for undo.
            (Some(i), None) => {
                self.0.remove(i);
            }
            (None, None) => {}
        }
    }

    /// One Git patch per file in the folder, from before the turn to after its
    /// last edit.
    pub(super) fn diff(&self, folder: &Workspace) -> String {
        self.0
            .iter()
            .filter(|e| e.before != e.after)
            .filter_map(|e| {
                let path = e.path.strip_prefix(folder.path()).ok()?.to_str()?;
                git::compare(folder, path, &e.before, &e.after).ok()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn finished(name: &str, input: Value, block: Value, result: Value) -> (String, String, bool) {
        match tool(
            name,
            &input,
            &Outcome::Finished(&block, &result),
            Path::new("/project"),
        ) {
            Some(Content::Activity {
                label,
                detail,
                diff,
                ..
            }) => (label, detail, diff),
            Some(Content::Inspection { label, detail }) => (label, detail, false),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn shows_commands_with_output_and_tells_failures_from_declined_calls() {
        let input = json!({"command":"cargo test\necho done"});
        let (label, detail, _) = finished(
            "Bash",
            input.clone(),
            json!({"content":"ok","is_error":false}),
            Value::Null,
        );
        assert_eq!(label, "Done · cargo test");
        assert_eq!(detail, "$ cargo test\necho done\nok");
        let error = json!({"content":[{"type":"text","text":"Exit code 1"}],"is_error":true});
        assert_eq!(
            finished("Bash", input.clone(), error, Value::Null).0,
            "Failed · cargo test"
        );
        let declined = json!({"content":DECLINED,"is_error":true});
        assert_eq!(
            finished("Bash", input.clone(), declined, Value::Null).0,
            "Declined · cargo test"
        );
        let text = "The user doesn't want to proceed with this tool use. STOP what you are doing.";
        let stopped = json!({"content":text,"is_error":true});
        let (label, detail, _) = finished("Bash", input, stopped, Value::Null);
        assert_eq!(label, "Stopped · cargo test");
        assert!(!detail.contains("STOP"));
    }

    #[test]
    fn shows_project_paths_and_marks_reads_as_inspections_once_done() {
        let input = json!({"file_path":"/project/src/lib.rs"});
        let running = tool("Read", &input, &Outcome::Running, Path::new("/project"));
        assert!(
            matches!(running, Some(Content::Activity { label, .. }) if label == "Running · Read src/lib.rs")
        );
        let block = json!({"content":"1\tfn main() {}"});
        let done = tool(
            "Read",
            &input,
            &Outcome::Finished(&block, &Value::Null),
            Path::new("/project"),
        );
        assert!(matches!(done, Some(Content::Inspection { .. })));
        let (label, ..) = finished(
            "Read",
            json!({"file_path":"/elsewhere/a"}),
            block,
            Value::Null,
        );
        assert_eq!(label, "Done · Read /elsewhere/a");
    }

    #[test]
    fn shows_the_applied_patch_and_never_a_diff_for_a_failed_edit() {
        let input = json!({"file_path":"/project/a.rs","old_string":"one","new_string":"two"});
        let result = json!({"structuredPatch":[{"oldStart":3,"oldLines":1,"newStart":3,"newLines":1,
            "lines":["-one","+two"]}]});
        let (label, detail, diff) =
            finished("Edit", input.clone(), json!({"content":"ok"}), result);
        assert_eq!((label.as_str(), diff), ("Done · a.rs", true));
        assert_eq!(detail, "update a.rs\n@@ -3,1 +3,1 @@\n-one\n+two\n");
        let error = json!({"content":"String not found","is_error":true});
        let (label, detail, diff) = finished("Edit", input, error, Value::Null);
        assert_eq!((label.as_str(), diff), ("Failed · a.rs", false));
        assert_eq!(detail, "String not found");
    }

    #[test]
    fn follows_both_kinds_of_task_list() {
        let mut plan = Plan::default();
        let todos = json!({"todos":[{"content":"Read","status":"completed"},{"content":"Fix","status":"in_progress"}]});
        assert_eq!(
            plan.apply("TodoWrite", &todos, &Value::Null).unwrap(),
            [
                ("Read".into(), "completed".into()),
                ("Fix".into(), "inProgress".into())
            ]
        );
        let mut plan = Plan::default();
        let created = json!({"task":{"id":"1","subject":"Fix"}});
        plan.apply("TaskCreate", &json!({"subject":"Fix"}), &created);
        let update = json!({"taskId":"1","status":"completed"});
        assert_eq!(
            plan.apply("TaskUpdate", &update, &Value::Null).unwrap(),
            [("Fix".into(), "completed".into())]
        );
        assert!(plan.apply("Bash", &json!({}), &Value::Null).is_none());
        assert!(plan.next_turn().is_none());
    }

    #[test]
    fn repeated_edits_make_one_patch_that_file_undo_accepts() {
        let temp = tempfile::tempdir().unwrap();
        let folder = Workspace::open(temp.path()).unwrap();
        let root = folder.path().to_owned();
        let git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .current_dir(&root)
                .args(["-c", "user.name=Test", "-c", "user.email=t@example.org"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .status()
                .unwrap();
            assert!(status.success());
        };
        let before = "fn a() {\n    1\n}\n\nfn b() {\n    2\n}\n";
        let middle = before.replace("    1", "    10");
        let after = middle.replace("    2", "    20");
        fs::write(root.join("lib.rs"), before).unwrap();
        git(&["init", "-q", "-b", "main"]);
        git(&["add", "."]);
        git(&["commit", "-qm", "base"]);
        let baseline = git::status(&folder).unwrap().unwrap();

        let mut edits = Edits::default();
        let path = root.join("lib.rs");
        for (original, old, new) in [(before, "    1", "    10"), (&middle, "    2", "    20")] {
            let result =
                json!({"filePath":path,"originalFile":original,"oldString":old,"newString":new});
            edits.record(&result);
        }
        let outside = json!({"filePath":"/elsewhere/a","originalFile":"","content":"x"});
        edits.record(&outside);
        fs::write(&path, &after).unwrap();
        let turn = edits.diff(&folder);
        let preview = git::diff(&folder, "lib.rs").unwrap();
        assert!(git::matches_turn("lib.rs", &preview, &turn), "{turn}");
        git::undo(&folder, &baseline, "lib.rs", &preview, &turn).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), before);

        // Someone else's edit in the same file must block undo.
        fs::write(&path, format!("{after}// mine\n")).unwrap();
        let preview = git::diff(&folder, "lib.rs").unwrap();
        assert!(!git::matches_turn("lib.rs", &preview, &turn));
    }
}
