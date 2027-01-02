//! Scheduled tasks for the Apps page: listed with who made them and what they run, turned on or off, never deleted.
use crate::fix::q;
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
pub struct Task {
    #[serde(rename = "Name")]
    pub name: String,
    /// The folder, like `\Microsoft\Windows\Defrag\`.
    #[serde(rename = "Path")]
    pub path: String,
    #[serde(rename = "State")]
    pub state: String,
    #[serde(rename = "Author", default)]
    pub author: String,
    /// The account it runs as, with "(highest)" when it runs with admin rights.
    #[serde(rename = "Runs", default)]
    pub runs: String,
    #[serde(rename = "Action", default)]
    pub action: String,
}

impl Task {
    pub fn enabled(&self) -> bool {
        self.state != "Disabled"
    }

    pub fn windows(&self) -> bool {
        self.path.to_ascii_lowercase().starts_with(r"\microsoft\")
    }

    /// Tasks Windows keeps for updates and security, which only Windows itself may change.
    pub fn protected(&self) -> bool {
        let p = self.path.to_ascii_lowercase();
        [r"\microsoft\windows\updateorchestrator\", r"\microsoft\windows\waasmedic\", r"\microsoft\windows\windows defender\", r"\microsoft\windows\windowsupdate\"].iter().any(|x| p.starts_with(x))
    }

    pub fn full(&self) -> String {
        format!("{}{}", self.path, self.name)
    }
}

/// Every task this account can see, Windows' own included. Tasks Windows protects from signed-in users don't show.
pub fn list() -> Result<Vec<Task>, String> {
    let script = r#"[Console]::OutputEncoding = [Text.Encoding]::UTF8
ConvertTo-Json -Compress -InputObject @(Get-ScheduledTask | Sort-Object TaskPath, TaskName | ForEach-Object {
  $run = "$($_.Principal.UserId)"
  if (-not $run) { $run = "$($_.Principal.GroupId)" }
  if ("$($_.Principal.RunLevel)" -eq 'Highest') { $run = "$run (highest)" }
  $act = @($_.Actions | Where-Object Execute | ForEach-Object { "$($_.Execute) $($_.Arguments)".Trim() }) -join ' ; '
  if (-not $act) { $act = @($_.Actions | ForEach-Object { if ($_.ClassId) { "COM handler $($_.ClassId)" } }) -join ' ; ' }
  @{ Name = $_.TaskName; Path = $_.TaskPath; State = "$($_.State)"; Author = "$($_.Author)"; Runs = $run.Trim(); Action = $act }
})"#;
    crate::maint::powershell_json(script, std::time::Duration::from_secs(60))
}

/// Turns a task on or off by folder and name, so a task of the same name in another folder is untouched.
pub fn switch_script(path: &str, name: &str, on: bool) -> String {
    let verb = if on { "Enable" } else { "Disable" };
    format!(
        "try {{\n{verb}-ScheduledTask -TaskPath {p} -TaskName {n} -ErrorAction Stop | Out-Null\n}} catch {{\n    if (\"$($_.Exception.Message)\" -match 'Access is denied|0x80070005') {{ throw 'Windows protects this task, so it can''t be changed.' }}\n    throw\n}}\nWrite-Output {}",
        q(&format!("{name}: {}", if on { "on" } else { "off" })),
        p = q(path),
        n = q(name)
    )
}

/// A check that tells you if the task turns back on.
pub fn check(t: &Task) -> toml::Table {
    let mut table = toml::Table::new();
    table.insert("id".into(), format!("task-{}", crate::startup::slug(&t.full())).into());
    table.insert("name".into(), format!("Keep the {} task off", t.name).into());
    table.insert("group".into(), "Apps".into());
    table.insert("kind".into(), "task_disabled".into());
    table.insert("task".into(), t.name.clone().into());
    table.insert("path".into(), t.path.clone().into());
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(path: &str) -> Task {
        Task { name: "T".into(), path: path.into(), state: "Ready".into(), author: String::new(), runs: String::new(), action: String::new() }
    }

    #[test]
    fn windows_and_protected_tasks_are_told_apart() {
        assert!(task(r"\Microsoft\Windows\Defrag\").windows());
        assert!(!task(r"\Microsoft\Windows\Defrag\").protected());
        assert!(task(r"\Microsoft\Windows\UpdateOrchestrator\").protected());
        assert!(task(r"\microsoft\windows\Windows Defender\").protected());
        assert!(!task(r"\").windows());
        assert!(!task(r"\Microsoft Office\").windows(), "only the Microsoft folder itself");
    }

    #[test]
    fn switching_names_the_folder_and_a_missing_task_fails_plainly() {
        let s = switch_script(r"\Acme's\", "Up date", false);
        assert!(s.contains(r"Disable-ScheduledTask -TaskPath '\Acme''s\' -TaskName 'Up date'"), "{s}");
        let text = crate::fix::run_wrapped(&switch_script(r"\argus-no-such-folder\", "none", true));
        assert!(!text.starts_with("OK"), "{text}");
    }

    #[test]
    fn the_check_is_one_argus_reads() {
        let mut t = task(r"\Acme\");
        t.name = "Updater [x]".into();
        let text = format!("[[check]]\n{}", toml::to_string(&check(&t)).unwrap());
        let cfg: crate::config::Config = toml::from_str(&text).unwrap();
        assert!(matches!(&cfg.checks[0].kind, crate::config::Kind::TaskDisabled { task, path: Some(p) } if task == "Updater [x]" && p == r"\Acme\"));
    }

    #[test]
    fn this_pc_lists() {
        let l = list().unwrap();
        assert!(l.iter().any(|t| t.windows()));
    }
}
