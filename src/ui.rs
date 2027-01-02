use crate::config::{self, Check, Config};
use crate::state::{self, AppState, Status};
use crate::time::{Dur, Time};
use crate::{activity, apps, awake, checks, dns, features, fix, harmful, leftovers, maint, optimize, portable, programs, setup, startup, tasks, temp, traces, tray, uninstall, update, winget};
use eframe::egui::{self, Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, RichText, Sense, Stroke, UiBuilder, Vec2};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

pub const WINDOW_MUTEX: &str = "Local\\argus-window";
pub const TITLE: &str = "argus";

/// A colour scheme for the window. Sections are separated by space, not lines.
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub hover: Color32,
    pub fg: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub line: Color32,
    pub signal: Color32,
    /// For what's on and fine, where a theme marks it (Defender on, disks healthy, all clear).
    pub ok: Color32,
    pub dark: bool,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Settings → Appearance, by id and name. The first is the default.
pub const THEMES: [(&str, &str, Palette); 4] = [
    (
        "paper",
        "Paper",
        Palette {
            bg: rgb(243, 241, 236),
            panel: rgb(233, 230, 223),
            hover: rgb(222, 218, 210),
            fg: rgb(20, 20, 20),
            dim: rgb(100, 97, 91),
            faint: rgb(165, 161, 152),
            line: rgb(196, 192, 184),
            signal: rgb(206, 50, 24),
            ok: rgb(20, 20, 20),
            dark: false,
        },
    ),
    (
        "ink",
        "Ink",
        Palette {
            bg: rgb(12, 12, 13),
            panel: rgb(17, 17, 18),
            hover: rgb(25, 25, 27),
            fg: rgb(238, 238, 236),
            dim: rgb(138, 138, 142),
            faint: rgb(74, 74, 78),
            line: rgb(42, 42, 45),
            signal: rgb(255, 69, 46),
            ok: rgb(238, 238, 236),
            dark: true,
        },
    ),
    (
        "ember",
        "Ember",
        Palette {
            bg: rgb(18, 17, 16),
            panel: rgb(24, 22, 20),
            hover: rgb(34, 31, 28),
            fg: rgb(236, 230, 220),
            dim: rgb(149, 141, 130),
            faint: rgb(90, 84, 76),
            line: rgb(52, 48, 43),
            signal: rgb(255, 176, 32),
            ok: rgb(140, 196, 154),
            dark: true,
        },
    ),
    (
        "harbor",
        "Harbor",
        Palette {
            bg: rgb(14, 17, 22),
            panel: rgb(19, 23, 30),
            hover: rgb(28, 34, 44),
            fg: rgb(230, 235, 242),
            dim: rgb(135, 146, 162),
            faint: rgb(80, 90, 104),
            line: rgb(40, 48, 60),
            signal: rgb(255, 90, 78),
            ok: rgb(91, 157, 255),
            dark: true,
        },
    ),
];

static THEME: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn set_theme(id: &str) {
    THEME.store(THEMES.iter().position(|t| t.0 == id).unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
}

fn pal() -> Palette {
    THEMES[THEME.load(std::sync::atomic::Ordering::Relaxed)].2
}
fn bg() -> Color32 {
    pal().bg
}
fn panel() -> Color32 {
    pal().panel
}
fn hover() -> Color32 {
    pal().hover
}
fn fg() -> Color32 {
    pal().fg
}
fn dim() -> Color32 {
    pal().dim
}
fn faint() -> Color32 {
    pal().faint
}
fn line() -> Color32 {
    pal().line
}
fn signal() -> Color32 {
    pal().signal
}
fn ok() -> Color32 {
    pal().ok
}

const ROW_H: f32 = 28.0;
/// Key column inside an opened section, so values line up under the status in the section's row.
const LABEL_W: f32 = 180.0;

const FONT_LICENSE: &str = include_str!("../assets/fonts/OFL.txt");

const CREDITS: &[(&str, &str, &str)] = &[
    ("eframe / egui", "window and drawing", "MIT or Apache-2.0"),
    ("tray-icon", "tray icon and menu", "MIT or Apache-2.0"),
    ("windows", "notifications", "MIT or Apache-2.0"),
    ("windows-sys", "Windows API", "MIT or Apache-2.0"),
    ("winreg", "registry access", "MIT"),
    ("serde, serde_json", "saving state", "MIT or Apache-2.0"),
    ("toml", "reading checks.toml", "MIT or Apache-2.0"),
    ("regex", "pattern checks", "MIT or Apache-2.0"),
    ("jiff", "dates and times", "MIT or Unlicense"),
];

fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}

/// Whether Windows' icon font loaded; without it the sidebar shows names only.
static ICONS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Segoe Fluent Icons / MDL2 Assets glyphs.
mod icon {
    pub const HOME: char = '\u{E80F}';
    pub const CHECKS: char = '\u{E9D5}';
    pub const FINDINGS: char = '\u{EA80}';
    pub const APPS: char = '\u{ECAA}';
    pub const SYSTEM: char = '\u{E770}';
    pub const ACTIVITY: char = '\u{E823}';
    pub const TWEAKS: char = '\u{E9E9}';
    pub const LOG: char = '\u{E81C}';
    pub const SETTINGS: char = '\u{E713}';
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Home,
    Checks,
    Findings,
    Apps,
    System,
    Activity,
    Tweaks,
    Log,
    Settings,
}

impl Tab {
    /// This section of the guide, for the version that's running; builds after the tag use main.
    fn help_url(self) -> String {
        let at = if crate::update::BUILD.is_empty() { format!("v{}", crate::update::CURRENT) } else { "main".into() };
        format!("https://github.com/Sriram-PR/argus/blob/{at}/docs/using-argus.md#{}", self.title().to_lowercase())
    }

    fn title(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Checks => "Checks",
            Tab::Findings => "Findings",
            Tab::Apps => "Apps",
            Tab::System => "System",
            Tab::Activity => "Activity",
            Tab::Tweaks => "Tweaks",
            Tab::Log => "Log",
            Tab::Settings => "Settings",
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum LogFilter {
    Important,
    All,
    Problems,
    New,
    Actions,
}

#[derive(Clone, Copy, PartialEq)]
enum After {
    Recheck,
    RefreshMaint,
    Optimize,
    /// Read the admin part of Activity back from the script's output.
    Activity,
}

/// What the Undo next to the last message does: the opposite of the action that wrote it.
enum Undo {
    /// Watch (true) or stop watching (false) these removed apps.
    AppWatch(Vec<String>, bool),
    AddBack(state::RemovedCheck),
    ToggleSkip(String),
    ShowReport(Time),
    ShowFinding(Time, String),
    /// Mute (true) or unmute (false) this check again: id and name.
    Mute(String, bool, String),
    /// Put a forgotten removed check back in its group.
    Unforget(state::RemovedCheck),
}

/// What happens to a watch once the action with this id succeeds: something switched off is
/// watched from then on, something switched back on stops being watched.
enum WatchNext {
    Add(NewCheck),
    Remove(String),
}

enum NewCheck {
    Text(String),
    Table(toml::Table),
}

struct Pending {
    id: String,
    name: String,
    kind: &'static str,
    plan: fix::Plan,
    wait_minutes: u32,
    after: After,
}

struct Running {
    id: String,
    name: String,
    after: After,
    rx: Receiver<Result<String, String>>,
    started: Instant,
    /// What the script has printed so far.
    lines: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// An Open fix only opens Windows' own settings; the change is yours to make there.
    opens: bool,
    /// Its running toast was closed; the button's own "…" still shows it's going.
    hidden: bool,
}

/// A card in the window's bottom-right corner saying how something went. Failures stay until
/// closed; the rest fade once they've been on screen for a while, and hovering pauses that.
struct Toast {
    /// In the order they were made, so an action can find the toast it wrote.
    id: u64,
    /// A later toast with the same key replaces this one, such as a check's result its "Checking again…".
    key: Option<&'static str>,
    text: String,
    failed: bool,
    undo: Option<Undo>,
    /// What the action printed, behind Show details, when there's more than its one-line result.
    lines: Vec<String>,
    expanded: bool,
    seen: Duration,
}

type Job<T> = Option<Receiver<Result<T, String>>>;

#[derive(Default, Clone, Copy, PartialEq)]
enum AddKind {
    #[default]
    Service,
    Registry,
    Task,
    Disk,
    Program,
    Process,
    StoreApp,
    UpdateSharing,
    TaskGone,
    Folder,
    Json,
}

/// Delivery Optimization's download modes as Get-DOConfig names them, with what each means.
const DO_MODES: [(&str, &str); 3] = [("CdnOnly", "Microsoft only"), ("Lan", "Microsoft and PCs on my network"), ("Internet", "Microsoft and PCs on the internet")];

/// Folders File Explorer shows, with their names under User Shell Folders (Downloads only has its GUID there).
const FOLDERS: [(&str, &str); 6] =
    [("Documents", "Personal"), ("Pictures", "My Pictures"), ("Music", "My Music"), ("Videos", "My Video"), ("Desktop", "Desktop"), ("Downloads", "{374DE290-123F-4565-9164-39C4925E467B}")];

/// Where a folder is now, as Windows stores it (say %USERPROFILE%\Documents), or None if it has no setting.
fn folder_now(value: &str) -> Option<String> {
    match checks::reg_read(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders", value)? {
        checks::RegVal::Text(t) => Some(t),
        _ => None,
    }
}

/// The Add check dialog's choices so far.
#[derive(Default)]
struct AddCheck {
    mode: AddKind,
    search: String,
    tasks: Option<Result<Vec<checks::TaskInfo>, String>>,
    task: Option<checks::TaskInfo>,
    drive: String,
    min_gb: String,
    program: String,
    process: String,
    store_apps: Option<Result<Vec<String>, String>>,
    store_app: String,
    /// For a registry value that isn't set now: whether the check wants it set to `expected` rather than left unset.
    set_unset: bool,
    services: Option<Result<Vec<checks::ServiceInfo>, String>>,
    service: Option<checks::ServiceInfo>,
    start: String,
    path: String,
    value: String,
    /// What the registry value holds now: None until read, Some(None) if it isn't set.
    current: Option<Option<checks::RegVal>>,
    expected: String,
    name: String,
    do_mode: String,
    gone_task: String,
    /// The folder's name under User Shell Folders, and where it is now.
    folder: String,
    folder_at: Option<String>,
    json_file: String,
    json_pointer: String,
    /// The value at the pointer now, read when the file or pointer changes; None if it can't be read.
    json_now: Option<toml::Value>,
}

/// What an app's JSON settings file has at a pointer, as a check would expect it: true/false, a whole number or text.
fn json_now(file: &str, pointer: &str) -> Option<toml::Value> {
    let kind = config::Kind::JsonFlag { file: file.trim().into(), pointer: pointer.trim().into(), expected: config::Expected::Bool(true) };
    checks::current_expected(&kind).map(|(_, v)| v)
}

/// A check being edited: its id stays, so its mute and history stay with it.
struct EditCheck {
    id: String,
    kind: config::Kind,
    name: String,
    group: String,
    note: String,
    target: String,
    /// The check's own Fix script; empty uses argus's fix for its kind.
    fix: String,
    fix_admin: bool,
    error: Option<String>,
}

/// A name for the check from what's picked so far.
fn add_name(a: &AddCheck) -> String {
    match a.mode {
        AddKind::Service => a.service.as_ref().map(|sv| format!("{} stays {}", sv.display, a.start.to_lowercase())).unwrap_or_default(),
        AddKind::Registry => match &a.current {
            Some(Some(v)) => format!("{} stays {v}", a.value.trim()),
            Some(None) if a.set_unset => format!("{} is {}", a.value.trim(), a.expected.trim()),
            Some(None) => format!("{} stays unset", a.value.trim()),
            None => String::new(),
        },
        AddKind::Task => a.task.as_ref().map(|t| format!("{} stays off", t.name)).unwrap_or_default(),
        AddKind::Disk => format!("{} has at least {} GB free", a.drive, a.min_gb.trim()),
        AddKind::Program if !a.program.trim().is_empty() => format!("{} stays uninstalled", a.program.trim()),
        AddKind::Process if !a.process.trim().is_empty() => format!("{} isn't running", process_name(&a.process)),
        AddKind::UpdateSharing => DO_MODES.iter().find(|m| m.0 == a.do_mode).map(|m| format!("Updates come from {}", m.1.to_lowercase())).unwrap_or_default(),
        AddKind::TaskGone if !a.gone_task.trim().is_empty() => format!("No {} task", a.gone_task.trim()),
        AddKind::Json => a.json_now.as_ref().map(|v| format!("{} stays {v}", a.json_pointer.trim())).unwrap_or_default(),
        AddKind::Folder => match (FOLDERS.iter().find(|f| f.1 == a.folder), &a.folder_at) {
            (Some(f), Some(at)) => format!("{} stays at {at}", f.0),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

/// A Store package name as typed, if it looks like one: letters, digits, dots, dashes and underscores.
fn store_package(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))).then(|| t.to_string())
}

/// `Name.exe` as the process list has it: without the extension.
fn process_name(s: &str) -> String {
    let t = s.trim();
    t.strip_suffix(".exe").or_else(|| t.strip_suffix(".EXE")).unwrap_or(t).to_string()
}

/// The check to add, or None while something it needs is missing.
fn add_table(a: &AddCheck) -> Option<toml::Table> {
    let mut t = toml::Table::new();
    t.insert("id".into(), format!("my-{}", startup::slug(&a.name)).into());
    t.insert("name".into(), a.name.trim().into());
    t.insert("group".into(), "My checks".into());
    let mut set = |k: &str, v: toml::Value| {
        t.insert(k.into(), v);
    };
    match a.mode {
        AddKind::Service => {
            let sv = a.service.as_ref()?;
            set("kind", "service".into());
            set("service", sv.name.clone().into());
            set("start", a.start.clone().into());
        }
        AddKind::Registry => {
            set("path", a.path.trim().into());
            set("value", a.value.trim().into());
            match a.current.as_ref()? {
                None if a.set_unset => {
                    let want = a.expected.trim();
                    if want.is_empty() {
                        return None;
                    }
                    set("kind", "registry".into());
                    // A number becomes a DWORD, so it has to fit one; a minus sign or more digits would never match.
                    match want.parse::<i64>() {
                        Ok(n) if (0..=u32::MAX as i64).contains(&n) => set("expected", n.into()),
                        Ok(_) => return None,
                        Err(_) => set("expected", want.into()),
                    }
                }
                None => set("kind", "registry_absent".into()),
                Some(checks::RegVal::Bin(_)) => return None,
                Some(cur) => {
                    set("kind", "registry".into());
                    match (cur, a.expected.trim().parse::<i64>()) {
                        (checks::RegVal::Int(_), Ok(n)) => set("expected", n.into()),
                        (checks::RegVal::Int(_), Err(_)) => return None,
                        _ => set("expected", a.expected.clone().into()),
                    }
                }
            }
        }
        AddKind::Task => {
            set("kind", "task_disabled".into());
            set("task", a.task.as_ref()?.name.clone().into());
        }
        AddKind::Disk => {
            let gb = a.min_gb.trim().parse::<u64>().ok().filter(|n| *n > 0)?;
            set("kind", "disk_free".into());
            set("drive", a.drive.clone().into());
            set("min_gb", (gb as i64).into());
        }
        AddKind::Program => {
            let name = a.program.trim();
            if name.is_empty() {
                return None;
            }
            set("kind", "programs_absent".into());
            set("pattern", format!("(?i){}", regex::escape(name)).into());
        }
        AddKind::StoreApp => return None,
        AddKind::UpdateSharing => {
            DO_MODES.iter().find(|m| m.0 == a.do_mode)?;
            set("kind", "delivery_optimization".into());
            set("expected", a.do_mode.clone().into());
        }
        AddKind::TaskGone => {
            let task = a.gone_task.trim();
            if task.is_empty() || task.contains('\\') {
                return None;
            }
            set("kind", "tasks_absent".into());
            set("task", task.into());
        }
        AddKind::Json => {
            set("kind", "json_flag".into());
            set("file", a.json_file.trim().into());
            set("pointer", a.json_pointer.trim().into());
            set("expected", a.json_now.clone()?);
        }
        AddKind::Folder => {
            FOLDERS.iter().find(|f| f.1 == a.folder)?;
            set("kind", "known_folder".into());
            set("value", a.folder.clone().into());
            set("expected", a.folder_at.clone()?.into());
        }
        AddKind::Process => {
            let name = process_name(&a.process);
            if name.is_empty() || name.contains(['\\', '/']) {
                return None;
            }
            set("kind", "process_absent".into());
            set("process", name.into());
        }
    }
    Some(t)
}

fn spawn_job<T: Send + 'static>(ctx: &egui::Context, f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Receiver<Result<T, String>> {
    let (tx, rx) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(f());
        ctx.request_repaint();
    });
    rx
}

pub struct App {
    cfg: Result<Config, String>,
    st: AppState,
    st_mtime: Option<std::time::SystemTime>,
    last_reload: Instant,
    tab: Tab,
    search: String,
    show_dismissed: bool,
    log_filter: LogFilter,
    log_search: String,
    log_lines: Vec<String>,
    running: Option<Receiver<Result<checks::Outcome, String>>>,
    pending: Option<Pending>,
    actions: Vec<Running>,
    toasts: Vec<Toast>,
    toast_seq: u64,
    /// How long the toasts asked to sleep, so a longer gap (minimised, say) isn't counted as seen.
    toast_wait: Duration,
    /// When the toasts last counted time, so they fade by time actually on screen.
    toast_tick: Instant,
    startup_enabled: bool,
    info: Option<Result<maint::Info, String>>,
    info_job: Job<maint::Info>,
    drivers: Option<Vec<maint::Driver>>,
    drivers_job: Job<Vec<maint::Driver>>,
    hardware: Option<Result<Vec<Time>, String>>,
    hardware_job: Job<Vec<Time>>,
    leftovers: Option<Vec<leftovers::Leftover>>,
    leftovers_job: Job<Vec<leftovers::Leftover>>,
    programs: Option<Vec<programs::Program>>,
    programs_job: Job<Vec<programs::Program>>,
    program_filter: String,
    /// The program an Uninstall is running for, kept to look for what it leaves once it's gone.
    uninstalling: Option<programs::Program>,
    /// What the last uninstalled program left behind: the program, and the traces once found.
    left_behind: Option<(programs::Program, Option<Vec<traces::Trace>>)>,
    traces_job: Job<Vec<traces::Trace>>,
    /// Which section the left-behind list belongs to ("programs" or "portable"), and whether that program is running.
    left_behind_from: &'static str,
    left_behind_running: bool,
    portable: Option<Vec<portable::Portable>>,
    portable_job: Job<Vec<portable::Portable>>,
    /// Which of the traces are ticked, by kind and id.
    trace_pick: std::collections::HashSet<String>,
    /// The last removal of traces: its backup folder, and whether putting it back needs admin.
    traces_removed: Option<(std::path::PathBuf, bool)>,
    /// The same for a removal waiting for its confirm or still running.
    traces_removing: Option<(std::path::PathBuf, bool)>,
    activity: Option<Result<Vec<activity::Event>, String>>,
    activity_job: Job<Vec<activity::Event>>,
    /// Unlocks and failed sign-ins, read once as admin and kept until the window closes.
    activity_admin: Option<Vec<activity::Event>>,
    /// System Restore points as (when, description), newest first, once read as admin.
    restore_points: Option<Vec<(String, String)>>,
    show_ignored: bool,
    open_groups: std::collections::HashSet<String>,
    show_all_drivers: bool,
    /// Store apps installed for this account, for Cleanup's preinstalled apps.
    store_apps: Option<Result<Vec<String>, String>>,
    store_apps_job: Job<Vec<String>>,
    task_list: Option<Result<Vec<tasks::Task>, String>>,
    dns: Option<Result<Vec<dns::Adapter>, String>>,
    dns_job: Job<Vec<dns::Adapter>>,
    task_list_job: Job<Vec<tasks::Task>>,
    features: Option<Result<Vec<features::Feature>, String>>,
    features_job: Job<Vec<features::Feature>>,
    show_windows_tasks: bool,
    show_all_features: bool,
    temp_sizes: Option<temp::Sizes>,
    temp_job: Job<temp::Sizes>,
    remove_pick: std::collections::BTreeSet<&'static str>,
    /// Package names being removed, so the ones that went can be added to the watch list.
    removing: Vec<String>,
    /// Apps winget can update; only listed when you ask, since it goes online.
    app_updates: Option<Result<Vec<winget::Upgrade>, String>>,
    app_updates_job: Job<Vec<winget::Upgrade>>,
    show_removed_apps: bool,
    show_other_apps: bool,
    size: [f32; 2],
    maximized: bool,
    /// Which one-line sections are opened, by key.
    open_sections: std::collections::HashSet<String>,
    show_all_leftovers: bool,
    update: Option<Result<Option<update::Release>, String>>,
    update_job: Job<Option<update::Release>>,
    show_font_license: bool,
    preset_confirm: Option<&'static str>,
    export_job: Job<Option<String>>,
    import_job: Job<Option<(String, setup::Setup)>>,
    import_confirm: Option<(String, setup::Setup)>,
    backup_picker: bool,
    tweak_backups: bool,
    uninstall_open: bool,
    /// The Clean up dialog: every backup argus keeps, and the ones ticked to go.
    cleanup: Option<(Vec<config::Stored>, std::collections::HashSet<std::path::PathBuf>)>,
    remove_confirm: Option<(String, String)>,
    /// The welcome's choices: preset, Start with Windows, notifications, Start menu shortcut.
    welcome: (&'static str, bool, bool, bool),
    tweak_states: Option<(Instant, Vec<optimize::State>)>,
    watch_next: std::collections::HashMap<String, WatchNext>,
    harmful: Option<(Instant, Vec<harmful::Found>)>,
    startup: Option<(Instant, Vec<startup::Entry>)>,
    add_check: Option<AddCheck>,
    edit_check: Option<EditCheck>,
    /// The newest readable backup, looked up again only when the error or the number of backups changes.
    last_good: Option<(String, usize, Option<config::Backup>)>,
    services_job: Job<Vec<checks::ServiceInfo>>,
    tasks_job: Job<Vec<checks::TaskInfo>>,
    add_store_job: Job<Vec<String>>,
    restore_point: bool,
    gpu_pick_job: Job<Option<String>>,
    gpu_picked: Option<String>,
    app_picker: bool,
    app_search: String,
    apps: Option<Result<Vec<crate::gpu::App>, String>>,
    apps_job: Job<Vec<crate::gpu::App>>,
}

impl App {
    fn new(ctx: &egui::Context, tab: Tab) -> Self {
        set_theme(&state::load().settings.theme);
        // Passed on for a window that closed before it showed them; by now they're old news.
        if !state::load().window_notices.is_empty() {
            let _ = state::update(|s| s.window_notices.clear());
        }
        setup_style(ctx);
        App {
            cfg: config::load(),
            st: state::load(),
            st_mtime: state::modified_time(),
            last_reload: Instant::now(),
            tab,
            search: String::new(),
            show_dismissed: false,
            log_filter: LogFilter::Important,
            log_search: String::new(),
            log_lines: state::read_log_tail(2000),
            running: None,
            pending: None,
            actions: vec![],
            toasts: vec![],
            toast_seq: 0,
            toast_wait: Duration::ZERO,
            toast_tick: Instant::now(),
            startup_enabled: startup_entry_enabled(),
            info: None,
            info_job: None,
            drivers: None,
            drivers_job: None,
            hardware: None,
            hardware_job: None,
            leftovers: None,
            leftovers_job: None,
            programs: None,
            programs_job: None,
            program_filter: String::new(),
            uninstalling: None,
            left_behind: None,
            traces_job: None,
            left_behind_from: "programs",
            left_behind_running: false,
            portable: None,
            portable_job: None,
            trace_pick: Default::default(),
            traces_removed: None,
            traces_removing: None,
            activity: None,
            activity_job: None,
            activity_admin: None,
            restore_points: None,
            show_ignored: false,
            open_groups: Default::default(),
            show_all_drivers: false,
            store_apps: None,
            store_apps_job: None,
            task_list: None,
            dns: None,
            dns_job: None,
            task_list_job: None,
            features: None,
            features_job: None,
            show_windows_tasks: false,
            show_all_features: false,
            temp_sizes: None,
            temp_job: None,
            remove_pick: Default::default(),
            removing: vec![],
            app_updates: None,
            app_updates_job: None,
            show_removed_apps: false,
            show_other_apps: false,
            size: default_window_size(),
            maximized: false,
            open_sections: Default::default(),
            show_all_leftovers: false,
            update: None,
            update_job: None,
            show_font_license: false,
            preset_confirm: None,
            export_job: None,
            import_job: None,
            import_confirm: None,
            backup_picker: false,
            tweak_backups: false,
            uninstall_open: false,
            cleanup: None,
            remove_confirm: None,
            welcome: ("common", true, true, true),
            tweak_states: None,
            watch_next: Default::default(),
            harmful: None,
            startup: None,
            add_check: None,
            edit_check: None,
            last_good: None,
            services_job: None,
            tasks_job: None,
            add_store_job: None,
            restore_point: true,
            gpu_pick_job: None,
            gpu_picked: None,
            app_picker: false,
            app_search: String::new(),
            apps: None,
            apps_job: None,
        }
    }

    fn refresh_info(&mut self, ctx: &egui::Context) {
        if self.info_job.is_none() {
            self.info_job = Some(spawn_job(ctx, maint::info));
        }
        if self.drivers_job.is_none() {
            self.drivers_job = Some(spawn_job(ctx, || Ok(maint::drivers())));
        }
        if self.hardware_job.is_none() {
            self.hardware_job = Some(spawn_job(ctx, maint::hardware_errors));
        }
    }

    fn scan_leftovers(&mut self, ctx: &egui::Context) {
        if self.leftovers_job.is_none() {
            let ignored = self.st.ignored_leftovers.clone();
            self.leftovers_job = Some(spawn_job(ctx, move || Ok(leftovers::scan(&ignored))));
        }
    }

    fn scan_programs(&mut self, ctx: &egui::Context) {
        if self.programs_job.is_none() {
            self.programs_job = Some(spawn_job(ctx, || Ok(programs::list())));
        }
    }

    /// Looks for what `p` left behind, against the install folders of every other program still listed.
    fn find_traces(&mut self, ctx: &egui::Context, p: programs::Program) {
        let others: Vec<String> = self.programs.iter().flatten().filter(|o| !(o.key == p.key && o.scope == p.scope)).map(|o| o.location.clone()).filter(|l| !l.is_empty()).collect();
        let prog = p.clone();
        if self.left_behind.as_ref().is_none_or(|(l, _)| l.id() != p.id()) {
            self.traces_removed = None;
        }
        self.left_behind = Some((p, None));
        self.left_behind_from = "programs";
        self.left_behind_running = false;
        self.open_sections.insert("programs".into());
        self.traces_job = Some(spawn_job(ctx, move || Ok(traces::find(&prog, &others))));
    }

    fn scan_portable(&mut self, ctx: &egui::Context) {
        if self.portable_job.is_none() {
            let ignored = self.st.ignored_portable.clone();
            self.portable_job = Some(spawn_job(ctx, move || Ok(portable::find(&ignored))));
        }
    }

    fn scan_tasks(&mut self, ctx: &egui::Context) {
        if self.task_list_job.is_none() {
            self.task_list_job = Some(spawn_job(ctx, tasks::list));
        }
    }

    fn scan_store_apps(&mut self, ctx: &egui::Context) {
        if self.store_apps_job.is_none() {
            self.store_apps_job = Some(spawn_job(ctx, apps::installed));
        }
    }

    /// Stops or restarts watching removed apps, by their parts of the pattern, with Undo for the other.
    fn set_app_watch(&mut self, parts: &[String], on: bool) {
        let plain = parts.iter().map(|p| config::plain_part(p)).collect::<Vec<_>>().join(", ");
        let result = if on { config::watch_removed_apps(parts) } else { parts.iter().try_for_each(|p| config::unwatch_removed_app(p)) };
        match result {
            Ok(()) => {
                let list = parts.to_vec();
                let _ = state::update(|s| {
                    s.unwatched_apps.retain(|u| !list.contains(u));
                    if !on {
                        s.unwatched_apps.extend(list.iter().cloned());
                    }
                });
                self.reload_state();
                self.cfg = config::load();
                state::log("INFO", format!("{} removed app: {plain}", if on { "Watching again" } else { "Stopped watching" }));
                let msg = if on { format!("Watching {plain} again.") } else { format!("No longer watching {plain}.") };
                self.say_with_undo(msg, Undo::AppWatch(parts.to_vec(), !on));
            }
            Err(e) => self.say(format!("Couldn't change the watch list: {e}")),
        }
    }

    fn run_undo(&mut self, u: Undo) {
        match u {
            Undo::AppWatch(parts, on) => self.set_app_watch(&parts, on),
            Undo::AddBack(r) => self.add_back(&r),
            Undo::ToggleSkip(id) => self.toggle_skip(&id),
            Undo::ShowReport(t) => {
                let _ = state::update(|s| s.update_reports.iter_mut().filter(|r| r.installed == t).for_each(|r| r.dismissed = false));
                self.reload_state();
                self.say("The update report is back in Findings.");
            }
            Undo::Mute(id, mute, name) => self.set_muted(&id, mute, &name),
            Undo::Unforget(r) => {
                let name = r.name.clone();
                let _ = state::update(|s| {
                    s.removed_checks.retain(|x| x.time != r.time || x.name != r.name);
                    s.removed_checks.insert(0, r);
                });
                self.reload_state();
                self.say(format!("{name} is back in its group, dimmed."));
            }
            Undo::ShowFinding(t, text) => {
                let _ = state::update(|s| {
                    if let Some(f) = s.findings.iter_mut().find(|f| f.time == t && f.text == text && f.dismissed) {
                        f.dismissed = false;
                    }
                });
                self.reload_state();
                self.say("The finding is back in Findings.");
            }
        }
    }

    fn add_back(&mut self, r: &state::RemovedCheck) {
        let msg = match config::add_check(&r.toml) {
            Ok(()) => {
                let _ = state::update(|s| s.removed_checks.retain(|x| x.time != r.time || x.name != r.name));
                self.reload_state();
                self.cfg = config::load();
                state::log("INFO", format!("Added back check: {}", r.name));
                format!("Added back {}. It's checked on the next run.", r.name)
            }
            Err(e) => format!("Couldn't add back {}: {e}", r.name),
        };
        self.say(msg);
    }

    fn toggle_skip(&mut self, id: &str) {
        let id = id.to_string();
        let skipped = state::update(|s| {
            if s.settings.winget_skip.contains(&id) {
                s.settings.winget_skip.retain(|x| *x != id);
                false
            } else {
                s.settings.winget_skip.push(id.clone());
                true
            }
        })
        .unwrap_or(false);
        self.reload_state();
        self.say_with_undo(format!("{} {id}.", if skipped { "Skipping updates for" } else { "No longer skipping" }), Undo::ToggleSkip(id.clone()));
    }

    fn say(&mut self, text: impl Into<String>) {
        let text = text.into();
        let failed = is_failure(&text);
        self.toast(None, text, failed, None);
    }

    fn say_with_undo(&mut self, text: String, undo: Undo) {
        self.toast(None, text, false, Some(undo));
    }

    fn toast(&mut self, key: Option<&'static str>, text: String, failed: bool, undo: Option<Undo>) {
        if key.is_some() {
            self.toasts.retain(|t| t.key != key);
        }
        self.toast_seq += 1;
        self.toasts.push(Toast { id: self.toast_seq, key, text, failed, undo, lines: vec![], expanded: false, seen: Duration::ZERO });
        // Four at most. The oldest goes first, keeping failures until they're read, but never the one
        // just added, or it would vanish unseen along with its Undo.
        while self.toasts.len() > 4 {
            let newest = self.toasts.len() - 1;
            let i = self.toasts[..newest].iter().position(|t| !t.failed).unwrap_or(0);
            self.toasts.remove(i);
        }
    }

    fn is_running(&self, id: &str) -> bool {
        self.actions.iter().any(|a| a.id == id)
    }

    fn reload_state(&mut self) {
        self.st = state::load();
        if !self.st.window_notices.is_empty() {
            let mut notices = vec![];
            let _ = state::update(|s| notices = std::mem::take(&mut s.window_notices));
            self.st.window_notices.clear();
            for n in notices {
                let failed = notice_is_failure(&n);
                self.toast(None, notice_text(&n), failed, None);
            }
        }
        self.st_mtime = state::modified_time();
        self.log_lines = state::read_log_tail(2000);
    }

    fn start_check(&mut self, ctx: &egui::Context) {
        if self.running.is_some() {
            return;
        }
        self.cfg = config::load();
        let Ok(cfg) = self.cfg.clone() else { return };
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(checks::run(&cfg));
            ctx.request_repaint();
        });
        self.running = Some(rx);
    }

    fn set_muted(&mut self, id: &str, mute: bool, name: &str) {
        let id2 = id.to_string();
        let _ = state::update(|s| {
            s.muted.retain(|m| m != &id2);
            if mute {
                s.muted.push(id2.clone());
            }
        });
        state::log("INFO", format!("{} {name}", if mute { "Muted check:" } else { "Unmuted check:" }));
        self.reload_state();
        let text = if mute { format!("Muted {name}. It's still checked, but doesn't count as a problem.") } else { format!("Unmuted {name}.") };
        self.say_with_undo(text, Undo::Mute(id.to_string(), !mute, name.to_string()));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.running {
            if let Ok(r) = rx.try_recv() {
                self.running = None;
                // The same news a scheduled check's notification would carry, pause notices and update
                // reports included, since this run has used them up.
                let (text, failed) = match r {
                    Ok(o) => match crate::notify::compose(&o, self.st.settings.monthly_notice) {
                        Some((title, line, _)) => {
                            let n = format!("{title}: {line}");
                            (format!("Checked. {}", notice_text(&n)), notice_is_failure(&n))
                        }
                        None => ("Checked. Nothing new.".into(), false),
                    },
                    Err(e) => (format!("Check failed: {e}"), true),
                };
                self.toast(Some("check"), text, failed, None);
                self.reload_state();
            }
        }
        let mut finished = vec![];
        self.actions.retain(|a| match a.rx.try_recv() {
            Ok(r) => {
                let lines = a.lines.lock().map(|l| l.clone()).unwrap_or_default();
                finished.push((a.id.clone(), a.name.clone(), a.after, a.opens, lines, r));
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        for (id, name, after, opens, lines, r) in finished {
            let failed = r.is_err();
            let seq_before = self.toast_seq;
            match after {
                After::Recheck if opens => match r {
                    Ok(_) => self.say(format!("{name}: opened in Windows. Change it there; the next check sees it.")),
                    Err(e) => self.say(format!("Couldn't open the Windows setting for {name}: {e}")),
                },
                // A failed fix keeps its own toast rather than one the check would replace, and there's
                // nothing new to check.
                After::Recheck => match r {
                    Ok(_) => {
                        self.toast(Some("check"), format!("{name}: done. Checking again…"), false, None);
                        self.start_check(ctx);
                    }
                    Err(e) => self.say(format!("{name}: fix failed. {}", e.trim_start_matches("FAILED: "))),
                },
                After::Optimize => {
                    if id == "tweak-restore-all" {
                        // Only what really came back is let go; anything that failed keeps its saved values for another try.
                        let back: Vec<String> = self.st.tweak_undo.iter().filter(|(_, v)| v.iter().all(optimize::is_back)).map(|(k, _)| k.clone()).collect();
                        let _ = state::update(|s| {
                            for k in &back {
                                s.tweak_undo.remove(k);
                                s.tweak_saved_at.remove(k);
                            }
                        });
                        self.reload_state();
                        let mut unwatched = false;
                        for k in &back {
                            unwatched |= config::remove_check(&format!("tweak-{k}")).unwrap_or(false);
                        }
                        if unwatched {
                            self.cfg = config::load();
                        }
                    }
                    if let Some(tid) = id.strip_prefix("tweak-undo-").filter(|_| r.is_ok()) {
                        let tid = tid.to_string();
                        let _ = state::update(|s| {
                            s.tweak_undo.remove(&tid);
                            s.tweak_saved_at.remove(&tid);
                        });
                        self.reload_state();
                        // A watch on a setting you just undid would only report it as changed back.
                        if config::remove_check(&format!("tweak-{tid}")).unwrap_or(false) {
                            self.cfg = config::load();
                        }
                    }
                    let mut watching = String::new();
                    match self.watch_next.remove(&id).filter(|_| r.is_ok()) {
                        Some(WatchNext::Add(c)) => {
                            let added = match c {
                                NewCheck::Text(t) => config::add_check(&t).is_ok(),
                                NewCheck::Table(t) => config::add_check_table(t).is_ok(),
                            };
                            if added {
                                self.cfg = config::load();
                                state::log("INFO", format!("Watching {name}"));
                                watching = " argus watches it now; Unwatch stops that.".into();
                            }
                        }
                        Some(WatchNext::Remove(check)) if config::remove_check(&check).unwrap_or(false) => {
                            self.cfg = config::load();
                        }
                        _ => {}
                    }
                    // What the boot options Check found, shown instead of a bare "done" and kept for its row.
                    let boot_said = r
                        .as_ref()
                        .ok()
                        .filter(|_| id == "harmful-boot")
                        .map(|out| out.lines().map(str::trim).filter(|l| l.starts_with("None of") || l.starts_with("Removed")).collect::<Vec<_>>().join(" "))
                        .filter(|s| !s.is_empty());
                    // The tweak's own "Takes effect ..." sentence, so the result says when as well as that it's done.
                    let when =
                        id.strip_prefix("tweak-apply-").or_else(|| id.strip_prefix("tweak-undo-")).and_then(optimize::find).and_then(optimize::timing).map(|w| format!(" {w}")).unwrap_or_default();
                    let when = if id.starts_with("feature-") && r.as_ref().is_ok_and(|o| o.lines().any(|l| l == features::RESTART)) { format!("{when} Restart Windows to finish.") } else { when };
                    self.say(match r {
                        Ok(out) => match out.lines().find(|l| l.starts_with(optimize::NO_RESTORE_POINT)) {
                            Some(l) => format!("{name}: done, but {}.{when}{watching}", l.trim_end_matches('.').replacen("No restore point was made", "no restore point was made", 1)),
                            None => format!("{name}: done.{when}{watching}"),
                        },
                        Err(e) => format!("{name}: failed. {}", e.trim_start_matches("FAILED: ")),
                    });
                    if let Some(said) = boot_said {
                        let _ = state::update(|s| s.boot_checked = Some((Time::now(), said.clone())));
                        self.reload_state();
                        self.say(format!("{name}: {said}"));
                    }
                    self.tweak_states = None;
                    self.harmful = None;
                    self.startup = None;
                    if id.starts_with("task-") {
                        self.scan_tasks(ctx);
                    }
                    if id.starts_with("feature-") {
                        self.features = None;
                    }
                }
                After::Activity => match r {
                    Ok(text) => {
                        let lines: Vec<String> = text.lines().map(str::to_string).collect();
                        let found = activity::parse(&lines);
                        self.say(format!(
                            "Read {} unlock{} and failed sign-in{} from the Security log.",
                            found.len(),
                            if found.len() == 1 { "" } else { "s" },
                            if found.len() == 1 { "" } else { "s" }
                        ));
                        self.activity_admin = Some(found);
                    }
                    Err(e) => self.say(format!("Couldn't read the Security log: {}", e.trim_start_matches("FAILED: "))),
                },
                After::RefreshMaint => {
                    let ok = r.is_ok();
                    if id.starts_with("dns-") {
                        self.say(match &r {
                            Ok(_) => format!("{name}: done."),
                            Err(e) => format!("{name}: failed. {}", e.trim_start_matches("FAILED: ")),
                        });
                        self.dns_job = Some(spawn_job(ctx, dns::list));
                    }
                    if id.starts_with("winget-") {
                        self.say(match &r {
                            Ok(_) => format!("{name}: done."),
                            Err(e) => format!("{name}: failed. {}", e.trim_start_matches("FAILED: ")),
                        });
                        if self.app_updates_job.is_none() {
                            self.app_updates_job = Some(spawn_job(ctx, winget::list));
                        }
                    }
                    if id == "reset-updates" {
                        self.say(match &r {
                            Ok(out) => format!(
                                "{name}: done, old folders {}. Check for updates in Settings now.",
                                out.lines().rev().find_map(|l| l.strip_prefix("set aside ")).map(|w| format!("kept {w}")).unwrap_or_else(|| "kept".into())
                            ),
                            Err(e) => format!("{name}: {}", e.trim_start_matches("FAILED: ")),
                        });
                    }
                    if id == "repair-windows" {
                        self.say(match &r {
                            Ok(out) => format!("{name}: {}", maint::repair_result(out)),
                            Err(e) => format!("{name}: failed. {}", e.trim_start_matches("FAILED: ")),
                        });
                    }
                    if id.starts_with("temp-") {
                        self.say(match &r {
                            Ok(out) if id == "temp-dumps" || id == "temp-reports" || id == "temp-update-bak" => {
                                format!("{name}: {}.", out.lines().rev().find(|l| l.starts_with("moved")).unwrap_or("done"))
                            }
                            Ok(out) => format!("{name}: {}. Files in use or changed in the last day were kept.", out.lines().rev().find(|l| l.starts_with("freed")).unwrap_or("done")),
                            Err(e) => format!("{name}: failed. {}", e.trim_start_matches("FAILED: ")),
                        });
                        self.temp_job = Some(spawn_job(ctx, || Ok(temp::sizes())));
                    }
                    if id.starts_with("uninstall-") {
                        let text = match &r {
                            Ok(out) => format!("{}.", out.lines().rev().find(|l| l.starts_with("removed")).map(|l| l.replacen("removed", "Removed", 1)).unwrap_or_else(|| format!("{name}: done"))),
                            Err(e) => format!("{name}: failed. {}", e.trim_start_matches("FAILED: ")),
                        };
                        self.toast(Some("uninstall"), text, failed, None);
                        if let Some(p) = self.uninstalling.take().filter(|p| r.is_ok() && p.id() == id) {
                            self.find_traces(ctx, p);
                        }
                        self.scan_programs(ctx);
                    }
                    if id == "remove-traces" || id == "restore-traces" {
                        let text = match (&r, id == "remove-traces") {
                            (Ok(out), true) if out.contains("Windows finishes deleting it after a restart") => {
                                format!("{name}: done. A service that was still in use goes when Windows restarts. Put back restores it all from the backup.")
                            }
                            (Ok(_), true) => format!("{name}: done. Put back restores it all from the backup."),
                            (Ok(_), false) => format!("{name}: done."),
                            (Err(e), _) => format!("{name}: {}", e.trim_start_matches("FAILED: ")),
                        };
                        self.toast(Some("traces"), text, failed, None);
                        if id == "restore-traces" && r.is_ok() {
                            self.traces_removed = None;
                        }
                        // Even a removal that partly failed can be put back, as far as it got.
                        if let Some((dir, admin)) = self.traces_removing.take().filter(|(d, _)| id == "remove-traces" && d.join("removed.json").exists()) {
                            self.traces_removed = Some((dir, admin));
                        }
                        if self.left_behind_from == "portable" {
                            self.scan_portable(ctx);
                        } else if let Some((p, _)) = self.left_behind.clone() {
                            let kept = self.traces_removed.clone();
                            self.find_traces(ctx, p);
                            self.traces_removed = kept;
                        }
                    }
                    if id == "remove-apps" {
                        let n = self.removing.len();
                        let text = match &r {
                            Ok(_) => format!("Removed {n} app{}.", if n == 1 { "" } else { "s" }),
                            Err(e) => format!("{name}: failed. {}", e.trim_start_matches("FAILED: ")),
                        };
                        self.toast(Some("remove-apps"), text, failed, None);
                        self.remove_pick.clear();
                        self.scan_store_apps(ctx);
                    }
                    let gone = r.as_ref().err().is_some_and(|e| e.contains("not in the Recycle Bin"));
                    if let Some(p) = id.strip_prefix("leftover-") {
                        if ok {
                            let p = p.to_string();
                            let _ = state::update(|s| {
                                s.deleted_leftovers.retain(|d| *d != p);
                                s.deleted_leftovers.insert(0, p.clone());
                                s.deleted_leftovers.truncate(30);
                            });
                        }
                        self.scan_leftovers(ctx);
                    }
                    if let Some(p) = id.strip_prefix("unrecycle-") {
                        if ok || gone {
                            let p = p.to_string();
                            let _ = state::update(|s| s.deleted_leftovers.retain(|d| *d != p));
                        }
                        self.reload_state();
                        if self.leftovers.is_some() {
                            self.scan_leftovers(ctx);
                        }
                    }
                    // The list goes into the System Restore section, not a toast.
                    if id == "restore-list" {
                        if let Ok(t) = &r {
                            self.restore_points = Some(restore_points(t));
                            self.open_sections.insert("restore".into());
                            self.refresh_info(ctx);
                            continue;
                        }
                    }
                    if id == "restore-create" && r.is_ok() {
                        // A new point makes the list out of date until it's read again.
                        self.restore_points = None;
                    }
                    // The actions above wrote their own toast; the rest say their script's last line.
                    if !(id.starts_with("winget-") || id.starts_with("temp-") || id == "remove-apps") {
                        self.say(match r {
                            Ok(t) => format!("{name}: {}", t.lines().skip(1).filter(|l| !l.trim().is_empty()).last().unwrap_or("done").trim()),
                            Err(e) => format!("{name}: failed. {}", e.trim_start_matches("FAILED: ")),
                        });
                    }
                    self.refresh_info(ctx);
                }
            }
            // The toast it just wrote knows whether it worked, rather than guessing from its words, and
            // carries the script's output when there's more of it than the one-line result.
            if let Some(t) = self.toasts.iter_mut().rev().find(|t| t.id > seq_before) {
                t.failed = failed;
                if lines.len() > 1 && !matches!(after, After::Activity) {
                    t.lines = lines;
                }
            }
        }
        if let Some(rx) = &self.info_job {
            if let Ok(r) = rx.try_recv() {
                self.info = Some(r);
                self.info_job = None;
            }
        }
        if let Some(rx) = &self.temp_job {
            if let Ok(r) = rx.try_recv() {
                self.temp_sizes = r.ok();
                self.temp_job = None;
            }
        }
        if let Some(rx) = &self.dns_job {
            if let Ok(r) = rx.try_recv() {
                self.dns_job = None;
                self.dns = Some(r);
            }
        }
        if let Some(rx) = &self.features_job {
            if let Ok(r) = rx.try_recv() {
                self.features_job = None;
                self.features = Some(r);
            }
        }
        if let Some(rx) = &self.task_list_job {
            if let Ok(r) = rx.try_recv() {
                self.task_list_job = None;
                self.task_list = Some(r);
            }
        }
        if let Some(rx) = &self.store_apps_job {
            if let Ok(r) = rx.try_recv() {
                self.store_apps_job = None;
                if let (Ok(now), false) = (&r, self.removing.is_empty()) {
                    let gone: Vec<String> = self.removing.drain(..).filter(|n| !now.iter().any(|i| i.eq_ignore_ascii_case(n))).collect();
                    if !gone.is_empty() {
                        let parts: Vec<String> = gone.iter().map(|n| config::name_pattern(n)).collect();
                        match config::watch_removed_apps(&parts) {
                            Ok(()) => {
                                state::log("INFO", format!("Watching removed apps: {}", gone.join(", ")));
                                self.cfg = config::load();
                                // An app you once stopped watching is watched again now, however its old entry was written.
                                let _ = state::update(|s| s.unwatched_apps.retain(|u| !gone.iter().any(|g| config::plain_part(u).eq_ignore_ascii_case(g))));
                                self.reload_state();
                            }
                            Err(e) => self.toast(Some("remove-apps"), format!("Apps removed, but argus couldn't watch for them coming back: {e}"), true, None),
                        }
                    }
                }
                self.store_apps = Some(r);
            }
        }
        if let Some(rx) = &self.app_updates_job {
            if let Ok(r) = rx.try_recv() {
                self.app_updates = Some(r);
                self.app_updates_job = None;
            }
        }
        if let Some(rx) = &self.export_job {
            if let Ok(r) = rx.try_recv() {
                self.export_job = None;
                match r {
                    Ok(Some(path)) => {
                        state::log("INFO", format!("Setup exported to {path}"));
                        self.say(format!("Setup saved to {path}."));
                    }
                    Ok(None) => {}
                    Err(e) => self.say(format!("Couldn't export the setup: {e}")),
                }
            }
        }
        if let Some(rx) = &self.import_job {
            if let Ok(r) = rx.try_recv() {
                self.import_job = None;
                match r {
                    Ok(Some(found)) => self.import_confirm = Some(found),
                    Ok(None) => {}
                    Err(e) => self.say(format!("Couldn't import the setup: {e}")),
                }
            }
        }
        if let Some(rx) = &self.drivers_job {
            if let Ok(r) = rx.try_recv() {
                self.drivers = r.ok();
                self.drivers_job = None;
            }
        }
        if let Some(rx) = &self.services_job {
            if let Ok(r) = rx.try_recv() {
                if let Some(a) = &mut self.add_check {
                    a.services = Some(r);
                }
                self.services_job = None;
            }
        }
        if let Some(rx) = &self.add_store_job {
            if let Ok(r) = rx.try_recv() {
                if let Some(a) = &mut self.add_check {
                    a.store_apps = Some(r.map(|mut v| {
                        v.sort_by_key(|n| n.to_lowercase());
                        v
                    }));
                }
                self.add_store_job = None;
            }
        }
        if let Some(rx) = &self.tasks_job {
            if let Ok(r) = rx.try_recv() {
                if let Some(a) = &mut self.add_check {
                    a.tasks = Some(r);
                }
                self.tasks_job = None;
            }
        }
        if let Some(rx) = &self.apps_job {
            if let Ok(r) = rx.try_recv() {
                self.apps = Some(r);
                self.apps_job = None;
            }
        }
        if let Some(rx) = &self.gpu_pick_job {
            if let Ok(r) = rx.try_recv() {
                self.gpu_pick_job = None;
                match r {
                    Ok(p) => self.gpu_picked = p,
                    Err(e) => self.say(format!("Couldn't open the file picker: {e}")),
                }
            }
        }
        if let Some(rx) = &self.update_job {
            if let Ok(r) = rx.try_recv() {
                self.update = Some(r);
                self.update_job = None;
            }
        }
        if let Some(rx) = &self.activity_job {
            if let Ok(r) = rx.try_recv() {
                self.activity = Some(r);
                self.activity_job = None;
            }
        }
        if let Some(rx) = &self.leftovers_job {
            if let Ok(r) = rx.try_recv() {
                self.leftovers = r.ok();
                self.leftovers_job = None;
            }
        }
        if let Some(rx) = &self.programs_job {
            if let Ok(r) = rx.try_recv() {
                self.programs = r.ok();
                self.programs_job = None;
            }
        }
        if let Some(rx) = &self.portable_job {
            if let Ok(r) = rx.try_recv() {
                let list = r.unwrap_or_default();
                // A portable program under review gets what's left of it now.
                if let (Some((p, found)), "portable") = (&mut self.left_behind, self.left_behind_from) {
                    let now = list.iter().find(|g| portable::key(g) == p.key);
                    self.left_behind_running = now.is_some_and(|g| g.running);
                    let t = now.map(|g| g.traces.clone()).unwrap_or_default();
                    self.trace_pick = t.iter().map(trace_key).collect();
                    *found = Some(t);
                }
                self.portable = Some(list);
                self.portable_job = None;
            }
        }
        if let Some(rx) = &self.traces_job {
            if let Ok(r) = rx.try_recv() {
                if let Some((_, found)) = &mut self.left_behind {
                    let list = r.unwrap_or_default();
                    self.trace_pick = list.iter().map(trace_key).collect();
                    *found = Some(list);
                }
                self.traces_job = None;
            }
        }
        if let Some(rx) = &self.hardware_job {
            if let Ok(r) = rx.try_recv() {
                self.hardware = Some(r);
                self.hardware_job = None;
            }
        }

        if self.last_reload.elapsed() > Duration::from_secs(2) {
            self.last_reload = Instant::now();
            if state::modified_time() != self.st_mtime {
                self.reload_state();
            }
        }
        ctx.request_repaint_after(Duration::from_secs(2));
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        // In a short window the items shrink, down to a size that's still easy to click, so all nine
        // stay above Check now.
        let tight = ui.available_height() < 9.0 * 36.0 + 60.0;
        ui.add_space(if tight { 0.0 } else { 4.0 });
        let item_h = ((ui.available_height() - 60.0) / 9.0).clamp(28.0, 36.0);
        let nf = self.st.counts().2;
        for (t, glyph) in [
            (Tab::Home, icon::HOME),
            (Tab::Checks, icon::CHECKS),
            (Tab::Findings, icon::FINDINGS),
            (Tab::Apps, icon::APPS),
            (Tab::System, icon::SYSTEM),
            (Tab::Activity, icon::ACTIVITY),
            (Tab::Tweaks, icon::TWEAKS),
            (Tab::Log, icon::LOG),
            (Tab::Settings, icon::SETTINGS),
        ] {
            let badge = (t == Tab::Findings && nf > 0).then(|| nf.to_string());
            if nav_item(ui, self.tab == t, glyph, t.title(), badge.as_deref(), item_h) {
                // Opening System reads Defender, drivers and hardware errors again, so they're current.
                if t == Tab::System && self.tab != Tab::System {
                    self.refresh_info(ui.ctx());
                }
                self.tab = t;
            }
        }
        // Below the nav when there's room; in a short window only Check now, so nothing overlaps.
        let roomy = ui.available_height() > 150.0;
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(6.0);
            let w = ui.available_width() - 20.0;
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                if self.running.is_some() {
                    ui.add_sized(Vec2::new(w, 30.0), egui::Label::new(RichText::new("Checking…").color(dim())));
                } else if ui.add_sized(Vec2::new(w, 30.0), flat_button("Check now", false)).clicked() {
                    let ctx = ui.ctx().clone();
                    self.start_check(&ctx);
                }
            });
            if !roomy {
                return;
            }
            ui.add_space(12.0);
            let (ch, cc, _) = self.st.counts();
            let problems = ch + cc;
            let last = self.st.last_run.map(|t| t.format("%H:%M")).unwrap_or_else(|| "never".into());
            let next = match (state::SingleInstance::is_running(tray::TRAY_MUTEX), self.st.next_run) {
                (true, Some(n)) => format!("Next {}", n.format("%H:%M")),
                (true, None) => "Next check not set".into(),
                (false, _) => "Tray app closed: no automatic checks".into(),
            };
            for text in [next, format!("Checked {last}")] {
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(dim())).wrap());
                });
            }
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                let (color, text) = if problems > 0 { (signal(), format!("{problems} problem{}", if problems == 1 { "" } else { "s" })) } else { (ok(), "All clear".into()) };
                ui.painter().rect_filled(dot.shrink(1.0), CornerRadius::ZERO, color);
                ui.label(RichText::new(text).size(12.5).color(color));
            });
        });
    }

    fn overview_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.info.is_none() || self.hardware.is_none() {
            self.refresh_info(&ctx);
        }
        if self.startup.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(30)) {
            self.startup = Some((Instant::now(), startup::list()));
        }
        let now = Time::now();
        let mut go: Option<Tab> = None;
        let mut want: Option<Pending> = None;
        let mut mute: Option<(String, String)> = None;
        let total = self.cfg.as_ref().map(|c| c.checks.len()).unwrap_or(0);

        // The checks that need attention, each named, so the headline says what's wrong.
        let problems: Vec<(Check, state::CheckResult)> = self
            .cfg
            .as_ref()
            .map(|c| c.checks.iter().filter(|c| !self.st.is_muted(&c.id)).filter_map(|c| self.st.result(&c.id).filter(|r| r.status != Status::Ok).map(|r| (c.clone(), r.clone()))).collect())
            .unwrap_or_default();
        let (headline, color) = match (self.st.last_run, problems.len()) {
            (None, _) => ("Not checked yet.".to_string(), fg()),
            (_, 0) => ("All clear.".to_string(), fg()),
            (_, n) => (format!("{n} problem{}.", if n == 1 { "" } else { "s" }), signal()),
        };
        ui.label(RichText::new(headline).font(semibold(52.0)).color(color));
        ui.add_space(6.0);
        if problems.is_empty() {
            let line = if self.st.last_run.is_some() { format!("All {total} checks are as you set them.") } else { format!("{total} checks will run shortly.") };
            ui.label(RichText::new(line).size(15.0).color(fg()));
        }
        let busy = self.actions.iter().any(|a| a.after == After::Recheck) || self.running.is_some();
        // Fixed columns, so the buttons line up whatever the length of each problem's text.
        let w = ui.available_width();
        let action_w = 150.0;
        let name_w = ((w - action_w) * 0.45).clamp(160.0, 360.0);
        for (c, r) in problems.iter().take(3) {
            ui.allocate_ui_with_layout(Vec2::new(w, 34.0), Layout::left_to_right(Align::Center), |ui| {
                fixed(ui, name_w, |ui| {
                    ui.add(egui::Label::new(RichText::new(&c.name).size(15.0).color(fg())).truncate());
                });
                fixed(ui, (w - action_w - name_w - 2.0 * ui.spacing().item_spacing.x).max(60.0), |ui| {
                    ui.add(egui::Label::new(RichText::new(&r.detail).color(dim())).truncate());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if text_button(ui, "Mute").clicked() {
                        mute = Some((c.id.clone(), c.name.clone()));
                    }
                    ui.add_space(8.0);
                    if r.status == Status::Changed {
                        if let Some(plan) = fix::plan(c, r) {
                            if ui.add_enabled(!busy, flat_button("Fix", false)).on_hover_text(&plan.summary).clicked() {
                                want = Some(Pending { id: c.id.clone(), name: c.name.clone(), kind: "FIX", plan, wait_minutes: 10, after: After::Recheck });
                            }
                        }
                    }
                });
            });
        }
        if problems.len() > 3 && bordered_button(ui, &format!("and {} more", problems.len() - 3)).clicked() {
            go = Some(Tab::Checks);
        }

        ui.add_space(28.0);
        ui.horizontal(|ui| {
            heading_info(
                ui,
                "Check runs",
                "One tick per hour of the last 7 days: short and faint when no check ran, tall and in the warning colour when a check found a problem. Hover a tick for its hour.",
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new("last 7 days").size(12.0).color(faint()));
            });
        });
        timeline(ui, &self.st.runs, now);

        ui.add_space(24.0);
        let nf = self.st.counts().2;
        let latest = self.st.findings.iter().find(|f| !f.dismissed).map(|f| f.text.split(", runs ").next().unwrap_or(&f.text).to_string());
        let p = maint::pause();
        let defender = self.info.as_ref().and_then(|i| i.as_ref().ok()).and_then(|i| i.defender.clone());
        let disk = checks::disk_space("C:");
        let starting: Vec<String> = self.startup.as_ref().map(|(_, l)| l.iter().filter(|e| e.enabled).map(|e| e.label().to_string()).collect()).unwrap_or_default();
        let off = self.startup.as_ref().map(|(_, l)| l.iter().filter(|e| !e.enabled).count()).unwrap_or(0);
        let s = &self.st.settings;
        let plugged = !crate::game::on_battery();
        let turbo = optimize::find("battery-turbo").map(|t| optimize::state(t) == optimize::State::On).unwrap_or(false);
        let healthy = self.st.disk_health.values().filter(|h| h.eq_ignore_ascii_case("healthy")).count();
        let disks = self.st.disk_health.len();
        let hw = match &self.hardware {
            Some(Ok(t)) => maint::hardware_summary(t, self.st.last_run, true),
            _ => String::new(),
        };
        let figs = [
            Fig {
                value: nf.to_string(),
                unit: "",
                label: if nf == 1 { "new finding" } else { "new findings" }.into(),
                note: latest.unwrap_or_else(|| "nothing new".into()),
                bad: false,
                good: false,
                tab: Tab::Findings,
            },
            match (p.active(), p.end) {
                (true, Some(end)) => {
                    let left = (end - now).num_days().max(0);
                    Fig {
                        value: left.to_string(),
                        unit: if left == 1 { "day" } else { "days" },
                        label: "updates stay paused".into(),
                        note: format!("until {}", end.format("%d %b")),
                        bad: left <= 3,
                        good: false,
                        tab: Tab::System,
                    }
                }
                _ => Fig { value: "Off".into(), unit: "", label: "update pause".into(), note: maint::install_mode(), bad: false, good: false, tab: Tab::System },
            },
            match &defender {
                Some(d) if !d.rtp => Fig { value: "Off".into(), unit: "", label: "Defender".into(), note: "real-time protection is off".into(), bad: true, good: false, tab: Tab::System },
                Some(d) => Fig {
                    value: "On".into(),
                    unit: "",
                    label: "Defender".into(),
                    note: d.quick.map(|t| format!("quick scan {}", short_ago(now, t))).unwrap_or_else(|| "no scan yet".into()),
                    bad: false,
                    good: true,
                    tab: Tab::System,
                },
                None => Fig { value: "…".into(), unit: "", label: "Defender".into(), note: "reading".into(), bad: false, good: false, tab: Tab::System },
            },
            match disk {
                Some((free, total)) => {
                    let gb = |b: u64| b / 1024u64.pow(3);
                    Fig { value: gb(free).to_string(), unit: "GB", label: "free on C:".into(), note: format!("of {} GB", gb(total)), bad: free < 20 * 1024u64.pow(3), good: false, tab: Tab::System }
                }
                None => Fig { value: "?".into(), unit: "", label: "free on C:".into(), note: "can't read the drive".into(), bad: false, good: false, tab: Tab::System },
            },
            Fig {
                value: starting.len().to_string(),
                unit: "",
                label: "start with Windows".into(),
                note: match starting.len() {
                    0 => format!("{off} turned off"),
                    1..=3 => starting.join(", "),
                    n => format!("{} and {} more", starting[..2].join(", "), n - 2),
                },
                bad: false,
                good: false,
                tab: Tab::Apps,
            },
            match crate::gpu::chips() {
                // One chip does everything, so plugged in or not there's nothing to switch to.
                crate::gpu::Chips::One(name) => Fig { value: "1".into(), unit: "", label: "graphics chip".into(), note: name.clone(), bad: false, good: false, tab: Tab::Settings },
                _ => Fig {
                    value: if plugged { "dGPU" } else { "iGPU" }.into(),
                    unit: "",
                    label: if plugged { "graphics, plugged in" } else { "graphics, on battery" }.into(),
                    note: match s.gpu_by_power.len() {
                        0 => "no apps set by power source".into(),
                        n => format!("{n} app{} set by power source", if n == 1 { "" } else { "s" }),
                    },
                    bad: false,
                    good: false,
                    tab: Tab::Settings,
                },
            },
            Fig {
                value: if turbo { "Off" } else { "On" }.into(),
                unit: "",
                label: "turbo on battery".into(),
                note: if awake::wanted(s, now) == awake::Want::Off { "Keep awake off".into() } else { "Keep awake on".into() },
                bad: false,
                good: false,
                tab: Tab::Tweaks,
            },
            Fig {
                value: healthy.to_string(),
                unit: if disks > 0 && healthy == disks { "healthy" } else { "" },
                label: if disks == 1 { "disk" } else { "disks" }.into(),
                note: hw,
                bad: disks > 0 && healthy < disks,
                good: disks > 0 && healthy == disks,
                tab: Tab::System,
            },
        ];
        for row in figs.chunks(4) {
            ui.columns(4, |cols| {
                for (col, f) in cols.iter_mut().zip(row) {
                    if figure(col, f) {
                        go = Some(f.tab);
                    }
                }
            });
            ui.add_space(14.0);
        }

        if let Some((id, name)) = mute {
            self.set_muted(&id, true, &name);
        }
        if want.is_some() {
            self.pending = want;
        }
        if let Some(t) = go {
            self.tab = t;
        }
    }

    fn checks_page(&mut self, ui: &mut egui::Ui) {
        let cfg = match self.cfg.clone() {
            Ok(c) => {
                self.last_good = None;
                c
            }
            Err(e) => {
                self.broken_checks(ui, &e);
                return;
            }
        };
        let busy = self.actions.iter().any(|a| a.after == After::Recheck) || self.running.is_some();
        let mut mute_toggle: Option<(String, bool, String)> = None;
        let mut want_fix: Option<Pending> = None;
        let mut accept: Option<Check> = None;

        let problems: Vec<&Check> = cfg.checks.iter().filter(|c| !self.st.is_muted(&c.id) && self.st.result(&c.id).is_some_and(|r| r.status != Status::Ok)).collect();
        if !problems.is_empty() {
            let fixes: Vec<(String, fix::Plan)> = problems
                .iter()
                .filter_map(|c| {
                    let r = self.st.result(&c.id)?;
                    (r.status == Status::Changed).then(|| fix::plan(c, r)).flatten().map(|p| (c.name.clone(), p))
                })
                .collect();
            ui.horizontal(|ui| {
                group_heading(ui, "Needs attention");
                if let Some(plan) = fix::combine(&fixes) {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(!busy, flat_button("Fix all", true)).on_hover_text(&plan.summary).clicked() {
                            want_fix = Some(Pending { id: "fix-all".into(), name: "Fix all".into(), kind: "FIX", plan, wait_minutes: 15, after: After::Recheck });
                        }
                    });
                }
            });
            let action_w = 260.0;
            for c in problems {
                let r = self.st.result(&c.id).unwrap();
                let text_w = (ui.available_width() - action_w - ui.spacing().item_spacing.x).max(200.0);
                ui.horizontal_top(|ui| {
                    // The text keeps to its own column, so long text wraps instead of running under the buttons,
                    // which then centre on however tall the text turned out.
                    let text = ui.scope(|ui| {
                        fixed_top(ui, text_w, |ui| {
                            ui.label(RichText::new(&c.name).color(signal()));
                            let shown = short_list(&r.detail, 12);
                            let label = ui.add(egui::Label::new(RichText::new(&shown).color(fg())).wrap());
                            if shown != r.detail {
                                label.on_hover_text(&r.detail);
                            }
                            let mut sub = format!("since {}", r.since.format("%d %b %H:%M"));
                            if !c.note.is_empty() {
                                sub = format!("{sub}  ·  {}", c.note);
                            }
                            ui.add(egui::Label::new(RichText::new(sub).color(dim()).size(12.5)).wrap());
                        });
                    });
                    ui.allocate_ui_with_layout(Vec2::new(action_w, text.response.rect.height()), Layout::right_to_left(Align::Center), |ui| {
                        if text_button(ui, "Mute").clicked() {
                            mute_toggle = Some((c.id.clone(), true, c.name.clone()));
                        }
                        ui.add_space(8.0);
                        let comparable = matches!(c.kind, config::Kind::Registry { .. } | config::Kind::Service { .. } | config::Kind::KnownFolder { .. } | config::Kind::JsonFlag { .. });
                        if r.status == Status::Changed && comparable {
                            if text_button(ui, "Accept").on_hover_text("You changed it on purpose: the check expects the setting as it is now").clicked() {
                                accept = Some(c.clone());
                            }
                            ui.add_space(8.0);
                        }
                        if r.status == Status::Changed {
                            if let Some(plan) = fix::plan(c, r) {
                                if ui.add_enabled(!busy, flat_button("Fix", true)).on_hover_text(&plan.summary).clicked() {
                                    want_fix = Some(Pending { id: c.id.clone(), name: c.name.clone(), kind: "FIX", plan, wait_minutes: 10, after: After::Recheck });
                                }
                            }
                        }
                    });
                });
                ui.add_space(10.0);
            }
            ui.add_space(8.0);
        }

        if let Some(c) = accept {
            let msg = match checks::current_expected(&c.kind) {
                None => format!("Couldn't read {} now, so the check is unchanged.", c.name),
                Some((key, value)) => match config::backup_current().and_then(|_| config::set_check_field(&c.id, key, &value)) {
                    Ok(()) => {
                        let _ = state::update(|s| {
                            if let Some(r) = s.results.iter_mut().find(|r| r.id == c.id) {
                                r.status = Status::Ok;
                                r.detail = "as expected".into();
                                r.items.clear();
                                r.since = Time::now();
                            }
                        });
                        self.reload_state();
                        self.cfg = config::load();
                        state::log("INFO", format!("Accepted the new value of {}: {value}", c.name));
                        format!("{} now expects {value}.", c.name)
                    }
                    Err(e) => format!("Couldn't update the check: {e}"),
                },
            };
            self.say(msg);
        }

        ui.horizontal(|ui| {
            filter_box(ui, &mut self.search, "Filter checks…");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(flat_button("Add check", false)).clicked() {
                    self.add_check = Some(AddCheck { start: "Disabled".into(), drive: "C:".into(), min_gb: "20".into(), ..Default::default() });
                }
            });
        });
        separator(ui);

        let q = self.search.to_lowercase();
        let removed: Vec<(String, state::RemovedCheck)> =
            self.st.removed_checks.iter().map(|r| (removed_group(&r.toml), r.clone())).filter(|(_, r)| q.is_empty() || r.name.to_lowercase().contains(&q)).collect();
        let mut groups: Vec<String> = vec![];
        for g in cfg.checks.iter().map(|c| c.group.clone()).chain(removed.iter().map(|(g, _)| g.clone())) {
            if !groups.contains(&g) {
                groups.push(g);
            }
        }
        let (mut add_back, mut forget): (Option<state::RemovedCheck>, Option<state::RemovedCheck>) = (None, None);
        for g in &groups {
            let g = g.as_str();
            let gone: Vec<&state::RemovedCheck> = removed.iter().filter(|(rg, _)| rg == g).map(|(_, r)| r).collect();
            let items: Vec<&Check> =
                cfg.checks.iter().filter(|c| c.group == g).filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q) || c.kind.describe().to_lowercase().contains(&q)).collect();
            if items.is_empty() && gone.is_empty() {
                continue;
            }
            let fine = items.iter().all(|c| !self.st.is_muted(&c.id) && self.st.result(&c.id).is_some_and(|r| r.status == Status::Ok));
            // Rows sit 8 px in on both sides, like the group's heading and every other section's contents.
            let full_w = ui.available_width();
            let w = full_w - 16.0;
            // Tweaks' watch checks are written to the "optimize" group, from before the section was renamed.
            let mut title = if g.eq_ignore_ascii_case("optimize") { "Tweaks".to_string() } else { g.to_string() };
            if let Some(f) = title.get_mut(..1) {
                f.make_ascii_uppercase();
            }
            if fine && q.is_empty() {
                let summary = if gone.is_empty() { format!("{} fine", items.len()) } else { format!("{} fine  ·  {} removed", items.len(), gone.len()) };
                let (open, _) = section_row(ui, &mut self.open_groups, g, &title, &summary, dim(), None);
                if !open {
                    continue;
                }
            } else {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new(&title).font(semibold(14.5)).color(fg()));
                });
                ui.add_space(4.0);
            }
            for c in items {
                let res = self.st.result(&c.id);
                let muted = self.st.is_muted(&c.id);
                let (status, status_col) = match (muted, res.map(|r| r.status)) {
                    (true, _) => ("muted", fg()),
                    (_, None) => ("pending", dim()),
                    (_, Some(Status::Ok)) => ("ok", dim()),
                    (_, Some(Status::Changed)) => ("changed", signal()),
                    (_, Some(Status::CantCheck)) => ("can't check", signal()),
                };
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(full_w, ROW_H), Sense::hover());
                let rect = rect.shrink2(Vec2::new(8.0, 0.0));
                // Not resp.hovered(): that turns false over the Mute button itself, which then disappears mid-click.
                let hovered = ui.rect_contains_pointer(rect);
                if hovered {
                    row_highlight(ui, rect);
                }
                // A child UI drawn into the row's already-reserved rect, so the row isn't laid out twice.
                let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                let name_w = (w * 0.42).max(200.0);
                let detail_w = (w - name_w - 240.0).max(80.0);
                fixed(&mut row, name_w, |ui| {
                    ui.add(egui::Label::new(RichText::new(&c.name).color(if muted { dim() } else { fg() })).truncate());
                });
                fixed(&mut row, detail_w, |ui| {
                    let detail = res.map(|r| r.detail.as_str()).filter(|d| *d != "as expected").unwrap_or("");
                    ui.add(egui::Label::new(RichText::new(detail).color(dim())).truncate());
                });
                row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(status).color(status_col));
                    if hovered || muted {
                        ui.add_space(12.0);
                        if text_button(ui, if muted { "Unmute" } else { "Mute" }).clicked() {
                            mute_toggle = Some((c.id.clone(), !muted, c.name.clone()));
                        }
                    }
                    if hovered {
                        ui.add_space(12.0);
                        if text_button(ui, "Remove").clicked() {
                            self.remove_confirm = Some((c.id.clone(), c.name.clone()));
                        }
                        ui.add_space(12.0);
                        if text_button(ui, "Edit").clicked() {
                            self.edit_check = Some(EditCheck {
                                id: c.id.clone(),
                                kind: c.kind.clone(),
                                name: c.name.clone(),
                                group: c.group.clone(),
                                note: c.note.clone(),
                                target: c.kind.target().map(|(_, v)| v).unwrap_or_default(),
                                fix: c.fix.clone().unwrap_or_default(),
                                fix_admin: c.fix_admin.unwrap_or(true),
                                error: None,
                            });
                        }
                    }
                });
                let mut tip = c.kind.describe();
                if !c.note.is_empty() {
                    tip = format!("{tip}\n\n{}", c.note);
                }
                resp.on_hover_text(tip);
            }
            for r in gone {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(full_w, ROW_H), Sense::hover());
                let rect = rect.shrink2(Vec2::new(8.0, 0.0));
                let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                let name_w = (w * 0.42).max(200.0);
                fixed(&mut row, name_w, |ui| {
                    ui.add(egui::Label::new(RichText::new(&r.name).color(dim()).strikethrough()).truncate()).on_hover_text(&r.toml);
                });
                row.label(RichText::new(r.time.format("removed %d %b %H:%M").to_string()).color(dim()).size(12.5));
                row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if text_button(ui, "Forget").on_hover_text("Stop showing it here").clicked() {
                        forget = Some(r.clone());
                    }
                    ui.add_space(12.0);
                    if text_button(ui, "Add back").clicked() {
                        add_back = Some(r.clone());
                    }
                });
            }
        }
        if let Some(r) = add_back {
            self.add_back(&r);
        }
        if let Some(r) = forget {
            let _ = state::update(|s| s.removed_checks.retain(|x| x.time != r.time || x.name != r.name));
            self.reload_state();
            self.say_with_undo(format!("Forgot {}.", r.name), Undo::Unforget(r));
        }
        if let Some((id, m, name)) = mute_toggle {
            self.set_muted(&id, m, &name);
        }
        if want_fix.is_some() {
            self.pending = want_fix;
        }
    }

    fn maintenance_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.info.is_none() || self.drivers.is_none() || self.hardware.is_none() {
            self.refresh_info(&ctx);
        }
        let now = Time::now();
        let mut want: Option<Pending> = None;
        let script = |id: &str, name: &str, script: String, admin: bool, wait: u32| Pending {
            id: id.into(),
            name: name.into(),
            kind: "MAINT",
            plan: fix::Plan { summary: String::new(), action: fix::Action::Script { script, admin } },
            wait_minutes: wait,
            after: After::RefreshMaint,
        };

        let defender = self.info.as_ref().and_then(|i| i.as_ref().ok()).and_then(|i| i.defender.clone());
        let (summary, color) = match (&self.info, &defender) {
            (None, _) => ("reading…".to_string(), dim()),
            (Some(Err(e)), _) => (e.clone(), signal()),
            (_, Some(d)) if !d.rtp => ("real-time protection is off".to_string(), signal()),
            (_, Some(d)) => (format!("On  ·  quick scan {}", d.quick.map(|t| short_ago(now, t)).unwrap_or_else(|| "never".into())), ok()),
            (_, None) => ("can't read Defender".to_string(), signal()),
        };
        let quick_running = self.is_running("scan-quick");
        let (open, act) = section_row(ui, &mut self.open_sections, "defender", "Defender", &summary, color, Some(if quick_running { "scanning…" } else { "Quick scan" }));
        if act {
            let mut p = script("scan-quick", "Quick scan", maint::quick_scan_script(), false, 60);
            p.plan.summary = "Defender checks the places threats usually hide, such as running programs and startup entries.".into();
            want = Some(p);
        }
        if open {
            section_body(ui, |ui| {
                match (&self.info, &defender) {
                    (Some(Ok(_)), Some(d)) => {
                        let age = |t: &Option<Time>| t.map(|t| ago(now, t)).unwrap_or_else(|| "never".into());
                        let sig_old = d.sig_updated.is_none_or(|t| (now - t).num_days() >= 3);
                        kv(ui, "Real-time protection", if d.rtp { "on" } else { "off" }, !d.rtp);
                        let when = |t: &Option<Time>| t.map(|t| t.format("%d %b %H:%M")).unwrap_or_else(|| "unknown".into());
                        let defs = match d.sig_installed {
                            Some(_) => format!("{}  ·  published {}  ·  installed {}", d.sig_version, when(&d.sig_updated), when(&d.sig_installed)),
                            None => format!("{}  ·  published {}", d.sig_version, age(&d.sig_updated)),
                        };
                        kv(ui, "Virus definitions", &defs, sig_old);
                        kv(ui, "Last quick scan", &age(&d.quick), false);
                        kv(ui, "Last full scan", &age(&d.full), false);
                        kv(ui, "Detections in history", &d.detections.to_string(), false);
                    }
                    (Some(Ok(info)), None) => {
                        ui.label(RichText::new(format!("Can't read Defender: {}", info.defender_error.as_deref().unwrap_or("unknown error"))).color(signal()));
                    }
                    _ => {}
                }
                let running: Vec<bool> = ["scan-full", "defs"].iter().map(|id| self.is_running(id)).collect();
                setting_row(ui, "Scan and update", "Scans run as you and keep going if this window is closed. A full scan takes a while and slows the PC a little.", |ui| {
                    // Laid out from the right, so the last is added first.
                    for (i, (id, label, s, wait, what)) in [
                        ("scan-full", "Full scan", maint::full_scan_script(), 600, "Defender checks every file on every drive. It takes a while and slows the PC a little meanwhile."),
                        ("defs", "Update definitions", maint::definitions_script(), 30, "Downloads Defender's latest list of known threats now, instead of waiting for Windows to do it on its own."),
                    ]
                    .into_iter()
                    .enumerate()
                    .rev()
                    {
                        if running[i] {
                            busy_note(ui, if id == "defs" { "updating…" } else { "scanning…" });
                        } else if ui.add(flat_button(label, false)).clicked() {
                            let mut p = script(id, label, s, false, wait);
                            p.plan.summary = what.into();
                            want = Some(p);
                        }
                        ui.add_space(8.0);
                    }
                });
            });
        }

        let p = maint::pause();
        let (summary, bad) = match (p.active(), p.end) {
            (true, Some(end)) => {
                let left = (end - now).num_days();
                (format!("Paused until {}  ·  {left} days left", end.format("%d %b")), left <= 3)
            }
            _ => ("Not paused".to_string(), false),
        };
        // Offered only when it would move the end later, so it can never shorten a pause.
        let new_end = now + Dur::days(maint::PAUSE_DAYS);
        let extends = p.would_extend(new_end, now);
        let pausing = self.is_running("pause-updates");
        let (open, act) = section_row(
            ui,
            &mut self.open_sections,
            "windows-update",
            "Windows Update",
            &summary,
            if bad { signal() } else { dim() },
            if pausing { Some("pausing…") } else { extends.then_some(if p.active() { "Extend pause" } else { "Pause 35 days" }) },
        );
        if act {
            self.pending = Some(Pending {
                id: "pause-updates".into(),
                name: if p.active() { format!("Extend the Windows Update pause to {}", new_end.format("%d %b %Y")) } else { format!("Pause Windows Update until {}", new_end.format("%d %b %Y")) },
                kind: "MAINT",
                plan: fix::Plan {
                    summary: format!(
                        "Pauses Windows Update from now until {}, {} days away, the longest Windows Settings offers. It writes the same pause values Windows Settings does. Windows updates, including security updates, wait until then or until you resume them in Windows Update.",
                        new_end.format("%d %b %Y %H:%M"),
                        maint::PAUSE_DAYS
                    ),
                    action: fix::Action::Script { script: maint::pause_script(), admin: true },
                },
                wait_minutes: 2,
                after: After::RefreshMaint,
            });
        }
        if open {
            section_body(ui, |ui| {
                toolbar(ui, "Resuming, or pausing for less, is done in Windows' own settings.", |ui| {
                    if bordered_button(ui, "Open Windows Update").clicked() {
                        let _ = std::process::Command::new("explorer.exe").arg("ms-settings:windowsupdate").spawn();
                    }
                });
                if let (Some(start), true) = (p.start, p.active()) {
                    kv(ui, "Paused since", &start.format("%d %b %Y").to_string(), false);
                }
                kv(ui, "Installing", &maint::install_mode(), false);
            });
        }

        let (running_list, running_create) = (self.is_running("restore-list"), self.is_running("restore-create"));
        let summary = match &self.restore_points {
            None => "Restore points let Windows go back to an earlier state".to_string(),
            Some(v) if v.is_empty() => "No restore points (System Restore may be off for C:)".to_string(),
            Some(v) => format!("{} restore point{}  ·  newest {}", v.len(), if v.len() == 1 { "" } else { "s" }, v[0].0),
        };
        let label = if self.restore_points.is_some() { "Read again" } else { "Show" };
        let (open, act) = section_row(ui, &mut self.open_sections, "restore", "System Restore", &summary, dim(), Some(if running_list { "reading…" } else { label }));
        if act {
            want = Some(restore_pending("restore-list", "Show restore points", RESTORE_LIST.into(), "Lists System Restore points, newest first. Windows only shows them to administrators."));
        }
        if open {
            section_body(ui, |ui| {
                setting_row(ui, "Restore points", "Listing and creating restore points needs admin. argus can make one before admin tweaks; restoring is done in Windows' own tool.", |ui| {
                    if ui.add(flat_button("Open System Restore", false)).on_hover_text("Windows' own tool for going back to a restore point").clicked() {
                        // rstrui needs admin, which a plain process start can't ask for; Explorer's launch shows the prompt.
                        let _ = std::process::Command::new("explorer.exe").arg(format!(r"{}\System32\rstrui.exe", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))).spawn();
                    }
                    ui.add_space(8.0);
                    if running_create {
                        busy_note(ui, "creating…");
                    } else if ui.add(flat_button("Create one now", false)).clicked() {
                        want = Some(restore_pending(
                            "restore-create",
                            "Create a restore point",
                            optimize::restore_point_script("argus: created on request"),
                            "Saves a System Restore point now. Windows makes at most one a day, so it may say one was made recently instead.",
                        ));
                    }
                });
                if let Some(points) = &self.restore_points {
                    ui.add_space(6.0);
                    for (when, what) in points {
                        list_row(ui, |row| {
                            fixed(row, 170.0, |ui| {
                                ui.label(RichText::new(when).color(dim()));
                            });
                            row.add(egui::Label::new(RichText::new(what).color(fg())).truncate());
                        });
                    }
                }
            });
        }

        let summary = match &self.hardware {
            Some(Ok(t)) => maint::hardware_summary(t, self.st.last_run, false),
            Some(Err(_)) => "can't read the event log".to_string(),
            None => "reading…".to_string(),
        };
        let (open, _) = section_row(ui, &mut self.open_sections, "hardware", "Hardware", &summary, dim(), None);
        if open {
            section_body(ui, |ui| {
                ui.label(RichText::new("Logged by Windows (Event Viewer > System, source WHEA-Logger). Corrected errors were fixed by the hardware itself. Each check adds new ones to Findings, with the part that reported it.").color(dim()).size(12.5));
            });
        }

        let gaming = maint::gaming();
        let short = |name: &'static str| {
            if name.starts_with("Hardware-accelerated") {
                "GPU scheduling"
            } else if name.starts_with("Xbox Game Bar") {
                "Game Bar button"
            } else {
                name
            }
        };
        let summary = gaming
            .iter()
            .map(|g| {
                format!(
                    "{} {}",
                    short(g.name),
                    match g.on {
                        Some(true) => "on",
                        Some(false) => "off",
                        None => "not set",
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("  ·  ");
        let (open, _) = section_row(ui, &mut self.open_sections, "gaming", "Gaming", &summary, dim(), None);
        if open {
            section_body(ui, |ui| {
                for g in gaming {
                    list_row(ui, |ui| {
                        fixed(ui, LABEL_W, |ui| {
                            ui.label(RichText::new(short(g.name)).color(dim())).on_hover_text(g.name);
                        });
                        fixed(ui, 60.0, |ui| {
                            ui.label(RichText::new(match g.on {
                                Some(true) => "on",
                                Some(false) => "off",
                                None => "not set",
                            }));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if text_button(ui, "Open settings").clicked() {
                                let _ = std::process::Command::new("explorer.exe").arg(g.page).spawn();
                            }
                        });
                    });
                }
                ui.label(RichText::new("Turning hardware-accelerated GPU scheduling on or off needs a restart.").color(dim()).size(12.5));
            });
        }

        if self.dns.is_none() && self.dns_job.is_none() {
            self.dns_job = Some(spawn_job(&ctx, dns::list));
        }
        let summary = match &self.dns {
            None => "reading…".to_string(),
            Some(Err(_)) => "couldn't read".to_string(),
            Some(Ok(l)) if l.is_empty() => "no network connected".to_string(),
            Some(Ok(l)) => {
                let a = &l[0];
                match (dns::provider_of(a), a.manual) {
                    (Some(p), _) => p.name.to_string(),
                    (None, true) => format!("set by hand  ·  {}", a.servers.join(", ")),
                    (None, false) => "automatic, from your router or network".to_string(),
                }
            }
        };
        let (open, _) = section_row(ui, &mut self.open_sections, "dns", "DNS", &summary, dim(), None);
        if open {
            let adapters: Vec<dns::Adapter> = self.dns.as_ref().and_then(|r| r.as_ref().ok()).cloned().unwrap_or_default();
            let busy = self.actions.iter().any(|a| a.id.starts_with("dns-"));
            section_body(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new("DNS turns names like example.com into addresses. Windows uses whatever your router or network hands out; a public provider can be faster or block harmful sites. A VPN may use its own, some hotel and airport Wi-Fi sign-in pages only work with automatic, and names on a work or school network stop working with a public one.")
                            .color(dim())
                            .size(12.5),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                for a in &adapters {
                    list_row(ui, |ui| {
                        fixed(ui, LABEL_W, |ui| {
                            ui.label(RichText::new(&a.name).color(fg()));
                        });
                        let how = if a.manual { "set by hand" } else { "automatic" };
                        ui.add(egui::Label::new(RichText::new(format!("{}  ·  {how}", if a.servers.is_empty() { "none".into() } else { a.servers.join(", ") })).color(dim())).truncate());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if text_button(ui, "Encrypted DNS")
                                .on_hover_text("Opens this connection's settings, where Windows lets you turn on encrypted DNS for Cloudflare, Google or Quad9")
                                .clicked()
                            {
                                let _ = std::process::Command::new("explorer.exe").arg(dns::settings_page(a)).spawn();
                            }
                        });
                    });
                }
                if adapters.is_empty() {
                    return;
                }
                ui.add_space(6.0);
                if busy {
                    busy_note(ui, "changing…");
                    return;
                }
                let names = adapters.iter().map(|a| a.name.clone()).collect::<Vec<_>>().join(", ");
                let manual_now: Vec<String> = adapters.iter().filter(|a| a.manual && dns::provider_of(a).is_none()).map(|a| format!("{} ({})", a.name, a.servers.join(", "))).collect();
                let before = if manual_now.is_empty() { String::new() } else { format!(" Servers set by hand now, which this replaces: {}.", manual_now.join("; ")) };
                for p in dns::PROVIDERS {
                    list_row(ui, |ui| {
                        fixed(ui, LABEL_W, |ui| {
                            ui.label(RichText::new(p.name).color(fg()));
                        });
                        ui.label(RichText::new(p.note).color(dim()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if text_button(ui, "Use").clicked() {
                                let mut pend = script(&format!("dns-{}", startup::slug(p.name)), &format!("Use {} DNS", p.name), dns::set_script(&adapters, Some(p.servers)), true, 3);
                                pend.plan.summary = format!("Sets {names} to {}'s DNS servers ({}). Back to automatic undoes it.{before}", p.name, p.servers.join(", "));
                                want = Some(pend);
                            }
                        });
                    });
                }
                if adapters.iter().any(|a| a.manual) && bordered_button(ui, "Back to automatic").clicked() {
                    let mut pend = script("dns-auto", "DNS back to automatic", dns::set_script(&adapters, None), true, 3);
                    pend.plan.summary = format!("Sets {names} back to the DNS servers your router or network hands out.{before}");
                    want = Some(pend);
                }
            });
        }

        let driver_count = self.drivers.as_ref().map(|d| d.len()).unwrap_or(0);
        let summary = if self.drivers.is_some() { format!("{driver_count} not from Microsoft") } else { "reading…".into() };
        let (open, _) = section_row(ui, &mut self.open_sections, "drivers", "Drivers", &summary, dim(), None);
        if open {
            section_body(ui, |ui| {
                let shown = if self.show_all_drivers {
                    "All of them, with software components, system devices and USB".to_string()
                } else {
                    "The main hardware; the rest are software components, system devices and USB".to_string()
                };
                toolbar(ui, &shown, |ui| {
                    if driver_count > 0 && bordered_button(ui, &if self.show_all_drivers { "Main hardware only".to_string() } else { format!("Show all {driver_count}") }).clicked() {
                        self.show_all_drivers = !self.show_all_drivers;
                    }
                });
                ui.add_space(4.0);
                match &self.drivers {
                    Some(list) if list.is_empty() => {
                        ui.label(RichText::new("Can't read the driver list.").color(signal()));
                    }
                    Some(list) => {
                        let mut list: Vec<&maint::Driver> = list.iter().filter(|d| self.show_all_drivers || driver_kind(&d.class).1).collect();
                        list.sort_by_key(|d| (driver_kind(&d.class).0, d.name.clone()));
                        let w = ui.available_width();
                        let (class_w, provider_w, version_w, date_w) = (150.0, 190.0, 130.0, 110.0);
                        let name_w = (w - class_w - provider_w - version_w - date_w - 4.0 * ui.spacing().item_spacing.x).max(160.0);
                        for d in list {
                            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::hover());
                            if resp.hovered() {
                                row_highlight(ui, rect);
                            }
                            let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                            fixed(&mut row, class_w, |ui| {
                                ui.add(egui::Label::new(RichText::new(driver_kind(&d.class).0).color(dim())).truncate());
                            });
                            fixed(&mut row, name_w, |ui| {
                                ui.add(egui::Label::new(RichText::new(&d.name).color(fg())).truncate());
                            });
                            fixed(&mut row, provider_w, |ui| {
                                ui.add(egui::Label::new(RichText::new(&d.provider).color(dim())).truncate());
                            });
                            fixed(&mut row, version_w, |ui| {
                                ui.label(RichText::new(&d.version).color(fg()));
                            });
                            fixed(&mut row, date_w, |ui| {
                                ui.label(RichText::new(d.date.clone().unwrap_or_default()).color(dim()));
                            });
                            resp.on_hover_text(format!("{}\n{}  ·  {}", d.name, d.provider, d.version));
                        }
                    }
                    None => {
                        ui.label(RichText::new("reading…").color(dim()));
                    }
                }
            });
        }

        if want.is_some() {
            self.pending = want;
        }
    }

    fn cleanup_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.leftovers.is_none() {
            self.scan_leftovers(&ctx);
        }
        let mut want: Option<Pending> = None;
        let script = |id: &str, name: &str, script: String, admin: bool, wait: u32| Pending {
            id: id.into(),
            name: name.into(),
            kind: "MAINT",
            plan: fix::Plan { summary: String::new(), action: fix::Action::Script { script, admin } },
            wait_minutes: wait,
            after: After::RefreshMaint,
        };
        let mut ignore: Option<std::path::PathBuf> = None;
        let summary = match &self.leftovers {
            None => "scanning…".to_string(),
            Some(list) if list.is_empty() => "Nothing left behind".to_string(),
            Some(list) => format!("{} folders  ·  {}", list.len(), leftovers::human_size(list.iter().map(|l| l.bytes).sum())),
        };
        let scanning = self.leftovers_job.is_some();
        let (open_left, act) = section_row(ui, &mut self.open_sections, "leftovers", "Leftover folders", &summary, dim(), (!scanning).then_some("Scan again"));
        if act {
            self.scan_leftovers(&ctx);
        }
        if open_left {
            section_body(ui, |ui| {
                ui.label(
                    RichText::new("Folders no installed program, driver, service or running app uses. Check each before deleting: some belong to apps that are still installed.")
                        .color(dim())
                        .size(12.5),
                );
                ui.add_space(6.0);
                match &self.leftovers {
                    Some(list) if !list.is_empty() => {
                        let w = ui.available_width();
                        let (size_w, date_w, actions_w) = (90.0, 100.0, 210.0);
                        let path_w = (w - size_w - date_w - actions_w - 3.0 * ui.spacing().item_spacing.x).max(200.0);
                        let shown_count = if self.show_all_leftovers { list.len() } else { list.len().min(5) };
                        for l in &list[..shown_count] {
                            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::hover());
                            let hovered = ui.rect_contains_pointer(rect);
                            if hovered {
                                row_highlight(ui, rect);
                            }
                            let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                            let shown = l.path.display().to_string();
                            fixed(&mut row, path_w, |ui| {
                                let name = l.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| shown.clone());
                                let home = std::env::var("USERPROFILE").unwrap_or_default();
                                let place = l.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                                let place = if !home.is_empty() && place.eq_ignore_ascii_case(&home) {
                                    "your user folder".to_string()
                                } else if !home.is_empty() && place.starts_with(&home) {
                                    format!("~{}", &place[home.len()..])
                                } else {
                                    place
                                };
                                ui.label(RichText::new(name).color(fg()));
                                ui.add(egui::Label::new(RichText::new(place).color(dim()).size(12.5)).truncate()).on_hover_text(&shown);
                            });
                            fixed(&mut row, size_w, |ui| {
                                ui.label(RichText::new(leftovers::human_size(l.bytes)).color(fg()));
                            });
                            fixed(&mut row, date_w, |ui| {
                                ui.label(RichText::new(l.modified.map(|m| m.format("%d %b %Y").to_string()).unwrap_or_default()).color(dim()));
                            });
                            let id = format!("leftover-{shown}");
                            row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self.is_running(&id) {
                                    ui.label(RichText::new("deleting…").color(dim()));
                                    return;
                                }
                                faint_buttons(!hovered);
                                if text_button(ui, "Delete").clicked() {
                                    let admin = leftovers::needs_admin(&l.path);
                                    let mut p = script(&id, &format!("Delete {shown}"), leftovers::delete_script(&l.path), admin, 30);
                                    p.plan.summary = format!("Moves this folder ({}) to the Recycle Bin, so you can restore it if something needed it.", leftovers::human_size(l.bytes));
                                    want = Some(p);
                                }
                                ui.add_space(12.0);
                                if text_button(ui, "Ignore").clicked() {
                                    ignore = Some(l.path.clone());
                                }
                                ui.add_space(12.0);
                                if text_button(ui, "Open").clicked() {
                                    let _ = std::process::Command::new("explorer.exe").arg(&l.path).spawn();
                                }
                            });
                            faint_buttons(false);
                        }
                        if list.len() > 5 && bordered_button(ui, &if self.show_all_leftovers { "Show the largest 5".to_string() } else { format!("Show all {}", list.len()) }).clicked() {
                            self.show_all_leftovers = !self.show_all_leftovers;
                        }
                    }
                    _ => {}
                }
                if !self.st.deleted_leftovers.is_empty() {
                    separator(ui);
                    group_heading(ui, "Recently deleted");
                    ui.label(RichText::new("In the Recycle Bin, unless you've emptied it.").color(dim()).size(12.5));
                    ui.add_space(4.0);
                    for p in self.st.deleted_leftovers.clone() {
                        let id = format!("unrecycle-{p}");
                        ui.horizontal(|ui| {
                            // A path in its own column is cut short (in full on hover) instead of running under Restore.
                            fixed(ui, (ui.available_width() - 110.0).max(100.0), |ui| {
                                ui.add(egui::Label::new(RichText::new(&p).color(fg())).truncate()).on_hover_text(&p);
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self.is_running(&id) {
                                    ui.label(RichText::new("restoring…").color(dim()));
                                } else if text_button(ui, "Restore").clicked() {
                                    let path = std::path::PathBuf::from(&p);
                                    let mut a = script(&id, &format!("Restore {p}"), leftovers::restore_script(&path), leftovers::needs_admin(&path), 10);
                                    a.plan.summary = "Puts the folder back where it was, from the Recycle Bin.".into();
                                    want = Some(a);
                                }
                            });
                        });
                    }
                }
                if !self.st.ignored_leftovers.is_empty() {
                    separator(ui);
                    ui.horizontal(|ui| {
                        group_heading(ui, &format!("Ignored ({})", self.st.ignored_leftovers.len()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if bordered_button(ui, if self.show_ignored { "Hide" } else { "Show" }).clicked() {
                                self.show_ignored = !self.show_ignored;
                            }
                        });
                    });
                }
                if self.show_ignored && !self.st.ignored_leftovers.is_empty() {
                    let mut unignore: Option<String> = None;
                    for p in &self.st.ignored_leftovers {
                        ui.horizontal(|ui| {
                            fixed(ui, (ui.available_width() - 110.0).max(100.0), |ui| {
                                ui.add(egui::Label::new(RichText::new(p).color(fg())).truncate()).on_hover_text(p);
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if text_button(ui, "Unignore").clicked() {
                                    unignore = Some(p.clone());
                                }
                            });
                        });
                    }
                    if let Some(p) = unignore {
                        let _ = state::update(|s| s.ignored_leftovers.retain(|i| *i != p));
                        self.reload_state();
                        if self.leftovers.is_some() {
                            self.scan_leftovers(&ctx);
                        }
                    }
                }
                if let Some(path) = ignore {
                    let p = path.display().to_string();
                    let _ = state::update(|s| s.ignored_leftovers.push(p.clone()));
                    if let Some(list) = &mut self.leftovers {
                        list.retain(|l| l.path != path);
                    }
                    self.reload_state();
                }
            });
        }

        if self.temp_sizes.is_none() && self.temp_job.is_none() {
            self.temp_job = Some(spawn_job(&ctx, || Ok(temp::sizes())));
        }
        let summary = match &self.temp_sizes {
            None => "measuring…".to_string(),
            Some(t) if t.user_cleanable == 0 => format!("{} in your temp folder  ·  none of it is a day old yet", leftovers::human_size(t.user)),
            Some(t) => format!("{} in your temp folder  ·  {} can be cleaned", leftovers::human_size(t.user), leftovers::human_size(t.user_cleanable)),
        };
        let temp_busy = self.actions.iter().any(|a| a.id.starts_with("temp-"));
        let cleaning_user = self.is_running("temp-user");
        let cleanable = self.temp_sizes.as_ref().is_some_and(|t| t.user_cleanable > 0);
        let (open, act) =
            section_row(ui, &mut self.open_sections, "temp", "Temporary files", &summary, dim(), if cleaning_user { Some("cleaning…") } else { (!temp_busy && cleanable).then_some("Clean") });
        if act {
            let mut p = script("temp-user", "Clean your temp folder", temp::user_script(), false, 10);
            p.plan.summary = "Deletes files apps left in your temp folder that haven't changed for a day.".into();
            want = Some(p);
        }
        if open {
            section_body(ui, |ui| {
                ui.label(RichText::new("Only files that haven't changed for a day are deleted, so nothing an open app is using goes. Files in use are skipped.").color(dim()).size(12.5));
                ui.add_space(4.0);
                let mb = |b: u64| leftovers::human_size(b);
                match &self.temp_sizes {
                    None => {
                        ui.label(RichText::new("Measuring…").color(dim()));
                    }
                    Some(t) => {
                        let busy = self.actions.iter().any(|a| a.id.starts_with("temp-"));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Windows' own temporary files").color(fg()));
                            ui.label(RichText::new("needs admin").color(dim()).size(12.5));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self.is_running("temp-system") {
                                    busy_note(ui, "cleaning…");
                                } else if !busy && bordered_button(ui, "Clean").clicked() {
                                    let mut p = script("temp-system", "Clean Windows temp and update downloads", temp::system_script(), true, 15);
                                    p.plan.summary = "Deletes what's in Windows' temp folder and Windows Update's downloads that hasn't changed for a day. Windows downloads an update again if it still needs it. Windows Update is stopped for a moment while its folder is cleaned.".into();
                                    want = Some(p);
                                }
                            });
                        });
                        let windows = t.windows.map(mb).unwrap_or_else(|| "size unknown: only administrators can look inside".into());
                        let updates = t.updates.map(mb).unwrap_or_else(|| "size unknown: only administrators can look inside".into());
                        ui.label(RichText::new(format!("      Windows temp folder  ·  {windows}")).color(dim()));
                        ui.label(RichText::new(format!("      Windows Update downloads  ·  {updates}")).color(dim()));
                        ui.add_space(6.0);
                        let dump_bytes: u64 = t.dumps.iter().map(|d| d.bytes).sum();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("App crash dumps").color(fg()));
                            let count = match t.dumps.len() {
                                0 => "none".to_string(),
                                1 => format!("1 file  ·  {}", mb(dump_bytes)),
                                n => format!("{n} files  ·  {}", mb(dump_bytes)),
                            };
                            ui.label(RichText::new(count).color(dim()).size(12.5));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self.is_running("temp-dumps") {
                                    busy_note(ui, "moving…");
                                } else if !t.dumps.is_empty() {
                                    if !busy && bordered_button(ui, "Move to Recycle Bin").clicked() {
                                        let paths: Vec<std::path::PathBuf> = t.dumps.iter().map(|d| d.path.clone()).collect();
                                        let mut p = script("temp-dumps", "Move crash dumps to the Recycle Bin", temp::dumps_script(&paths), false, 5);
                                        p.plan.summary = format!(
                                            "Moves the {} crash dump{} Windows saved when apps crashed ({}) to the Recycle Bin. They're only useful to send to an app's developer; argus's crash findings come from Windows' event log, not these files.",
                                            paths.len(),
                                            if paths.len() == 1 { "" } else { "s" },
                                            mb(dump_bytes)
                                        );
                                        want = Some(p);
                                    }
                                    ui.add_space(8.0);
                                    if bordered_button(ui, "Open folder").clicked() {
                                        let _ = std::process::Command::new("explorer.exe").arg(temp::dumps_dir()).spawn();
                                    }
                                }
                            });
                        });
                        for d in t.dumps.iter().take(5) {
                            let when = d.modified.and_then(Time::from_system).map(|m| m.format("%d %b %Y").to_string()).unwrap_or_default();
                            ui.label(RichText::new(format!("      {}  ·  {when}  ·  {}", d.app, mb(d.bytes))).color(dim()));
                        }
                        if t.dumps.len() > 5 {
                            ui.label(RichText::new(format!("      and {} more", t.dumps.len() - 5)).color(dim()));
                        }
                        if t.error_reports > 0 {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Windows error reports").color(fg()));
                                ui.label(RichText::new(mb(t.error_reports)).color(dim()).size(12.5));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if self.is_running("temp-reports") {
                                        busy_note(ui, "moving…");
                                    } else if !busy && bordered_button(ui, "Move to Recycle Bin").clicked() {
                                        let mut p = script("temp-reports", "Move error reports to the Recycle Bin", temp::reports_script(), false, 5);
                                        p.plan.summary = format!("Moves the error reports Windows has already sent or queued ({}) to the Recycle Bin. New ones appear when apps crash again; argus's crash findings come from the event log, not these.", mb(t.error_reports));
                                        want = Some(p);
                                    }
                                });
                            });
                        }
                        if !t.update_leftovers.0.is_empty() {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Old Windows Update folders").color(fg()))
                                    .on_hover_text(t.update_leftovers.0.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"));
                                ui.label(RichText::new(mb(t.update_leftovers.1)).color(dim()).size(12.5));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if self.is_running("temp-update-bak") {
                                        busy_note(ui, "moving…");
                                    } else if !busy && bordered_button(ui, "Move to Recycle Bin").clicked() {
                                        let mut p = script("temp-update-bak", "Move old Windows Update folders to the Recycle Bin", temp::update_leftovers_script(&t.update_leftovers.0), true, 5);
                                        p.plan.summary = format!(
                                            "Moves what a Windows Update reset set aside ({}, {}) to the Recycle Bin. Windows already made fresh ones and doesn't use these. Only do this once updates work again.",
                                            t.update_leftovers.0.len(),
                                            mb(t.update_leftovers.1)
                                        );
                                        want = Some(p);
                                    }
                                });
                            });
                        }
                        if let Some(old) = t.windows_old {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Previous Windows installation").color(fg()));
                                ui.label(RichText::new(mb(old)).color(dim()).size(12.5));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if bordered_button(ui, "Open Storage settings").clicked() {
                                        let _ = std::process::Command::new("explorer.exe").arg("ms-settings:storagesense").spawn();
                                    }
                                });
                            });
                            ui.add(
                                egui::Label::new(
                                    RichText::new("      Windows.old, kept after a feature update so you can go back, usually for 10 days. Windows removes it itself: Storage > Temporary files > Previous Windows installation(s).")
                                        .color(dim())
                                        .size(12.5),
                                )
                                .wrap(),
                            );
                        }
                    }
                }
            });
        }

        let repairing = self.is_running("repair-windows");
        let (open, act) =
            section_row(ui, &mut self.open_sections, "repair", "Windows files", "Checks Windows' own files and repairs damaged ones", dim(), Some(if repairing { "repairing…" } else { "Repair" }));
        if act && !repairing {
            want = Some(Pending {
                id: "repair-windows".into(),
                name: "Repair Windows files".into(),
                kind: "MAINT",
                plan: fix::Plan {
                    summary: "Runs Microsoft's repair for Windows' own files: DISM first restores Windows' store of system files, getting what it needs from Windows Update (so it needs the internet), then System File Checker replaces any damaged files from it. It changes only files that fail the check, so it's safe on a healthy PC. It can take a while; keep the PC on.".into(),
                    action: fix::Action::Script { script: maint::repair_script(), admin: true },
                },
                wait_minutes: 120,
                after: After::RefreshMaint,
            });
        }
        if open {
            section_body(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new("Use this when Windows behaves oddly, say apps or settings failing to open. It needs admin and the internet, and argus says afterwards whether anything was found and whether Windows needs a restart.").color(dim()).size(12.5),
                    )
                    .wrap(),
                );
            });
        }

        let resetting = self.is_running("reset-updates");
        let (open, act) =
            section_row(ui, &mut self.open_sections, "reset-updates", "Windows Update", "Resets Windows Update when updates keep failing", dim(), Some(if resetting { "resetting…" } else { "Reset" }));
        if act && !resetting {
            want = Some(Pending {
                id: "reset-updates".into(),
                name: "Reset Windows Update".into(),
                kind: "MAINT",
                plan: fix::Plan {
                    summary: "Runs Microsoft's reset for Windows Update: stops its services, sets aside its download queue, update database, downloads and catalog folder (renamed with .bak, nothing deleted) and starts the services again, so Windows builds fresh ones. Installed updates stay; the Update history list in Settings starts empty, and updates not yet installed download again. It refuses while Windows is waiting for a restart or installing updates.".into(),
                    action: fix::Action::Script { script: maint::update_reset_script(), admin: true },
                },
                wait_minutes: 5,
                after: After::RefreshMaint,
            });
        }
        if open {
            section_body(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new("Use this only when updates fail again and again or get stuck downloading. Afterwards, check for updates in Settings. It needs admin.").color(dim()).size(12.5),
                    )
                    .wrap(),
                );
            });
        }

        if want.is_some() {
            self.pending = want;
        }
    }

    fn activity_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.activity.is_none() && self.activity_job.is_none() {
            self.activity_job = Some(spawn_job(&ctx, || activity::read(7)));
        }
        ui.horizontal(|ui| {
            fixed(ui, (ui.available_width() - 120.0).max(200.0), |ui| {
                ui.add(egui::Label::new(RichText::new("When this PC started, slept, woke, shut down and was signed into in the last 7 days, from Windows' event logs.").color(dim())).wrap());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.activity_job.is_some() {
                    ui.label(RichText::new("reading…").color(dim()));
                } else if bordered_button(ui, "Refresh").clicked() {
                    self.activity_job = Some(spawn_job(&ctx, || activity::read(7)));
                }
            });
        });
        ui.add_space(10.0);
        let running = self.is_running("activity-admin");
        let summary = match &self.activity_admin {
            None => "Only administrators can read these, so Show asks Windows for admin".to_string(),
            Some(v) => {
                let failed = v.iter().filter(|e| e.kind == activity::Kind::FailedSignIn).count();
                format!("{} unlock{}  ·  {failed} failed sign-in{}", v.len() - failed, if v.len() - failed == 1 { "" } else { "s" }, if failed == 1 { "" } else { "s" })
            }
        };
        let failed_any = self.activity_admin.as_ref().is_some_and(|v| v.iter().any(|e| e.kind == activity::Kind::FailedSignIn));
        let label = if self.activity_admin.is_some() { "Read again" } else { "Show" };
        let mut act = false;
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 36.0), Layout::left_to_right(Align::Center), |ui| {
            ui.label(RichText::new("Unlocks and failed sign-ins").font(semibold(14.5)).color(fg()));
            ui.add_space(12.0);
            // The summary gets what's left after the button, so a narrow window cuts it short rather than
            // pushing the button out of view.
            fixed(ui, (ui.available_width() - 130.0).max(40.0), |ui| {
                ui.add(egui::Label::new(RichText::new(&summary).color(if failed_any { signal() } else { dim() })).truncate());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if running {
                    ui.label(RichText::new("reading…").color(dim()));
                } else if ui.add(flat_button(label, false)).clicked() {
                    act = true;
                }
            });
        });
        if failed_any {
            // The text keeps to its own column and the button sits at the right edge, level with the row's other buttons.
            ui.horizontal(|ui| {
                let text_w = (ui.available_width() - 200.0).max(200.0);
                fixed(ui, text_w, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "A failed sign-in is a wrong PIN, password, face or fingerprint at the sign-in or lock screen, usually a typo. If one wasn't you, change your PIN and password.",
                            )
                            .color(dim()),
                        )
                        .wrap(),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if bordered_button(ui, "Open sign-in options").clicked() {
                        let _ = std::process::Command::new("explorer.exe").arg("ms-settings:signinoptions").spawn();
                    }
                });
            });
        }
        if act {
            self.pending = Some(Pending {
                id: "activity-admin".into(),
                name: "Read unlocks and failed sign-ins".into(),
                kind: "MAINT",
                plan: fix::Plan {
                    summary: "Reads the last 7 days of sign-ins from Windows' Security log and lists unlocks and failed attempts. It only reads; nothing changes.".into(),
                    action: fix::Action::Script { script: activity::admin_script(7), admin: true },
                },
                wait_minutes: 5,
                after: After::Activity,
            });
        }
        ui.add_space(8.0);
        let mut events: Vec<activity::Event> = match &self.activity {
            None => {
                ui.label(RichText::new("Reading the event log…").color(dim()));
                return;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(format!("Can't read the event log: {e}")).color(signal()));
                return;
            }
            Some(Ok(v)) => v.clone(),
        };
        events.extend(self.activity_admin.iter().flatten().cloned());
        events.sort_by_key(|e| std::cmp::Reverse(e.time));
        if events.is_empty() {
            ui.label(RichText::new("Nothing in the last 7 days.").color(dim()));
            return;
        }
        let mut day = String::new();
        for (i, e) in events.iter().enumerate() {
            let d = e.time.format("%A %d %B");
            if d != day {
                ui.add_space(if day.is_empty() { 4.0 } else { 16.0 });
                ui.label(RichText::new(&d).font(semibold(14.5)).color(fg()));
                ui.add_space(2.0);
                day = d;
            }
            let (title, note) = describe(e, &events[i + 1..]);
            let bad = matches!(e.kind, activity::Kind::FailedSignIn | activity::Kind::Unclean);
            let w = ui.available_width();
            list_row(ui, |row| {
                fixed(row, 64.0, |ui| {
                    ui.label(RichText::new(e.time.format("%H:%M")).color(dim()));
                });
                fixed(row, 230.0, |ui| {
                    ui.label(RichText::new(title).color(if bad { signal() } else { fg() }));
                });
                fixed(row, (w - 64.0 - 230.0 - 24.0).max(80.0), |ui| {
                    ui.add(egui::Label::new(RichText::new(&note).color(dim())).truncate()).on_hover_text(&note);
                });
            });
        }
    }

    fn findings_page(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            fixed(ui, (ui.available_width() - 300.0).max(100.0), |ui| {
                ui.add(egui::Label::new(RichText::new("New apps, drivers, services, scheduled tasks and hardware errors, and removed apps Windows brought back.").color(dim())).truncate());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if bordered_button(ui, "Dismiss all").clicked() {
                    let _ = state::update(|s| {
                        s.findings.iter_mut().for_each(|f| f.dismissed = true);
                        s.update_reports.iter_mut().filter(|r| r.done).for_each(|r| r.dismissed = true);
                    });
                    self.reload_state();
                }
                ui.add_space(12.0);
                ui.checkbox(&mut self.show_dismissed, "show dismissed");
            });
        });
        separator(ui);
        let (time_w, action_w) = (110.0, 80.0);
        let mut dismiss_report: Option<Time> = None;
        let shown_reports: Vec<&state::UpdateReport> = self.st.update_reports.iter().rev().filter(|r| !r.dismissed || self.show_dismissed).take(5).collect();
        if !shown_reports.is_empty() {
            group_heading(ui, "After Windows updates");
            let text_w = (ui.available_width() - time_w - action_w - 2.0 * ui.spacing().item_spacing.x).max(200.0);
            for r in shown_reports {
                ui.horizontal_top(|ui| {
                    fixed_top(ui, time_w, |ui| {
                        ui.label(RichText::new(r.installed.format("%d %b %H:%M").to_string()).color(dim()));
                    });
                    let text = ui
                        .scope(|ui| {
                            fixed_top(ui, text_w, |ui| {
                                ui.vertical(|ui| {
                                    ui.add(egui::Label::new(RichText::new(crate::checks::report_title(r)).color(fg())).wrap());
                                    let status = if !r.done {
                                        "watching for changes until the next restart".to_string()
                                    } else if r.found.is_empty() {
                                        "nothing argus watches changed".to_string()
                                    } else {
                                        format!("found after it ({}):", r.found.len())
                                    };
                                    ui.label(RichText::new(status).color(if r.done && !r.found.is_empty() { signal() } else { dim() }).size(12.5));
                                    for f in &r.found {
                                        ui.add(egui::Label::new(RichText::new(format!("·  {}", f.split(", runs ").next().unwrap_or(f))).color(dim()).size(12.5)).wrap());
                                    }
                                });
                            })
                        })
                        .response;
                    // Centred on however tall the text turned out.
                    ui.allocate_ui_with_layout(Vec2::new(action_w, text.rect.height()), Layout::right_to_left(Align::Center), |ui| {
                        ui.scope(|ui| {
                            if r.done && !r.dismissed && text_button(ui, "Dismiss").clicked() {
                                dismiss_report = Some(r.installed);
                            }
                        });
                    });
                });
                ui.add_space(10.0);
            }
            group_heading(ui, "Findings");
        }
        if let Some(t) = dismiss_report {
            let _ = state::update(|s| s.update_reports.iter_mut().filter(|r| r.installed == t).for_each(|r| r.dismissed = true));
            self.reload_state();
            self.say_with_undo("Update report dismissed.".into(), Undo::ShowReport(t));
        }
        let mut dismiss: Option<usize> = None;
        let mut want: Option<Pending> = None;
        let mut any = false;
        // Room for a wake finding's own button beside Dismiss.
        let finding_action_w = 260.0;
        let text_w = (ui.available_width() - time_w - finding_action_w - 2.0 * ui.spacing().item_spacing.x).max(200.0);
        for (i, f) in self.st.findings.iter().enumerate() {
            if f.dismissed && !self.show_dismissed {
                continue;
            }
            any = true;
            let (head, detail) = match f.text.split_once(", runs ") {
                Some((h, d)) => (h.to_string(), d.replacen(", signed by ", "  ·  signed by ", 1).replacen(", unsigned", "  ·  unsigned", 1)),
                None => (f.text.clone(), String::new()),
            };
            ui.horizontal_top(|ui| {
                fixed_top(ui, time_w, |ui| {
                    ui.label(RichText::new(f.time.format("%d %b %H:%M").to_string()).color(dim()));
                });
                let text = ui.scope(|ui| fixed_top(ui, text_w, |ui| {
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(RichText::new(&head).color(if f.dismissed { dim() } else { fg() })).wrap());
                        if !detail.is_empty() {
                            ui.add(egui::Label::new(RichText::new(&detail).color(dim()).size(12.5)).wrap());
                        }
                    });
                })).response;
                // Centred on however tall the text turned out.
                ui.allocate_ui_with_layout(Vec2::new(finding_action_w, text.rect.height()), Layout::right_to_left(Align::Center), |ui| {
                    ui.scope(|ui| {
                        if !f.dismissed && text_button(ui, "Dismiss").clicked() {
                            dismiss = Some(i);
                        }
                        ui.add_space(12.0);
                        if !f.dismissed && head.starts_with("PC woke itself") && text_button(ui, "Turn off wake timers").clicked() {
                            want = Some(Pending {
                                id: "wake-timers-off".into(),
                                name: "Turn off wake timers".into(),
                                kind: "MAINT",
                                plan: fix::Plan {
                                    summary: "Stops scheduled tasks and apps from waking the PC from sleep, plugged in and on battery (Settings: Power > Allow wake timers). Windows Update then waits until you wake the PC yourself.".into(),
                                    action: fix::Action::Script { script: WAKE_TIMERS_OFF.into(), admin: true },
                                },
                                wait_minutes: 5,
                                after: After::RefreshMaint,
                            });
                        }
                        if !f.dismissed && head.contains("): woken by ") && text_button(ui, "Open Device Manager").on_hover_text("Find the device, open Properties > Power Management and untick 'Allow this device to wake the computer'").clicked() {
                            let _ = std::process::Command::new("mmc.exe").arg("devmgmt.msc").spawn();
                        }
                    });
                });
            });
            ui.add_space(10.0);
        }
        if !any {
            ui.label(RichText::new("Nothing new.").color(dim()));
        }
        if want.is_some() {
            self.pending = want;
        }
        if let Some(i) = dismiss {
            let target = self.st.findings[i].clone();
            let _ = state::update(|s| {
                // Two findings can read the same; take one that's still showing.
                if let Some(f) = s.findings.iter_mut().find(|f| f.time == target.time && f.text == target.text && !f.dismissed) {
                    f.dismissed = true;
                }
            });
            self.reload_state();
            self.say_with_undo("Finding dismissed.".into(), Undo::ShowFinding(target.time, target.text));
        }
    }

    fn log_filters(&mut self, ui: &mut egui::Ui) {
        for (f, label) in [(LogFilter::Important, "important"), (LogFilter::All, "all"), (LogFilter::Problems, "problems"), (LogFilter::New, "new"), (LogFilter::Actions, "fixes & maintenance")] {
            if filter_link(ui, label, self.log_filter == f).clicked() {
                self.log_filter = f;
            }
            ui.add_space(10.0);
        }
    }

    fn log_tools(&mut self, ui: &mut egui::Ui) {
        filter_box(ui, &mut self.log_search, "Filter log…");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Lines up with the (?) above, which leaves room for the other pages' scroll bar.
            ui.add_space(scroll_strip(ui));
            if bordered_button(ui, "Open file").clicked() {
                let _ = std::process::Command::new("notepad.exe").arg(config::log_file()).spawn();
            }
        });
    }

    fn log_page(&mut self, ui: &mut egui::Ui) {
        // In a narrow window the search box and Open file go on a second line instead of overlapping.
        let narrow = ui.available_width() < 860.0;
        ui.horizontal(|ui| {
            self.log_filters(ui);
            if !narrow {
                ui.add_space(10.0);
                self.log_tools(ui);
            }
        });
        if narrow {
            ui.add_space(6.0);
            ui.horizontal(|ui| self.log_tools(ui));
        }
        separator(ui);
        let search = self.log_search.to_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let prefix_w = 230.0;
            let text_w = (ui.available_width() - prefix_w - ui.spacing().item_spacing.x).max(200.0);
            let mut shown: Vec<(&String, usize)> = vec![];
            for l in self.log_lines.iter().rev() {
                let (_, kind, text) = log_parts(l);
                let problem = log_problem(kind, text);
                let keep = match self.log_filter {
                    LogFilter::Important => kind != "INFO",
                    LogFilter::All => true,
                    LogFilter::Problems => problem,
                    LogFilter::New => matches!(kind, "NEW" | "GAME" | "UPDATES"),
                    LogFilter::Actions => matches!(kind, "FIX" | "RESOLVED" | "MAINT"),
                };
                if !keep || (!search.is_empty() && !l.to_lowercase().contains(&search)) {
                    continue;
                }
                match shown.last_mut() {
                    Some((prev, n)) if prev.get(18..) == l.get(18..) => *n += 1,
                    _ => shown.push((l, 1)),
                }
            }
            for (l, n) in shown {
                let (when, kind, text) = log_parts(l);
                let problem = log_problem(kind, text);
                let color = if problem {
                    signal()
                } else if matches!(kind, "OK" | "INFO") {
                    dim()
                } else {
                    fg()
                };
                let prefix = format!("{when}  {}", log_label(kind));
                let text = if n > 1 { format!("{text}  ×{n}") } else { text.to_string() };
                ui.horizontal_top(|ui| {
                    fixed_top(ui, prefix_w, |ui| {
                        ui.label(RichText::new(prefix.trim_end()).monospace().color(if problem { signal() } else { dim() }));
                    });
                    fixed_top(ui, text_w, |ui| {
                        ui.add(egui::Label::new(RichText::new(text).monospace().color(color)).wrap());
                    });
                });
            }
        });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        let mut s = self.st.settings.clone();
        let mut changed = false;
        let now = Time::now();

        if !state::SingleInstance::is_running(tray::TRAY_MUTEX) {
            setting_row(ui, "The tray app isn't running", "Automatic checks are off until it starts.", |ui| {
                if ui.add(flat_button("Start it", false)).clicked() {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).spawn();
                    }
                }
            });
            ui.add_space(10.0);
        }

        // The theme is the only appearance setting, so its choices sit on the row itself instead of behind a fold.
        {
            let w = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
            let mut row = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(Vec2::new(8.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
            fixed(&mut row, 180.0_f32.min(w * 0.3), |ui| {
                ui.label(RichText::new("Appearance").font(semibold(14.5)).color(fg()));
            });
            row.label(RichText::new("Theme").color(dim()));
            row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(30.0);
                let opts: Vec<(&str, &'static str)> = THEMES.iter().map(|t| (t.1, t.0)).collect();
                let current = THEMES.iter().find(|t| t.0 == s.theme).map(|t| t.0).unwrap_or(THEMES[0].0);
                let tips: Vec<&str> = THEMES.iter().map(|t| theme_tip(t.0)).collect();
                if let Some(id) = segmented_tips(ui, &opts, Some(current), &tips) {
                    s.theme = id.to_string();
                    set_theme(id);
                    apply_visuals(ui.ctx());
                    changed = true;
                }
            });
            ui.add_space(2.0);
        }

        let every = if s.interval_minutes % 60 == 0 { format!("{} h", s.interval_minutes / 60) } else { format!("{} min", s.interval_minutes) };
        let n_checks = self.cfg.as_ref().map(|c| c.checks.len()).unwrap_or(0);
        let (open, _) = section_row(ui, &mut self.open_sections, "set-checks", "Checks", &format!("{n_checks} checks  ·  every {every}"), dim(), None);
        if open {
            section_body(ui, |ui| {
                setting_row(ui, "Check every", "How often argus reads your settings again.", |ui| {
                    if let Some(v) = segmented(ui, &[("15 min", 15), ("30 min", 30), ("1 h", 60), ("2 h", 120), ("6 h", 360)], Some(s.interval_minutes)) {
                        s.interval_minutes = v;
                        changed = true;
                    }
                });
                setting_row(ui, "First check after sign-in", "A short wait so signing in isn't slowed down.", |ui| {
                    if let Some(v) = segmented(ui, &[("now", 0), ("30 s", 30), ("2 min", 120), ("5 min", 300)], Some(s.first_check_delay_seconds)) {
                        s.first_check_delay_seconds = v;
                        changed = true;
                    }
                });
                let data = config::data_dir().display().to_string();
                let mut reload = false;
                setting_row(
                    ui,
                    "Edit the file (advanced)",
                    &format!("Your checks are kept in checks.toml in {data}. Only needed for check types the app doesn't build; Reload after saving it."),
                    |ui| {
                        if bordered_button(ui, "Open folder").clicked() {
                            let _ = std::process::Command::new("explorer.exe").arg(config::data_dir()).spawn();
                        }
                        ui.add_space(14.0);
                        if bordered_button(ui, "Reload").clicked() {
                            reload = true;
                        }
                        ui.add_space(14.0);
                        if bordered_button(ui, "Edit").clicked() {
                            let _ = std::process::Command::new("notepad.exe").arg(config::checks_file()).spawn();
                        }
                    },
                );
                // Counted the way Clean up lists them: copies of checks.toml, and folders for the other two.
                let count = |dir: std::path::PathBuf, toml: bool| {
                    std::fs::read_dir(dir)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter(|e| if toml { e.path().extension().is_some_and(|x| x == "toml") } else { e.file_type().is_ok_and(|t| t.is_dir()) })
                        .count()
                };
                let backup_count = count(config::backups_dir(), true);
                let (exports, removals) = (count(config::data_dir().join("tweak-backups"), false), count(config::data_dir().join("removed"), false));
                if backup_count + exports + removals > 0 {
                    let mut parts = vec![format!(
                        "{backup_count} cop{} of your checks, made before a preset, a restore, an import, Accept, Edit or Remove changed them",
                        if backup_count == 1 { "y" } else { "ies" }
                    )];
                    if exports > 0 {
                        parts.push(format!("{exports} tweak export{}", if exports == 1 { "" } else { "s" }));
                    }
                    if removals > 0 {
                        parts.push(format!("{removals} removal backup{}", if removals == 1 { "" } else { "s" }));
                    }
                    setting_row(ui, "Backups", &format!("{}.", parts.join("; ")), |ui| {
                        if bordered_button(ui, "Clean up").on_hover_text("Choose old backups to move to the Recycle Bin").clicked() {
                            self.cleanup = Some((self.cleanable(), Default::default()));
                        }
                        if backup_count > 0 {
                            ui.add_space(14.0);
                            if bordered_button(ui, "Restore").clicked() {
                                self.backup_picker = true;
                            }
                        }
                    });
                }
                let saved_n = self.st.tweak_undo.len();
                if saved_n > 0 {
                    setting_row(
                        ui,
                        "Tweak backups",
                        &format!("The values you had before argus changed {saved_n} tweak{}, kept so Undo can put them back.", if saved_n == 1 { "" } else { "s" }),
                        |ui| {
                            if bordered_button(ui, "Show").clicked() {
                                self.tweak_backups = true;
                            }
                        },
                    );
                }
                setting_row(ui, "Your setup", "Your checks, muted checks and settings in one file, for another PC or after reinstalling Windows.", |ui| {
                    if self.import_job.is_some() || self.export_job.is_some() {
                        ui.label(RichText::new("waiting for the file dialog…").color(dim()));
                        return;
                    }
                    if bordered_button(ui, "Import").clicked() {
                        self.import_job = Some(spawn_job(ui.ctx(), setup::pick_file));
                    }
                    ui.add_space(14.0);
                    if bordered_button(ui, "Export").clicked() {
                        self.export_job = Some(spawn_job(ui.ctx(), setup::export_to_file));
                    }
                });
                setting_row(ui, "Start from a preset", "Replaces your checks with a ready-made set. Your current checks are backed up first.", |ui| {
                    let rtl = ui.layout().prefer_right_to_left();
                    let help = |ui: &mut egui::Ui| {
                        let tip = config::PRESETS.iter().map(|p| format!("{}: {}", p.name, p.description)).collect::<Vec<_>>().join("\n\n") + "\n\nClick for the full list in the guide.";
                        // Centred on the buttons beside it, which are taller than the round mark.
                        let h = ui.spacing().interact_size.y + 8.0;
                        ui.allocate_ui_with_layout(Vec2::new(22.0, h), Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
                            if circle_button(ui, "?", 10.0).on_hover_text(tip).clicked() {
                                let _ = std::process::Command::new("explorer.exe").arg(presets_help("presets")).spawn();
                            }
                        });
                    };
                    if rtl {
                        help(ui);
                        ui.add_space(10.0);
                    }
                    // Basic first, reading left to right, whichever way the row is laid out.
                    let order: Vec<&config::Preset> = if rtl { config::PRESETS.iter().rev().collect() } else { config::PRESETS.iter().collect() };
                    for p in order {
                        if bordered_button(ui, p.name).on_hover_text(p.description).clicked() {
                            self.preset_confirm = Some(p.id);
                        }
                        ui.add_space(10.0);
                    }
                    if !rtl {
                        help(ui);
                    }
                });
                if reload {
                    self.cfg = config::load();
                    let msg = match &self.cfg {
                        Ok(c) => format!("Loaded {} checks.", c.checks.len()),
                        Err(e) => format!("Couldn't load your checks: {}", e.lines().next().unwrap_or_default()),
                    };
                    self.say(msg);
                }
            });
        }

        let onoff = |b: bool| if b { "on" } else { "off" };
        let (open, _) = section_row(
            ui,
            &mut self.open_sections,
            "set-gaming",
            "Gaming",
            &format!("Postpone during games {}  ·  game warnings {}", onoff(s.defer_while_gaming), onoff(s.game_warnings)),
            dim(),
            None,
        );
        if open {
            section_body(ui, |ui| {
                setting_row(ui, "Postpone checks during games", "Waits while a full-screen game runs, so nothing can cause a hitch.", |ui| {
                    changed |= toggle(ui, &mut s.defer_while_gaming);
                });
                setting_row(ui, "Game warnings", "A sound and a notification when a game starts on battery or with a VPN connected.", |ui| {
                    changed |= toggle(ui, &mut s.game_warnings);
                });
                setting_row(ui, "VPN adapter words", "Looked for in network adapter names, comma-separated.", |ui| {
                    changed |= ui.add(egui::TextEdit::singleline(&mut s.vpn_words).desired_width(200.0)).changed();
                });
            });
        }

        if let Some(path) = self.gpu_picked.take() {
            if !s.gpu_by_power.contains(&path) {
                crate::gpu::apply(std::slice::from_ref(&path), &[], &[], !crate::game::on_battery());
                state::log("INFO", format!("Graphics: added {}", crate::gpu::display_name(&path)));
                s.gpu_by_power.push(path);
                changed = true;
            }
        }
        let n_gpu = s.gpu_by_power.len();
        let single = match crate::gpu::chips() {
            crate::gpu::Chips::One(name) => Some(name.clone()),
            _ => None,
        };
        let summary = match (&single, n_gpu) {
            (Some(name), _) => format!("Only one graphics chip ({name}), so there's nothing to switch"),
            (None, 0) => "No apps chosen: Windows decides".to_string(),
            (None, n) => format!("{n} app{} chosen", if n == 1 { "" } else { "s" }),
        };
        let (open, _) = section_row(ui, &mut self.open_sections, "set-graphics", "Graphics per app", &summary, dim(), None);
        if open {
            section_body(ui, |ui| {
                setting_row(ui, "Add an app", "Each selected app uses the discrete GPU when plugged in and the integrated GPU on battery, or always one of them. Windows applies this when an app starts, so an app that's already open switches when you close and reopen it. Removing one hands it back to Windows.", |ui| {
                    if let Some(name) = &single {
                        ui.add_enabled(false, flat_button("Choose app", false)).on_disabled_hover_text(format!("This PC has one graphics chip, {name}. Choosing a chip per app needs two, such as an integrated one and a discrete one."));
                    } else if self.gpu_pick_job.is_some() {
                        ui.label(RichText::new("choosing…").color(dim()));
                    } else if ui.add(flat_button("Choose app", false)).clicked() {
                        self.app_picker = true;
                        self.app_search.clear();
                        if self.apps.is_none() && self.apps_job.is_none() {
                            let ctx = ui.ctx().clone();
                            self.apps_job = Some(spawn_job(&ctx, crate::gpu::start_menu_apps));
                        }
                    }
                });
                if !s.gpu_by_power.is_empty() {
                    ui.add_space(16.0);
                    group_heading(ui, "Selected apps");
                    let mut remove: Option<String> = None;
                    let mut mode: Option<(String, u8)> = None;
                    for entry in &s.gpu_by_power {
                        let desc = match crate::gpu::targets(entry).len() {
                            0 => format!("{entry}  ·  not found"),
                            1 => entry.clone(),
                            _ => format!("{entry}  ·  covers updates"),
                        };
                        let current = if s.gpu_always_discrete.contains(entry) {
                            1
                        } else if s.gpu_always_integrated.contains(entry) {
                            2
                        } else {
                            0
                        };
                        setting_row(ui, &crate::gpu::display_name(entry), &desc, |ui| {
                            if text_button(ui, "Remove").clicked() {
                                remove = Some(entry.clone());
                            }
                            ui.add_space(14.0);
                            if let Some(v) = segmented(ui, &[("By power source", 0u8), ("Always discrete", 1), ("Always integrated", 2)], Some(current)) {
                                mode = Some((entry.clone(), v));
                            }
                        });
                    }
                    if let Some((entry, m)) = mode {
                        s.gpu_always_discrete.retain(|e| *e != entry);
                        s.gpu_always_integrated.retain(|e| *e != entry);
                        match m {
                            1 => s.gpu_always_discrete.push(entry.clone()),
                            2 => s.gpu_always_integrated.push(entry.clone()),
                            _ => {}
                        }
                        crate::gpu::apply(std::slice::from_ref(&entry), &s.gpu_always_discrete, &s.gpu_always_integrated, !crate::game::on_battery());
                        let what = match m {
                            1 => "the discrete GPU always",
                            2 => "the integrated GPU always",
                            _ => "the GPU for the power source",
                        };
                        state::log("INFO", format!("Graphics: {} now uses {what}", crate::gpu::display_name(&entry)));
                        changed = true;
                    }
                    if let Some(entry) = remove {
                        crate::gpu::clear(&entry);
                        s.gpu_by_power.retain(|e| *e != entry);
                        s.gpu_always_discrete.retain(|e| *e != entry);
                        s.gpu_always_integrated.retain(|e| *e != entry);
                        state::log("INFO", format!("Graphics: removed {}, Windows decides again", crate::gpu::display_name(&entry)));
                        changed = true;
                    }
                }
            });
        }

        let on = awake::wanted(&s, now) != awake::Want::Off;
        let current = if !on {
            Some(-1)
        } else if s.awake_until.is_none() {
            Some(0)
        } else {
            Some(s.awake_minutes as i64)
        };
        let status = if on { awake::describe(&s, now) } else { "Off: the PC sleeps as usual.".into() };
        let status = format!("{}{}", status[..1].to_uppercase(), &status[1..]);
        let (open, _) = section_row(ui, &mut self.open_sections, "set-awake", "Keep awake", &status, if on { fg() } else { dim() }, None);
        if open {
            section_body(ui, |ui| {
                setting_row(ui, "Keep the PC awake", &status, |ui| {
                    if let Some(v) = segmented(ui, &[("Off", -1i64), ("On", 0), ("30 min", 30), ("1 h", 60), ("2 h", 120), ("4 h", 240)], current) {
                        s.awake = v >= 0;
                        s.awake_until = (v > 0).then(|| now + Dur::minutes(v));
                        s.awake_minutes = v.max(0) as u32;
                        changed = true;
                    }
                });
                setting_row(ui, "Keep the screen on too", "Only while the PC is kept awake.", |ui| {
                    changed |= toggle(ui, &mut s.awake_screen);
                });
            });
        }

        let (open, _) = section_row(
            ui,
            &mut self.open_sections,
            "set-general",
            "General",
            &format!(
                "Notifications {}{}  ·  start with Windows {}  ·  in Start {}  ·  Copilot key as Right Ctrl {}",
                onoff(s.notifications),
                if s.notifications && s.quiet_hours { format!(", quiet {:02}:00 to {:02}:00", s.quiet_from, s.quiet_to) } else { String::new() },
                onoff(self.startup_enabled),
                onoff(start_menu_link().exists()),
                onoff(s.remap_copilot)
            ),
            dim(),
            None,
        );
        if open {
            section_body(ui, |ui| {
                setting_row(
                    ui,
                    "Notifications",
                    "New problems and findings, a daily reminder while something stays wrong, and warnings such as the update pause ending. One notification per check.",
                    |ui| {
                        changed |= toggle(ui, &mut s.notifications);
                    },
                );
                setting_row(ui, "Quiet hours", "Notifications wait until these hours end, then show as one. Game warnings still show.", |ui| {
                    if s.quiet_hours {
                        for (id, value) in [("quiet-to", &mut s.quiet_to), ("quiet-from", &mut s.quiet_from)] {
                            egui::ComboBox::from_id_salt(id).selected_text(format!("{value:02}:00")).width(80.0).show_ui(ui, |ui| {
                                for h in 0..24u8 {
                                    changed |= ui.selectable_value(value, h, format!("{h:02}:00")).changed();
                                }
                            });
                            if id == "quiet-to" {
                                ui.label(RichText::new("to").color(dim()));
                            }
                        }
                        ui.add_space(12.0);
                    }
                    changed |= toggle(ui, &mut s.quiet_hours);
                });
                setting_row(ui, "Monthly still-running notice", "Once a month, how many checks and findings there were, so you know argus is still watching.", |ui| {
                    changed |= toggle(ui, &mut s.monthly_notice);
                });

                setting_row(ui, "Copilot key as Right Ctrl", "Holds Right Ctrl while the Copilot key is down.", |ui| {
                    changed |= toggle(ui, &mut s.remap_copilot);
                });

                let mut startup = self.startup_enabled;
                setting_row(ui, "Start with Windows", "Runs the tray app when you sign in, so checks happen on their own.", |ui| {
                    if toggle(ui, &mut startup) {
                        if let Err(e) = set_startup_entry(startup) {
                            self.say(format!("Couldn't change Start with Windows: {e}"));
                        }
                        self.startup_enabled = startup_entry_enabled();
                    }
                });
                let mut in_start = start_menu_link().exists();
                setting_row(ui, "Show in Start menu", "Adds argus to Start and to Windows search, with its icon. Only for your account.", |ui| {
                    if toggle(ui, &mut in_start) {
                        self.say(match set_start_menu(in_start) {
                            Ok(()) if in_start => "argus is in Start now. Windows search may take a minute to find it.".into(),
                            Ok(()) => "argus is no longer in Start.".into(),
                            Err(e) => format!("Couldn't change the Start menu entry: {e}"),
                        });
                    }
                });
            });
        }

        if changed {
            let s2 = s.clone();
            let _ = state::update(|st| st.settings = s2);
            self.st.settings = s;
            self.st_mtime = state::modified_time();
        }

        let mut want: Option<Pending> = None;
        let update_note = match (&self.update_job, &self.update) {
            (Some(_), _) => "Checking…".to_string(),
            (_, Some(Ok(Some(r)))) => format!("Version {} is available.", r.version),
            (_, Some(Ok(None))) => "Up to date.".to_string(),
            (_, Some(Err(e))) => format!("Couldn't check: {e}"),
            _ => "Only releases tagged vX.Y.Z count, and nothing installs until you click Update.".to_string(),
        };
        let checking = self.update_job.is_some();
        let (open, act) = section_row(
            ui,
            &mut self.open_sections,
            "set-updates",
            "Updates",
            &format!("argus v{}  ·  {}", update::CURRENT, if self.update.is_none() && !checking { "not checked yet" } else { update_note.trim_end_matches('.') }),
            if matches!(self.update, Some(Ok(Some(_)))) { fg() } else { dim() },
            (!checking).then_some("Check"),
        );
        if act {
            let ctx = ui.ctx().clone();
            self.update_job = Some(spawn_job(&ctx, update::check));
            self.open_sections.insert("set-updates".into());
        }
        if open {
            section_body(ui, |ui| {
                // Checking is the button on the section's line; this row only adds what that line can't hold.
                setting_row(ui, &format!("argus v{}{}", update::CURRENT, update::BUILD), "Only releases tagged vX.Y.Z count, and nothing installs until you click Update.", |ui| {
                    if let Some(Ok(Some(r))) = &self.update {
                        if self.is_running("update") {
                            ui.label(RichText::new("updating…").color(dim()));
                        } else if ui.add(flat_button("Update", true)).clicked() {
                            if let Some(script) = update::install_script(r) {
                                want = Some(Pending {
                                    id: "update".into(),
                                    name: format!("Update argus to v{}", r.version),
                                    kind: "MAINT",
                                    plan: fix::Plan {
                                        summary: "Downloads the release from GitHub, checks it against its published SHA-256, swaps the exe and restarts argus. Settings, checks and the log are kept."
                                            .into(),
                                        action: fix::Action::Script { script, admin: false },
                                    },
                                    wait_minutes: 5,
                                    after: After::RefreshMaint,
                                });
                            }
                        }
                        ui.add_space(10.0);
                        if bordered_button(ui, "Release notes").clicked() {
                            let _ = std::process::Command::new("explorer.exe").arg(&r.page).spawn();
                        }
                    }
                });
                setting_row(ui, "Uninstall argus", "Removes argus and its data from this PC. What it changed in Windows stays as it is.", |ui| {
                    if bordered_button(ui, "Uninstall…").clicked() {
                        self.uninstall_open = true;
                    }
                });
            });
        }
        if want.is_some() {
            self.pending = want;
        }

        let (open, _) = section_row(ui, &mut self.open_sections, "set-credits", "Credits & licences", "Apache License 2.0  ·  IBM Plex typeface  ·  about 160 Rust libraries", dim(), None);
        if !open {
            return;
        }
        ui.label(RichText::new("argus: Apache License 2.0.").color(fg()));
        ui.add(egui::Label::new(RichText::new("argus is provided as is, without warranty of any kind, and you use it at your own risk. Its authors and contributors aren't liable for any damage or data loss from using it, including from fixes, tweaks, removals or deletions you confirm. Read each script before running it. Sections 7 and 8 of the licence are what apply.").color(dim())).wrap());
        ui.add_space(6.0);
        ui.label(RichText::new("Typeface: IBM Plex Sans and IBM Plex Mono, © 2017 IBM Corp., SIL Open Font License 1.1.").color(fg()));
        ui.horizontal(|ui| {
            if bordered_button(ui, if self.show_font_license { "Hide font licence" } else { "Show font licence" }).clicked() {
                self.show_font_license = !self.show_font_license;
            }
        });
        if self.show_font_license {
            egui::Frame::new().stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(10)).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(FONT_LICENSE).monospace().color(dim()).size(12.0)).wrap());
                });
            });
        }
        ui.add_space(10.0);
        ui.label(RichText::new("Built with these Rust libraries:").color(fg()));
        egui::Grid::new("credits").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
            for (name, what, license) in CREDITS {
                ui.label(RichText::new(*name).color(fg()));
                ui.label(RichText::new(format!("{what}  ·  {license}")).color(dim()));
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new("These pull in about 150 smaller libraries, all under permissive licences (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode, Unlicense). Run cargo tree in the source folder for the full list.")
                    .color(dim())
                    .size(12.5),
            )
            .wrap(),
        );
    }

    /// Start-menu apps to add to Graphics per app, with Browse for anything else.
    fn app_picker(&mut self, ctx: &egui::Context) {
        if !self.app_picker {
            return;
        }
        let listed = self.st.settings.gpu_by_power.clone();
        let mut pick: Option<String> = None;
        let mut browse = false;
        let mut close = false;
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("app-picker")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(620.0);
            ui.label(RichText::new("Choose an app").font(semibold(16.0)).color(fg()));
            ui.add_space(10.0);
            filter_box(ui, &mut self.app_search, "Filter apps…");
            ui.add_space(8.0);
            let q = self.app_search.to_lowercase();
            egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| match &self.apps {
                None => {
                    ui.label(RichText::new("Reading the Start menu…").color(dim()));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(format!("Couldn't read the Start menu: {e}")).color(signal()));
                }
                Some(Ok(apps)) => {
                    let w = ui.available_width();
                    for a in apps.iter().filter(|a| q.is_empty() || a.name.to_lowercase().contains(&q) || a.path.to_lowercase().contains(&q)) {
                        let added =
                            listed.iter().any(|l| l.eq_ignore_ascii_case(&a.path)) || listed.iter().any(|l| crate::gpu::targets(l).first().is_some_and(|t| crate::gpu::targets(&a.path).contains(t)));
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 44.0), if added { Sense::hover() } else { Sense::click() });
                        if resp.hovered() && !added {
                            row_highlight(ui, rect);
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let mut row = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(Vec2::new(8.0, 4.0))).layout(Layout::top_down(Align::Min)));
                        row.label(RichText::new(&a.name).color(if added { dim() } else { fg() }));
                        row.add(egui::Label::new(RichText::new(if added { format!("added  ·  {}", a.path) } else { a.path.clone() }).color(dim()).size(12.0)).truncate());
                        if resp.clicked() && !added {
                            pick = Some(a.path.clone());
                        }
                    }
                }
            });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if bordered_button(ui, "Browse for another app").clicked() {
                    browse = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(flat_button("Cancel", false)).clicked() {
                        close = true;
                    }
                });
            });
        });
        if browse {
            self.gpu_pick_job = Some(spawn_job(ctx, crate::gpu::pick_exe));
            close = true;
        }
        if let Some(p) = pick {
            self.gpu_picked = Some(p);
            close = true;
        }
        if close {
            self.app_picker = false;
        }
    }

    /// Apps set to start with Windows, with on/off and a watch for the ones you turned off.
    fn startup_section(&mut self, ui: &mut egui::Ui, want: &mut Option<Pending>) {
        if self.startup.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(3)) {
            self.startup = Some((Instant::now(), startup::list()));
        }
        let list = self.startup.as_ref().map(|(_, l)| l.clone()).unwrap_or_default();
        let busy = self.actions.iter().any(|a| a.after == After::Optimize);
        let running_ids: Vec<String> = self.actions.iter().map(|a| a.id.clone()).collect();
        let mut watch: Option<startup::Entry> = None;
        let mut unwatch: Option<(startup::Entry, String)> = None;
        let on = list.iter().filter(|e| e.enabled).count();
        let summary = if list.is_empty() { "Nothing starts with Windows".to_string() } else { format!("{on} start with Windows  ·  {} off", list.len() - on) };
        let (open, _) = section_row(ui, &mut self.open_sections, "startup", "Startup apps", &summary, dim(), None);
        if open {
            section_body(ui, |ui| {
                for e in &list {
                    let src = e.source();
                    let program = std::path::Path::new(&src).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(src.clone());
                    let desc = format!("{program}  ·  for {}", e.for_whom());
                    let watcher = self.cfg.as_ref().ok().and_then(|c| e.watched_by(c));
                    let w = ui.available_width();
                    let name_w = (w * 0.34).clamp(160.0, 340.0);
                    list_row(ui, |row| {
                        fixed(row, name_w, |ui| {
                            ui.add(egui::Label::new(RichText::new(e.label()).color(fg())).truncate()).on_hover_text(&e.name);
                        });
                        fixed(row, (w - name_w - 330.0).max(80.0), |ui| {
                            ui.add(egui::Label::new(RichText::new(&desc).color(dim())).truncate()).on_hover_text(&src);
                        });
                        row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            fixed(ui, 30.0, |ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(if e.enabled { "on" } else { "off" }).color(if e.enabled { fg() } else { dim() }));
                                });
                            });
                            let label = if e.enabled { "Turn off" } else { "Turn on" };
                            if let startup::Place::Once(_) = e.place {
                                ui.label(RichText::new("runs once").color(dim())).on_hover_text("Windows runs it at the next sign-in and then removes it, usually an installer finishing its work");
                            } else if running_ids.contains(&format!("startup-{}", startup::slug(&e.name))) {
                                busy_note(ui, if e.enabled { "turning off…" } else { "turning on…" });
                            }
                            let once = matches!(e.place, startup::Place::Once(_));
                            if !once && !busy && text_button(ui, label).clicked() {
                                let next = match (&watcher, e.enabled) {
                                    (None, true) => Some(WatchNext::Add(NewCheck::Table(e.check()))),
                                    (Some(id), false) => Some(WatchNext::Remove(id.clone())),
                                    _ => None,
                                };
                                if let Some(n) = next {
                                    self.watch_next.insert(format!("startup-{}", startup::slug(&e.name)), n);
                                }
                                *want = Some(Pending {
                                    id: format!("startup-{}", startup::slug(&e.name)),
                                    name: format!("{} {} at startup", if e.enabled { "Turn off" } else { "Turn on" }, e.name),
                                    kind: "MAINT",
                                    plan: fix::Plan {
                                        summary: format!(
                                            "{} starts with Windows {}. The app and its startup entry stay; only the on/off switch Task Manager uses changes.{}",
                                            e.name,
                                            if e.enabled { "no longer" } else { "again" },
                                            if e.enabled { " If it's running now, it keeps running until you close it." } else { " It starts at your next sign-in." }
                                        ),
                                        action: fix::Action::Script { script: startup::switch_script(e, !e.enabled), admin: e.admin() },
                                    },
                                    wait_minutes: 2,
                                    after: After::Optimize,
                                });
                            }
                            if !e.enabled {
                                ui.add_space(12.0);
                                if let Some(id) = &watcher {
                                    if text_button(ui, "Unwatch").on_hover_text("Removes the check that watches it; the app stays off").clicked() {
                                        unwatch = Some((e.clone(), id.clone()));
                                    }
                                } else if text_button(ui, "Watch").on_hover_text("Adds a check, so argus tells you if it turns back on").clicked() {
                                    watch = Some(e.clone());
                                }
                            }
                        });
                    });
                }
            });
        }
        if let Some(e) = watch {
            let msg = match config::add_check_table(e.check()) {
                Ok(_) => {
                    self.cfg = config::load();
                    state::log("INFO", format!("Startup: watching {}", e.name));
                    format!("Watching {}. argus tells you if it turns back on.", e.name)
                }
                Err(err) => format!("Couldn't add the check: {err}"),
            };
            self.say(msg);
        }
        if let Some((e, id)) = unwatch {
            let msg = match config::remove_check(&id) {
                Ok(_) => {
                    self.cfg = config::load();
                    state::log("INFO", format!("Startup: stopped watching {}", e.name));
                    format!("Stopped watching {}.", e.name)
                }
                Err(err) => format!("Couldn't remove the check: {err}"),
            };
            self.say(msg);
        }
    }

    /// Scheduled tasks, apps' own first, with on/off and a watch for the ones you turned off. Nothing is deleted.
    fn tasks_section(&mut self, ui: &mut egui::Ui, want: &mut Option<Pending>) {
        let summary = match &self.task_list {
            None => "".to_string(),
            Some(Err(_)) => "couldn't list them".to_string(),
            Some(Ok(l)) => {
                let apps: Vec<&tasks::Task> = l.iter().filter(|t| !t.windows()).collect();
                format!("{} from apps  ·  {} off", apps.len(), apps.iter().filter(|t| !t.enabled()).count())
            }
        };
        let (open, _) = section_row(ui, &mut self.open_sections, "tasks", "Scheduled tasks", &summary, dim(), None);
        if !open {
            return;
        }
        if self.task_list.is_none() {
            let ctx = ui.ctx().clone();
            self.scan_tasks(&ctx);
        }
        let busy = self.actions.iter().any(|a| a.after == After::Optimize);
        let running_ids: Vec<String> = self.actions.iter().map(|a| a.id.clone()).collect();
        let mut watch: Option<tasks::Task> = None;
        let mut unwatch: Option<(String, String)> = None;
        let mut refresh = false;
        let watched: Vec<(String, Option<String>, String)> = self
            .cfg
            .as_ref()
            .map(|c| {
                c.checks
                    .iter()
                    .filter_map(|k| match &k.kind {
                        config::Kind::TaskDisabled { task, path } => Some((task.clone(), path.clone(), k.id.clone())),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut show_windows = self.show_windows_tasks;
        section_body(ui, |ui| {
            toolbar(ui, "Turning a task off stops it running on its schedule; it isn't deleted, and turning it on again puts it back.", |ui| {
                if text_button(ui, "Refresh").clicked() {
                    refresh = true;
                }
                ui.add_space(12.0);
                ui.checkbox(&mut show_windows, "Show Windows' own tasks");
            });
            if show_windows {
                ui.add(
                    egui::Label::new(
                        RichText::new("Windows' own tasks keep it updated, backed up and healthy. Turn one off only if you know what it does; tasks for updates and Defender can't be changed.")
                            .color(signal())
                            .size(12.5),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
            }
            let list = match &self.task_list {
                None => {
                    busy_note(ui, "listing tasks…");
                    return;
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(format!("Couldn't list the scheduled tasks: {e}")).color(signal()));
                    return;
                }
                Some(Ok(l)) => l,
            };
            let shown: Vec<&tasks::Task> = list.iter().filter(|t| show_windows || !t.windows()).collect();
            if shown.is_empty() {
                ui.label(RichText::new("No apps have scheduled tasks.").color(dim()));
            }
            for t in shown {
                let w = ui.available_width();
                let name_w = (w * 0.34).clamp(160.0, 340.0);
                let desc = [t.action.as_str(), t.runs.as_str()].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join("  ·  runs as ");
                let hover = format!("{}{}", t.full(), if t.author.is_empty() { String::new() } else { format!("\nMade by {}", t.author) });
                let pid = format!("task-{}", startup::slug(&t.full()));
                let watcher = watched.iter().find(|(n, p, _)| n.eq_ignore_ascii_case(&t.name) && p.as_ref().is_none_or(|p| p.eq_ignore_ascii_case(&t.path))).map(|w| w.2.clone());
                list_row(ui, |row| {
                    fixed(row, name_w, |ui| {
                        ui.add(egui::Label::new(RichText::new(&t.name).color(fg())).truncate()).on_hover_text(&hover);
                    });
                    fixed(row, (w - name_w - 330.0).max(80.0), |ui| {
                        ui.add(egui::Label::new(RichText::new(&desc).color(dim())).truncate()).on_hover_text(&desc);
                    });
                    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        fixed(ui, 30.0, |ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(if t.enabled() { "on" } else { "off" }).color(if t.enabled() { fg() } else { dim() }));
                            });
                        });
                        if running_ids.contains(&pid) {
                            busy_note(ui, if t.enabled() { "turning off…" } else { "turning on…" });
                        } else if t.protected() {
                            ui.label(RichText::new("protected").color(faint())).on_hover_text("Windows doesn't let other programs change this task");
                        } else if !busy && text_button(ui, if t.enabled() { "Turn off" } else { "Turn on" }).clicked() {
                            let next = match (&watcher, t.enabled()) {
                                (None, true) => Some(WatchNext::Add(NewCheck::Table(tasks::check(t)))),
                                (Some(id), false) => Some(WatchNext::Remove(id.clone())),
                                _ => None,
                            };
                            if let Some(n) = next {
                                self.watch_next.insert(pid.clone(), n);
                            }
                            *want = Some(Pending {
                                id: pid.clone(),
                                name: format!("Turn {} the {} task", if t.enabled() { "off" } else { "on" }, t.name),
                                kind: "MAINT",
                                plan: fix::Plan {
                                    summary: format!(
                                        "{} {}. The task stays; only whether it runs changes.",
                                        t.full(),
                                        if t.enabled() { "stops running on its schedule" } else { "runs on its schedule again" }
                                    ),
                                    action: fix::Action::Script { script: tasks::switch_script(&t.path, &t.name, !t.enabled()), admin: true },
                                },
                                wait_minutes: 3,
                                after: After::Optimize,
                            });
                        }
                        if !t.enabled() {
                            ui.add_space(12.0);
                            if let Some(id) = &watcher {
                                if text_button(ui, "Unwatch").on_hover_text("Removes the check that watches it; the task stays off").clicked() {
                                    unwatch = Some((t.name.clone(), id.clone()));
                                }
                            } else if text_button(ui, "Watch").on_hover_text("Adds a check, so argus tells you if it turns back on").clicked() {
                                watch = Some(t.clone());
                            }
                        }
                    });
                });
            }
        });
        self.show_windows_tasks = show_windows;
        if refresh {
            let ctx = ui.ctx().clone();
            self.scan_tasks(&ctx);
        }
        if let Some(t) = watch {
            let msg = match config::add_check_table(tasks::check(&t)) {
                Ok(_) => {
                    self.cfg = config::load();
                    state::log("INFO", format!("Tasks: watching {}", t.full()));
                    format!("Watching the {} task. argus tells you if it turns back on.", t.name)
                }
                Err(err) => format!("Couldn't add the check: {err}"),
            };
            self.say(msg);
        }
        if let Some((name, id)) = unwatch {
            let msg = match config::remove_check(&id) {
                Ok(_) => {
                    self.cfg = config::load();
                    format!("Stopped watching the {name} task.")
                }
                Err(err) => format!("Couldn't remove the check: {err}"),
            };
            self.say(msg);
        }
    }

    /// Windows' optional features with on/off, flagging ones worth turning off and warning before ones apps need.
    fn features_section(&mut self, ui: &mut egui::Ui, want: &mut Option<Pending>) {
        let summary = match &self.features {
            None => String::new(),
            Some(Err(_)) => "couldn't list them".to_string(),
            Some(Ok(l)) => {
                let risky = l.iter().filter(|f| f.on && features::risky(&f.name).is_some()).count();
                format!("{} on  ·  {} off{}", l.iter().filter(|f| f.on).count(), l.iter().filter(|f| !f.on).count(), if risky > 0 { format!("  ·  {risky} worth turning off") } else { String::new() })
            }
        };
        let flagged = matches!(&self.features, Some(Ok(l)) if l.iter().any(|f| f.on && features::risky(&f.name).is_some()));
        let (open, _) = section_row(ui, &mut self.open_sections, "features", "Windows features", &summary, if flagged { signal() } else { dim() }, None);
        if !open {
            return;
        }
        if self.features.is_none() && self.features_job.is_none() {
            self.features_job = Some(spawn_job(ui.ctx(), features::list));
        }
        let busy = self.actions.iter().any(|a| a.after == After::Optimize);
        let running_ids: Vec<String> = self.actions.iter().map(|a| a.id.clone()).collect();
        section_body(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new("The same list as Turn Windows features on or off. Switching needs admin, and some changes finish after a restart. Nothing is removed.").color(dim()).size(12.5),
                )
                .wrap(),
            );
            let mut all = self.show_all_features;
            ui.checkbox(&mut all, "Show the ones that are off");
            self.show_all_features = all;
            ui.add_space(6.0);
            let list = match &self.features {
                None => {
                    busy_note(ui, "listing features…");
                    return;
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(format!("Couldn't list the Windows features: {e}")).color(signal()));
                    return;
                }
                Some(Ok(l)) => l,
            };
            for f in list.iter().filter(|f| all || f.on) {
                let w = ui.available_width();
                let name_w = (w * 0.34).clamp(160.0, 340.0);
                let title = if f.caption.is_empty() { f.name.as_str() } else { f.caption.as_str() };
                let risky = features::risky(&f.name).filter(|_| f.on);
                let id = format!("feature-{}", f.name);
                list_row(ui, |row| {
                    fixed(row, name_w, |ui| {
                        ui.add(egui::Label::new(RichText::new(title).color(fg())).truncate()).on_hover_text(title);
                    });
                    fixed(row, (w - name_w - 330.0).max(80.0), |ui| {
                        let (text, color) = match risky {
                            Some(why) => (why, signal()),
                            None => (f.name.as_str(), dim()),
                        };
                        ui.add(egui::Label::new(RichText::new(text).color(color)).truncate()).on_hover_text(text);
                    });
                    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        fixed(ui, 30.0, |ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(if f.on { "on" } else { "off" }).color(if f.on { fg() } else { dim() }));
                            });
                        });
                        if running_ids.contains(&id) {
                            busy_note(ui, if f.on { "turning off…" } else { "turning on…" });
                        } else if !busy && text_button(ui, if f.on { "Turn off" } else { "Turn on" }).clicked() {
                            let warn = features::needed_by(&f.name).filter(|_| f.on).map(|n| format!(" {n}")).unwrap_or_default();
                            *want = Some(Pending {
                                id: id.clone(),
                                name: format!("Turn {} {title}", if f.on { "off" } else { "on" }),
                                kind: "MAINT",
                                plan: fix::Plan {
                                    summary: format!(
                                        "Turns {title} {} as Turn Windows features on or off does. It can be turned {} again the same way.{warn} Some changes finish after a restart.",
                                        if f.on { "off" } else { "on" },
                                        if f.on { "on" } else { "off" }
                                    ),
                                    action: fix::Action::Script { script: features::switch_script(&f.name, !f.on), admin: true },
                                },
                                wait_minutes: 10,
                                after: After::Optimize,
                            });
                        }
                    });
                });
            }
        });
    }

    fn apps_page(&mut self, ui: &mut egui::Ui) {
        let mut want: Option<Pending> = None;
        self.startup_section(ui, &mut want);
        self.tasks_section(ui, &mut want);
        self.features_section(ui, &mut want);
        if want.is_some() {
            self.pending = want;
        }
        self.preinstalled_section(ui);
        self.tweak_sections(ui, &optimize::Category::BLOAT);
        self.programs_section(ui);
        self.portable_section(ui);
        self.app_updates_section(ui);
    }

    /// What a program left behind, ticked for removal, with Remove, Put back and Close; returns the action to confirm.
    fn traces_block(&mut self, ui: &mut egui::Ui) -> Option<Pending> {
        let mut want: Option<Pending> = None;
        let mut close_left = false;
        let (mut remove_now, mut put_back) = (false, false);
        if let Some((p, found)) = &self.left_behind {
            // A portable program may still be in use, so its list is what belongs to it, the program itself included.
            let portable = self.left_behind_from == "portable";
            let note = match found {
                None if portable => format!("Looking for what belongs to {}…", p.name),
                None => format!("Looking for what {} left behind…", p.name),
                Some(t) if t.is_empty() && portable => format!("argus found nothing it can tell belongs to {}.", p.name),
                Some(t) if t.is_empty() => format!("{} left nothing behind that argus can tell is its own.", p.name),
                Some(t) if portable => format!("{} thing{} belong{} to {}. Untick what you want to keep:", t.len(), if t.len() == 1 { "" } else { "s" }, if t.len() == 1 { "s" } else { "" }, p.name),
                Some(t) => format!("{} left {} thing{} behind:", p.name, t.len(), if t.len() == 1 { "" } else { "s" }),
            };
            let working = self.is_running("remove-traces") || self.is_running("restore-traces");
            let picked = found.iter().flatten().filter(|t| self.trace_pick.contains(&trace_key(t))).count();
            let running = self.left_behind_running;
            toolbar(ui, &note, |ui| {
                if working {
                    busy_note(ui, "working…");
                    return;
                }
                if found.is_some() && bordered_button(ui, "Close").clicked() {
                    close_left = true;
                }
                if self.traces_removed.is_some() {
                    ui.add_space(14.0);
                    if bordered_button(ui, "Put back").on_hover_text("Restore everything the last removal took, from its backup").clicked() {
                        put_back = true;
                    }
                }
                if running {
                    ui.add_space(14.0);
                    busy_note(ui, "it's running; close it to remove it");
                } else if picked > 0 {
                    ui.add_space(14.0);
                    if bordered_button(ui, &format!("Remove {picked}")).clicked() {
                        remove_now = true;
                    }
                }
            });
            for t in found.iter().flatten() {
                list_row(ui, |ui| {
                    let key = trace_key(t);
                    let mut on = self.trace_pick.contains(&key);
                    if ui.checkbox(&mut on, "").changed() {
                        if on {
                            self.trace_pick.insert(key);
                        } else {
                            self.trace_pick.remove(&key);
                        }
                    }
                    fixed(ui, 130.0, |ui| {
                        ui.label(RichText::new(t.kind.label()).color(dim()).size(12.5));
                    });
                    let size = if t.bytes > 0 { format!("  ·  {}", leftovers::human_size(t.bytes)) } else { String::new() };
                    ui.add(egui::Label::new(RichText::new(format!("{}{size}", t.name)).color(fg())).truncate()).on_hover_text(trace_hover(t));
                });
            }
            ui.add_space(10.0);
        }
        if close_left {
            self.left_behind = None;
            self.traces_removed = None;
        }
        if remove_now {
            if let Some((p, Some(found))) = &self.left_behind {
                let items: Vec<traces::Trace> = found.iter().filter(|t| self.trace_pick.contains(&trace_key(t))).cloned().collect();
                let dir = traces::removal_dir(&p.name);
                let admin = items.iter().any(|t| t.admin);
                want = Some(Pending {
                    id: "remove-traces".into(),
                    name: if self.left_behind_from == "portable" { format!("Remove {} and what belongs to it", p.name) } else { format!("Remove what {} left behind", p.name) },
                    kind: "MAINT",
                    plan: fix::Plan {
                        summary: format!(
                            "Removes {}. Folders and shortcuts go to the Recycle Bin; everything else is backed up in {} first, and Put back restores it all.",
                            traces_summary(&items),
                            dir.display()
                        ),
                        action: fix::Action::Script { script: traces::remove_script(&items, &dir), admin },
                    },
                    wait_minutes: 10,
                    after: After::RefreshMaint,
                });
                self.traces_removing = Some((dir, admin));
            }
        }
        if put_back {
            if let (Some((p, _)), Some((dir, admin))) = (&self.left_behind, &self.traces_removed) {
                want = Some(Pending {
                    id: "restore-traces".into(),
                    name: format!("Put back what was removed for {}", p.name),
                    kind: "MAINT",
                    plan: fix::Plan {
                        summary: format!("Restores what the last removal took, from {}.", dir.display()),
                        action: fix::Action::Script { script: traces::restore_script(dir), admin: *admin },
                    },
                    wait_minutes: 10,
                    after: After::RefreshMaint,
                });
            }
        }
        want
    }

    fn portable_section(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let scanning = self.portable_job.is_some();
        let summary = match (&self.portable, scanning) {
            (_, true) => "looking…".to_string(),
            (None, _) => "Not checked yet: it reads the firewall, startup, tasks and services, so it runs when you ask".to_string(),
            (Some(l), _) if l.is_empty() => "none left anything behind".to_string(),
            (Some(l), _) => format!("{} left something behind", l.len()),
        };
        let (open, act) =
            section_row(ui, &mut self.open_sections, "portable", "Portable programs", &summary, dim(), (!scanning).then_some(if self.portable.is_some() { "Check again" } else { "Check" }));
        if act {
            self.scan_portable(&ctx);
            self.open_sections.insert("portable".into());
        }
        let mut want: Option<Pending> = None;
        let mut review: Option<portable::Portable> = None;
        let mut ignore: Option<String> = None;
        let mut unignore = false;
        if open {
            section_body(ui, |ui| {
                ui.label(RichText::new("Programs you ran without installing them, from Downloads or a folder of their own, that set something up outside their folder: firewall rules, startup entries, tasks, services, shortcuts or AppData folders. They may be ones you still use. Review shows what belongs to each, if you want to remove it with a backup; Ignore leaves one you keep out of the list.").color(dim()).size(12.5));
                ui.add_space(6.0);
                if self.left_behind_from == "portable" {
                    if let Some(p) = self.traces_block(ui) {
                        want = Some(p);
                    }
                }
                let Some(list) = &self.portable else { return };
                if !self.st.ignored_portable.is_empty() {
                    let n = self.st.ignored_portable.len();
                    toolbar(ui, &format!("{n} ignored"), |ui| {
                        if bordered_button(ui, "Show them again").clicked() {
                            unignore = true;
                        }
                    });
                }
                let w = ui.available_width();
                let (where_w, act_w) = ((w * 0.45).max(200.0), 200.0);
                let name_w = (w - where_w - act_w - 2.0 * ui.spacing().item_spacing.x).max(140.0);
                for g in list {
                    let gone = !g.exists();
                    ui.horizontal(|ui| {
                        fixed(ui, name_w, |ui| {
                            let tag = if g.running {
                                "  ·  running"
                            } else if gone {
                                "  ·  gone"
                            } else {
                                ""
                            };
                            ui.add(egui::Label::new(RichText::new(format!("{}{tag}", g.name)).color(fg())).truncate()).on_hover_text(if g.company.is_empty() {
                                g.name.clone()
                            } else {
                                format!("{} ({})", g.name, g.company)
                            });
                        });
                        fixed(ui, where_w, |ui| {
                            let place = if g.folder.is_empty() { g.exes[0].clone() } else { g.folder.clone() };
                            ui.add(egui::Label::new(RichText::new(place).color(dim()).size(12.5)).truncate()).on_hover_text(g.exes.join("\n"));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if text_button(ui, "Review").clicked() {
                                review = Some(g.clone());
                            }
                            ui.add_space(12.0);
                            if text_button(ui, "Ignore").on_hover_text("Leave it out of this list; Show them again brings it back").clicked() {
                                ignore = Some(portable::key(g));
                            }
                        });
                    });
                }
            });
        }
        if let Some(g) = review {
            let stand_in = programs::Program {
                key: portable::key(&g),
                scope: programs::Scope::User,
                name: g.name.clone(),
                publisher: g.company.clone(),
                version: String::new(),
                location: g.folder.clone(),
                size_kb: 0,
                uninstall: None,
            };
            self.trace_pick = g.traces.iter().map(trace_key).collect();
            if self.left_behind.as_ref().is_none_or(|(l, _)| l.key != stand_in.key) {
                self.traces_removed = None;
            }
            self.left_behind = Some((stand_in, Some(g.traces.clone())));
            self.left_behind_from = "portable";
            self.left_behind_running = g.running;
        }
        if let Some(k) = ignore {
            let _ = state::update(|s| s.ignored_portable.push(k.clone()));
            self.reload_state();
            if let Some(l) = &mut self.portable {
                l.retain(|g| portable::key(g) != k);
            }
            if self.left_behind_from == "portable" && self.left_behind.as_ref().is_some_and(|(p, _)| p.key == k) {
                self.left_behind = None;
            }
        }
        if unignore {
            let _ = state::update(|s| s.ignored_portable.clear());
            self.reload_state();
            self.scan_portable(&ctx);
        }
        if want.is_some() {
            self.pending = want;
        }
    }

    fn programs_section(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.programs.is_none() {
            self.scan_programs(&ctx);
        }
        let busy = self.actions.iter().any(|a| a.id.starts_with("uninstall-"));
        let summary = match &self.programs {
            None => "listing…".to_string(),
            Some(l) => format!("{} installed", l.len()),
        };
        let (open, act) = section_row(ui, &mut self.open_sections, "programs", "Installed programs", &summary, dim(), (!busy && self.programs_job.is_none()).then_some("Refresh"));
        if act {
            self.scan_programs(&ctx);
        }
        let mut want: Option<Pending> = None;
        let mut find_for: Option<programs::Program> = None;
        let mut uninstall_pick: Option<programs::Program> = None;
        if open {
            section_body(ui, |ui| {
                ui.label(
                    RichText::new(
                        "Desktop programs, as Settings > Apps lists them. Uninstall runs the program's own uninstaller; follow its window, and argus checks afterwards that the program is gone.",
                    )
                    .color(dim())
                    .size(12.5),
                );
                ui.add_space(6.0);
                if self.left_behind_from == "programs" {
                    if let Some(p) = self.traces_block(ui) {
                        want = Some(p);
                    }
                }
                let Some(list) = &self.programs else {
                    ui.label(RichText::new("Listing programs…").color(dim()));
                    return;
                };
                ui.add(egui::TextEdit::singleline(&mut self.program_filter).hint_text("Search by name or publisher").desired_width(320.0));
                ui.add_space(6.0);
                let f = self.program_filter.trim().to_lowercase();
                let shown: Vec<&programs::Program> = list.iter().filter(|p| f.is_empty() || p.name.to_lowercase().contains(&f) || p.publisher.to_lowercase().contains(&f)).collect();
                if shown.is_empty() {
                    ui.label(RichText::new("No program matches.").color(dim()));
                }
                let w = ui.available_width();
                let (pub_w, size_w, act_w) = (300.0, 80.0, 280.0);
                let name_w = (w - pub_w - size_w - act_w - 3.0 * ui.spacing().item_spacing.x).max(160.0);
                for p in shown {
                    let id = p.id();
                    ui.horizontal(|ui| {
                        fixed(ui, name_w, |ui| {
                            let hover = if p.location.is_empty() { p.reg_key() } else { format!("{}\n{}", p.location, p.reg_key()) };
                            ui.add(egui::Label::new(RichText::new(&p.name).color(fg())).truncate()).on_hover_text(hover);
                        });
                        fixed(ui, pub_w, |ui| {
                            let who = [p.publisher.as_str(), p.version.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
                            ui.add(egui::Label::new(RichText::new(who).color(dim()).size(12.5)).truncate());
                        });
                        fixed(ui, size_w, |ui| {
                            if p.size_kb > 0 {
                                ui.label(RichText::new(leftovers::human_size(p.size_kb * 1024)).color(dim()).size(12.5));
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if self.is_running(&id) {
                                busy_note(ui, "uninstalling…");
                            } else if let Some(script) = programs::uninstall_script(p) {
                                if !busy && text_button(ui, "Uninstall").clicked() {
                                    uninstall_pick = Some(p.clone());
                                    let who = if p.admin() { "It needs admin, because it's installed for every account." } else { "It runs as you, because it's installed for your account only." };
                                    want = Some(Pending {
                                        id: id.clone(),
                                        name: format!("Uninstall {}", p.name),
                                        kind: "MAINT",
                                        plan: fix::Plan {
                                            summary: format!("Runs {}'s own uninstaller. Follow its window; argus waits until it has finished and then checks that {} is gone. {who}", p.name, p.name),
                                            action: fix::Action::Script { script, admin: p.admin() },
                                        },
                                        wait_minutes: 60,
                                        after: After::RefreshMaint,
                                    });
                                }
                            } else {
                                if text_button(ui, "Find leftovers").on_hover_text("Look for what it left behind; nothing is removed").clicked() {
                                    find_for = Some(p.clone());
                                }
                                ui.add_space(12.0);
                                ui.label(RichText::new("uninstaller missing").color(dim()).size(12.5)).on_hover_text("The uninstaller this entry names isn't on the PC, so argus won't run it.");
                            }
                        });
                    });
                }
            });
        }
        if let Some(p) = find_for {
            self.find_traces(&ctx, p);
        }
        if want.is_some() {
            self.uninstalling = uninstall_pick;
            self.pending = want;
        }
    }

    fn app_updates_section(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut want_update: Option<Pending> = None;
        let busy = self.actions.iter().any(|a| a.id.starts_with("winget-"));
        let checking = self.app_updates_job.is_some();
        let (summary, color) = match (&self.app_updates, checking, busy) {
            (_, true, _) => ("checking…".to_string(), dim()),
            (_, _, true) => ("updating…".to_string(), dim()),
            (None, ..) => ("Not checked: this goes online, so it runs when you ask".to_string(), dim()),
            (Some(Err(e)), ..) => (e.clone(), signal()),
            (Some(Ok(l)), ..) if l.is_empty() => ("Everything is up to date".to_string(), dim()),
            (Some(Ok(l)), ..) => (format!("{} update{} available", l.len(), if l.len() == 1 { "" } else { "s" }), fg()),
        };
        let (open, act) =
            section_row(ui, &mut self.open_sections, "app-updates", "App updates", &summary, color, (!checking && !busy).then_some(if self.app_updates.is_some() { "Check again" } else { "Check" }));
        if act {
            self.app_updates_job = Some(spawn_job(&ctx, winget::list));
            self.open_sections.insert("app-updates".into());
        }
        if open {
            section_body(ui, |ui| match &self.app_updates {
                None => {
                    ui.label(RichText::new("Apps winget can update. Nothing updates until you press Update.").color(dim()).size(12.5));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(signal()));
                }
                Some(Ok(list)) if list.is_empty() => {
                    ui.label(RichText::new("Everything winget knows about is up to date.").color(dim()));
                }
                Some(Ok(list)) => {
                    let ids: Vec<String> = list.iter().filter(|u| !self.st.settings.winget_skip.contains(&u.id)).map(|u| u.id.clone()).collect();
                    let skipped = list.len() - ids.len();
                    let note = if skipped == 0 { format!("{} can update", ids.len()) } else { format!("{} can update  ·  {skipped} skipped", ids.len()) };
                    toolbar(ui, &note, |ui| {
                        if self.is_running("winget-all") {
                            busy_note(ui, "updating…");
                        } else if !busy && ids.len() > 1 && bordered_button(ui, &format!("Update all {}", ids.len())).clicked() {
                            want_update = Some(winget_pending("winget-all", &format!("Update {} apps", ids.len()), &ids));
                        }
                    });
                    let w = ui.available_width();
                    let (ver_w, src_w, act_w) = (260.0, 70.0, 140.0);
                    let name_w = (w - ver_w - src_w - act_w - 3.0 * ui.spacing().item_spacing.x).max(160.0);
                    let skip_list = self.st.settings.winget_skip.clone();
                    let mut toggle_skip: Option<String> = None;
                    for u in list {
                        let skipped = skip_list.contains(&u.id);
                        let col = if skipped { dim() } else { fg() };
                        ui.horizontal(|ui| {
                            fixed(ui, name_w, |ui| {
                                ui.add(egui::Label::new(RichText::new(&u.name).color(col)).truncate()).on_hover_text(&u.id);
                            });
                            fixed(ui, ver_w, |ui| {
                                ui.add(egui::Label::new(RichText::new(format!("{} → {}", u.version, u.available)).color(dim())).truncate());
                            });
                            fixed(ui, src_w, |ui| {
                                ui.label(RichText::new(if skipped { "skipped" } else { u.source.as_str() }).color(dim()).size(12.5));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if skipped {
                                    if text_button(ui, "Unskip").clicked() {
                                        toggle_skip = Some(u.id.clone());
                                    }
                                    return;
                                }
                                if self.is_running(&format!("winget-{}", u.id)) {
                                    busy_note(ui, "updating…");
                                } else if !busy && text_button(ui, "Update").clicked() {
                                    want_update = Some(winget_pending(&format!("winget-{}", u.id), &format!("Update {}", u.name), std::slice::from_ref(&u.id)));
                                }
                                ui.add_space(12.0);
                                if text_button(ui, "Skip").on_hover_text("Leave this app out of App updates, Update all included").clicked() {
                                    toggle_skip = Some(u.id.clone());
                                }
                            });
                        });
                    }
                    if let Some(id) = toggle_skip {
                        self.toggle_skip(&id);
                    }
                }
            });
        }
        if want_update.is_some() {
            self.pending = want_update;
        }
    }

    fn preinstalled_section(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let mut want: Option<Pending> = None;
        let script = |id: &str, name: &str, script: String, admin: bool, wait: u32| Pending {
            id: id.into(),
            name: name.into(),
            kind: "MAINT",
            plan: fix::Plan { summary: String::new(), action: fix::Action::Script { script, admin } },
            wait_minutes: wait,
            after: After::RefreshMaint,
        };
        if self.store_apps.is_none() {
            self.scan_store_apps(&ctx);
        }
        let watched = self.cfg.as_ref().map(config::watched_removed_apps).unwrap_or_default();
        let unwatched: Vec<String> = self.st.unwatched_apps.iter().filter(|u| !watched.contains(u)).cloned().collect();
        let matches = |part: &str, names: &[&str]| pattern_matches(part, names);
        let summary = match &self.store_apps {
            None => "listing…".to_string(),
            Some(Err(_)) => "can't list Store apps".to_string(),
            Some(Ok(installed)) => {
                let removed = apps::PREINSTALLED
                    .iter()
                    .filter(|p| !p.names.iter().any(|n| installed.iter().any(|i| i.eq_ignore_ascii_case(n))) && watched.iter().chain(unwatched.iter()).any(|w| matches(w, p.names)))
                    .count();
                let others = watched.iter().chain(unwatched.iter()).filter(|w| !apps::PREINSTALLED.iter().any(|p| matches(w, p.names))).count();
                let others = if others == 0 { String::new() } else { format!("  ·  {others} other app{} you watch", if others == 1 { "" } else { "s" }) };
                format!("{} installed  ·  {removed} removed{others}", apps::present(installed).len())
            }
        };
        let removing = self.is_running("remove-apps");
        let label = format!("Remove {}", self.remove_pick.len());
        let (open, act) = section_row(
            ui,
            &mut self.open_sections,
            "preinstalled",
            "Preinstalled apps",
            &summary,
            dim(),
            if removing { Some("removing…") } else { (!self.remove_pick.is_empty()).then_some(label.as_str()) },
        );
        if act {
            let names: Vec<String> = match &self.store_apps {
                Some(Ok(installed)) => apps::present(installed).into_iter().filter(|(p, _)| self.remove_pick.contains(p.label)).flat_map(|(_, n)| n).collect(),
                _ => vec![],
            };
            let labels: Vec<&str> = self.remove_pick.iter().copied().collect();
            let mut p = script("remove-apps", &format!("Remove {}", labels.join(", ")), fix::remove_store_apps_script(&names), true, 15);
            p.plan.summary = "Removes them for all accounts and from the default apps new accounts get. They stay in this list, marked removed, with Open in Store to reinstall. argus tells you if Windows brings one back.".into();
            self.removing = names;
            want = Some(p);
        }
        let mut unwatch: Vec<String> = vec![];
        let mut rewatch: Vec<String> = vec![];
        if open {
            section_body(ui, |ui| {
                ui.label(RichText::new("Apps that come with Windows or the PC. Tick the ones to remove; removing one doesn't affect Windows itself.").color(dim()).size(12.5));
                ui.add_space(6.0);
                let mut used: Vec<String> = vec![];
                match &self.store_apps {
                    None => {
                        ui.label(RichText::new("Listing apps…").color(dim()));
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new(format!("Can't list Store apps: {e}")).color(signal()));
                    }
                    Some(Ok(installed)) => {
                        let mut any = false;
                        let removed_count = apps::PREINSTALLED
                            .iter()
                            .filter(|p| !p.names.iter().any(|n| installed.iter().any(|i| i.eq_ignore_ascii_case(n))) && (watched.iter().chain(unwatched.iter()).any(|w| matches(w, p.names))))
                            .count();
                        for installed_pass in [true, false] {
                            if !installed_pass && removed_count > 0 {
                                ui.add_space(6.0);
                                if bordered_button(ui, &if self.show_removed_apps { format!("Hide {removed_count} removed") } else { format!("Show {removed_count} removed") }).clicked() {
                                    self.show_removed_apps = !self.show_removed_apps;
                                }
                            }
                            let mut group: Option<apps::Group> = None;
                            for p in apps::PREINSTALLED {
                                let inst: Vec<&str> = p.names.iter().copied().filter(|n| installed.iter().any(|i| i.eq_ignore_ascii_case(n))).collect();
                                let w_parts: Vec<String> = watched.iter().filter(|w| matches(w, p.names)).cloned().collect();
                                let u_parts: Vec<String> = unwatched.iter().filter(|u| matches(u, p.names)).cloned().collect();
                                if installed_pass {
                                    used.extend(w_parts.iter().chain(u_parts.iter()).cloned());
                                }
                                if inst.is_empty() && w_parts.is_empty() && u_parts.is_empty() {
                                    continue;
                                }
                                any = true;
                                if installed_pass != !inst.is_empty() || (!installed_pass && !self.show_removed_apps) {
                                    continue;
                                }
                                if !installed_pass {
                                    list_row(ui, |ui| {
                                        // Name and status in columns, so the status lines up whatever the name's length.
                                        let name_w = (ui.available_width() * 0.4).clamp(160.0, 360.0);
                                        fixed(ui, name_w, |ui| {
                                            ui.add(egui::Label::new(RichText::new(p.label).color(dim())).truncate());
                                        });
                                        fixed(ui, 150.0, |ui| {
                                            ui.label(RichText::new(if w_parts.is_empty() { "removed, not watched" } else { "removed, watched" }).color(dim()).size(12.5));
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if w_parts.is_empty() {
                                                if text_button(ui, "Watch again").clicked() {
                                                    rewatch.extend(u_parts.iter().cloned());
                                                }
                                            } else if text_button(ui, "Stop watching").on_hover_text("For an app you want to reinstall and keep").clicked() {
                                                unwatch.extend(w_parts.iter().cloned());
                                            }
                                            ui.add_space(12.0);
                                            if text_button(ui, "Open in Store").on_hover_text("Search the Microsoft Store for it, to reinstall").clicked() {
                                                let url = format!("ms-windows-store://search/?query={}", p.label.replace(' ', "%20").replace('&', "%26"));
                                                let _ = std::process::Command::new("explorer.exe").arg(url).spawn();
                                            }
                                        });
                                    });
                                    continue;
                                }
                                if group != Some(p.group) {
                                    ui.add_space(if group.is_none() { 0.0 } else { 6.0 });
                                    ui.label(RichText::new(p.group.title()).color(dim()).size(12.5).strong());
                                    group = Some(p.group);
                                }
                                ui.horizontal(|ui| {
                                    if !inst.is_empty() {
                                        let mut on = self.remove_pick.contains(p.label);
                                        if ui.checkbox(&mut on, RichText::new(p.label).color(fg())).changed() {
                                            if on {
                                                self.remove_pick.insert(p.label);
                                            } else {
                                                self.remove_pick.remove(p.label);
                                            }
                                        }
                                        if !p.note.is_empty() {
                                            ui.label(RichText::new(p.note).color(fg()).size(12.5));
                                        }
                                        ui.add(egui::Label::new(RichText::new(inst.join(", ")).color(dim()).size(12.5)).truncate());
                                        return;
                                    }
                                    // Name and status in columns, so the status lines up whatever the name's length.
                                    let name_w = (ui.available_width() * 0.4).clamp(160.0, 360.0);
                                    fixed(ui, name_w, |ui| {
                                        ui.add(egui::Label::new(RichText::new(p.label).color(dim())).truncate());
                                    });
                                    fixed(ui, 150.0, |ui| {
                                        ui.label(RichText::new(if w_parts.is_empty() { "removed, not watched" } else { "removed, watched" }).color(dim()).size(12.5));
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if w_parts.is_empty() {
                                            if text_button(ui, "Watch again").clicked() {
                                                rewatch.extend(u_parts.iter().cloned());
                                            }
                                        } else if text_button(ui, "Stop watching").on_hover_text("For an app you want to reinstall and keep").clicked() {
                                            unwatch.extend(w_parts.iter().cloned());
                                        }
                                        ui.add_space(12.0);
                                        if text_button(ui, "Open in Store").on_hover_text("Search the Microsoft Store for it, to reinstall").clicked() {
                                            let url = format!("ms-windows-store://search/?query={}", p.label.replace(' ', "%20").replace('&', "%26"));
                                            let _ = std::process::Command::new("explorer.exe").arg(url).spawn();
                                        }
                                    });
                                });
                            }
                        }
                        if !any {
                            ui.label(RichText::new("None of the usual preinstalled apps are installed.").color(dim()));
                        }
                    }
                }
                // Watched apps that aren't on argus's list, like ones written into checks.toml by hand.
                let mut others: Vec<(String, bool)> =
                    watched.iter().filter(|w| !used.contains(w)).map(|w| (w.clone(), true)).chain(unwatched.iter().filter(|u| !used.contains(u)).map(|u| (u.clone(), false))).collect();
                others.sort_by_key(|(p, _)| p.to_lowercase());
                if !others.is_empty() {
                    // Kept apart from the list above: these aren't preinstalled, they're apps you chose to watch.
                    toolbar(ui, &format!("{} other app{} you watch that aren't on this list", others.len(), if others.len() == 1 { "" } else { "s" }), |ui| {
                        if bordered_button(ui, if self.show_other_apps { "Hide" } else { "Show" }).clicked() {
                            self.show_other_apps = !self.show_other_apps;
                        }
                    });
                }
                if !others.is_empty() && self.show_other_apps {
                    {
                        for (part, on) in &others {
                            let plain = config::plain_part(part);
                            list_row(ui, |ui| {
                                let name_w = (ui.available_width() * 0.4).clamp(160.0, 360.0);
                                fixed(ui, name_w, |ui| {
                                    ui.add(egui::Label::new(RichText::new(&plain).color(dim())).truncate()).on_hover_text(part);
                                });
                                fixed(ui, 150.0, |ui| {
                                    ui.label(RichText::new(if *on { "removed, watched" } else { "removed, not watched" }).color(dim()).size(12.5));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if *on {
                                        if text_button(ui, "Stop watching").clicked() {
                                            unwatch.push(part.clone());
                                        }
                                    } else if text_button(ui, "Watch again").clicked() {
                                        rewatch.push(part.clone());
                                    }
                                    ui.add_space(12.0);
                                    if text_button(ui, "Open in Store").clicked() {
                                        let _ = std::process::Command::new("explorer.exe").arg(format!("ms-windows-store://search/?query={}", plain.replace(' ', "%20"))).spawn();
                                    }
                                });
                            });
                        }
                    }
                }
            });
        }
        if !unwatch.is_empty() {
            self.set_app_watch(&unwatch, false);
        }
        if !rewatch.is_empty() {
            self.set_app_watch(&rewatch, true);
        }

        if want.is_some() {
            self.pending = want;
        }
    }

    fn optimize_page(&mut self, ui: &mut egui::Ui) {
        ui.add(
            egui::Label::new(
                RichText::new("Windows settings that make the PC lighter, safer or more private. Each shows the exact script before it runs; Undo puts back what you had before.").color(dim()),
            )
            .wrap(),
        );
        ui.add_space(10.0);
        self.harmful_section(ui);
        self.tweak_sections(ui, &optimize::Category::ALL);
    }

    /// Settings other tuning tools and guides often change that are worth putting back, each with a Fix.
    fn harmful_section(&mut self, ui: &mut egui::Ui) {
        if self.harmful.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(3)) {
            self.harmful = Some((Instant::now(), harmful::scan()));
        }
        let Some((_, all)) = &self.harmful else { return };
        let ignored_keys = self.st.ignored_harmful.clone();
        let (found, ignored): (Vec<&harmful::Found>, Vec<&harmful::Found>) = all.iter().partition(|f| !ignored_keys.contains(&f.ignore_key()));
        let summary = match (found.len(), ignored.len()) {
            (0, 0) => "nothing found".to_string(),
            (0, i) => format!("nothing new  ·  {i} ignored"),
            (1, 0) => "1 found".to_string(),
            (n, 0) => format!("{n} found"),
            (n, i) => format!("{n} found  ·  {i} ignored"),
        };
        let (open, _) = section_row(ui, &mut self.open_sections, "tweaks-harmful", "Worth undoing", &summary, if found.is_empty() { dim() } else { signal() }, None);
        if !open {
            return;
        }
        let busy = self.actions.iter().any(|a| a.after == After::Optimize);
        let running: Vec<String> = self.actions.iter().map(|a| a.id.clone()).collect();
        let mut want: Option<Pending> = None;
        let mut ignore: Option<(String, bool)> = None;
        let mut show_ignored = self.open_sections.contains("tweaks-harmful-ignored");
        section_body(ui, |ui| {
            ui.add(egui::Label::new(RichText::new("Settings that tuning tools and guides often change, which make Windows slower, less safe or use more power. Fix puts back Windows' default; Ignore hides one you chose on purpose.").color(dim()).size(12.5)).wrap());
            ui.add_space(6.0);
            let shown: Vec<&harmful::Found> = if show_ignored { found.iter().chain(ignored.iter()).copied().collect() } else { found.clone() };
            let rows = shown.into_iter().map(|f| (f.id, f.title.clone(), f.detail.clone(), Some(f))).chain(std::iter::once((
                "boot",
                "Debugging-only timer options at startup".to_string(),
                match &self.st.boot_checked {
                    Some((when, said)) => format!("Checked {}: {said}", when.format("%d %b %H:%M")),
                    None => format!(
                        "Guides set boot options like {} to change the PC's timer; Microsoft documents them for debugging only. Reading them needs admin, so Check looks and removes any that are set.",
                        harmful::BOOT_OPTIONS.join(", ")
                    ),
                },
                None,
            )));
            for (n, (id, title, detail, f)) in rows.enumerate() {
                let is_ignored = f.is_some_and(|f| ignored_keys.contains(&f.ignore_key()));
                hover_block(ui, egui::Id::unique(("harmful", id, n)), |row| {
                    let w = row.available_width();
                    fixed(row, (w - 260.0).max(120.0), |ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&title).color(if is_ignored { dim() } else { fg() }));
                            ui.add(egui::Label::new(RichText::new(&detail).color(dim()).size(12.5)).wrap());
                        });
                    });
                    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let pid = format!("harmful-{id}");
                        if let Some(f) = f {
                            if text_button(ui, if is_ignored { "Unignore" } else { "Ignore" })
                                .on_hover_text(if is_ignored { "Shows it as found again" } else { "Hides it here if you set it on purpose; nothing changes" })
                                .clicked()
                            {
                                ignore = Some((f.ignore_key(), !is_ignored));
                            }
                            ui.add_space(12.0);
                        }
                        if let Some(page) = f.and_then(|f| f.open) {
                            if text_button(ui, "Open Windows Security").clicked() {
                                let _ = std::process::Command::new("explorer.exe").arg(page).spawn();
                            }
                        } else if f.is_some_and(|f| f.fix.is_empty()) {
                            // Reported only: the app's maker has to fix it.
                            ui.label(RichText::new("for the app's maker").color(faint()));
                        } else if running.contains(&pid) {
                            busy_note(ui, "working…");
                        } else if !busy
                            && text_button(
                                ui,
                                if f.is_some() {
                                    "Fix"
                                } else if self.st.boot_checked.is_some() {
                                    "Check again"
                                } else {
                                    "Check"
                                },
                            )
                            .clicked()
                        {
                            let (script, admin, when) = match f {
                                Some(f) => (f.fix.clone(), f.admin, f.when),
                                None => (harmful::boot_script(), true, None),
                            };
                            let summary = match f {
                                Some(_) => format!("Puts back Windows' default. {detail}{}", when.map(|w| format!(" {w}")).unwrap_or_default()),
                                None => {
                                    "Lists the PC's boot options and removes any of the debugging-only timer ones that are set. Nothing else is changed; a removal takes effect after a restart.".into()
                                }
                            };
                            want = Some(Pending {
                                id: pid,
                                name: title.clone(),
                                kind: "MAINT",
                                plan: fix::Plan { summary, action: fix::Action::Script { script, admin } },
                                wait_minutes: 5,
                                after: After::Optimize,
                            });
                        }
                    });
                });
            }
            if !ignored.is_empty() {
                ui.add_space(4.0);
                let label = if show_ignored { "Hide ignored".to_string() } else { format!("Show {} ignored", ignored.len()) };
                if bordered_button(ui, &label).clicked() {
                    show_ignored = !show_ignored;
                }
            }
        });
        if show_ignored {
            self.open_sections.insert("tweaks-harmful-ignored".into());
        } else {
            self.open_sections.remove("tweaks-harmful-ignored");
        }
        if let Some((key, on)) = ignore {
            let _ = state::update(|s| {
                s.ignored_harmful.retain(|k| *k != key);
                if on {
                    s.ignored_harmful.push(key.clone());
                }
            });
            self.reload_state();
        }
        if want.is_some() {
            self.pending = want;
        }
    }

    /// A folding section per category with each tweak's state, Apply, Undo and Watch.
    fn tweak_sections(&mut self, ui: &mut egui::Ui, cats: &[optimize::Category]) {
        if self.tweak_states.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(3)) {
            self.tweak_states = Some((Instant::now(), optimize::TWEAKS.iter().map(optimize::state).collect()));
        }
        let states = self.tweak_states.as_ref().map(|(_, s)| s.clone()).unwrap_or_default();
        let watched: Vec<String> = self.cfg.as_ref().map(|c| c.checks.iter().map(|c| c.id.clone()).collect()).unwrap_or_default();
        let busy = self.actions.iter().any(|a| a.after == After::Optimize);
        let running_ids: Vec<String> = self.actions.iter().map(|a| a.id.clone()).collect();
        let mut want: Option<Pending> = None;
        let mut watch: Option<&'static optimize::Tweak> = None;
        let mut unwatch: Option<&'static optimize::Tweak> = None;
        let mut auto_watch: Option<(String, WatchNext)> = None;

        for &cat in cats {
            let in_cat: Vec<(&'static optimize::Tweak, &optimize::State)> = optimize::TWEAKS.iter().zip(&states).filter(|(t, _)| t.category == cat).collect();
            let applied = in_cat.iter().filter(|(_, s)| **s == optimize::State::On).count();
            let partly_n = in_cat.iter().filter(|(_, s)| **s == optimize::State::Partly).count();
            let partly = partly_n > 0;
            let summary = format!("{applied} of {} applied{}", in_cat.len(), if partly { format!("  ·  {partly_n} partly") } else { String::new() });
            let key = format!("tweaks-{}", cat.title());
            let (open, _) = section_row(ui, &mut self.open_sections, &key, cat.title(), &summary, if partly { signal() } else { dim() }, None);
            if !open {
                continue;
            }
            section_body(ui, |ui| {
                for (t, st) in in_cat {
                    let saved = self.st.tweak_undo.get(t.id).cloned();
                    let mut desc = if t.caution.is_empty() { t.detail.to_string() } else { format!("{} {}", t.detail, t.caution) };
                    // Windows refuses this write from other programs, so Apply could only fail; its own Settings page works.
                    let blocked = optimize::protected_setting(t.id).filter(|_| *st != optimize::State::On && optimize::ucpd_active());
                    if let Some((page, _)) = blocked {
                        desc = format!("{desc} Windows protects this setting from other programs, so argus can't change it: use {page}.");
                    }
                    let pointless = optimize::not_applicable(t.id).filter(|_| *st == optimize::State::Off);
                    if let Some(why) = pointless {
                        desc = format!("{desc} {why}");
                    }
                    let (label, color) = match st {
                        // Open Settings already says where to change it; "not applied" beside it is noise.
                        _ if blocked.is_some() => ("", dim()),
                        optimize::State::Off if optimize::not_applicable(t.id).is_some() => ("not applicable", dim()),
                        optimize::State::On => ("applied", fg()),
                        optimize::State::Partly => ("partly", signal()),
                        optimize::State::Off => ("not applied", dim()),
                    };
                    hover_block(ui, egui::Id::unique(("tweak", t.id)), |row| {
                        let w = row.available_width();
                        fixed(row, (w - 260.0).max(120.0), |ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(t.name).color(fg()));
                                ui.add(egui::Label::new(RichText::new(&desc).color(dim()).size(12.5)).wrap());
                            });
                        });
                        row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            fixed(ui, 80.0, |ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(label).color(color));
                                });
                            });
                            ui.add_space(12.0);
                            if running_ids.contains(&format!("tweak-apply-{}", t.id)) {
                                busy_note(ui, "applying…");
                            } else if running_ids.contains(&format!("tweak-undo-{}", t.id)) {
                                busy_note(ui, "undoing…");
                            }
                            // A power setting whose plan has no default of its own has nothing for Undo to go back to.
                            if *st != optimize::State::Off && (saved.is_some() || t.power.is_none() || !optimize::defaults(t).is_empty()) {
                                let hover = if saved.is_some() { "Puts back what you had before argus changed it" } else { "argus didn't make this change, so Undo sets it to Windows' default" };
                                if !busy && text_button(ui, "Undo").on_hover_text(hover).clicked() {
                                    let (summary, values) = match &saved {
                                        Some(v) => ("Puts back the values from before argus first changed them.", v.clone()),
                                        None => ("argus didn't make this change, so it has nothing earlier to put back. This sets each value to what a fresh Windows has.", optimize::defaults(t)),
                                    };
                                    let summary = match optimize::timing(t) {
                                        Some(when) => format!("{summary} {when}"),
                                        None => summary.to_string(),
                                    };
                                    want = Some(Pending {
                                        id: format!("tweak-undo-{}", t.id),
                                        name: format!("Undo {}", t.name),
                                        kind: "MAINT",
                                        plan: fix::Plan { summary, action: fix::Action::Script { script: optimize::undo_script(&values), admin: t.admin() } },
                                        wait_minutes: 5,
                                        after: After::Optimize,
                                    });
                                }
                                ui.add_space(12.0);
                            }
                            if let Some((_, uri)) = blocked {
                                if text_button(ui, "Open Settings").clicked() {
                                    let _ = std::process::Command::new("explorer.exe").arg(uri).spawn();
                                }
                            } else if *st != optimize::State::On && pointless.is_none() && !busy && text_button(ui, "Apply").clicked() {
                                if optimize::watchable(t) && !watched.iter().any(|w| *w == format!("tweak-{}", t.id)) {
                                    auto_watch = Some((format!("tweak-apply-{}", t.id), WatchNext::Add(NewCheck::Text(optimize::check_toml(t)))));
                                }
                                want = Some(Pending {
                                    id: format!("tweak-apply-{}", t.id),
                                    name: t.name.to_string(),
                                    kind: "MAINT",
                                    plan: fix::Plan { summary: desc.clone(), action: fix::Action::Script { script: optimize::apply_script(t), admin: t.admin() } },
                                    wait_minutes: 5,
                                    after: After::Optimize,
                                });
                            }
                            if *st == optimize::State::On && (optimize::watchable(t) || watched.iter().any(|w| *w == format!("tweak-{}", t.id))) {
                                ui.add_space(12.0);
                                if watched.iter().any(|w| *w == format!("tweak-{}", t.id)) {
                                    if text_button(ui, "Unwatch").on_hover_text("Removes the check; the setting stays as it is").clicked() {
                                        unwatch = Some(t);
                                    }
                                } else if text_button(ui, "Watch").on_hover_text("Adds a check, so argus tells you if Windows turns this back").clicked() {
                                    watch = Some(t);
                                }
                            }
                        });
                    });
                }
            });
        }
        if let Some(t) = unwatch {
            let msg = match config::remove_check(&format!("tweak-{}", t.id)) {
                Ok(_) => {
                    self.cfg = config::load();
                    state::log("INFO", format!("Optimize: stopped watching {}", t.name));
                    format!("Stopped watching {}. The setting itself is unchanged.", t.name)
                }
                Err(e) => format!("Couldn't remove the check: {e}"),
            };
            self.say(msg);
        }
        if let Some(t) = watch {
            let msg = match config::add_check(&optimize::check_toml(t)) {
                Ok(()) => {
                    self.cfg = config::load();
                    state::log("INFO", format!("Optimize: watching {}", t.name));
                    format!("Watching {}. argus tells you if Windows turns it back.", t.name)
                }
                Err(e) => format!("Couldn't add the check: {e}"),
            };
            self.say(msg);
        }
        if let Some((id, w)) = auto_watch {
            self.watch_next.insert(id, w);
        }
        if want.is_some() {
            self.pending = want;
        }
    }

    /// The values argus saved before changing each tweak, with Restore all and Export.
    fn tweak_backups_dialog(&mut self, ctx: &egui::Context) {
        if !self.tweak_backups {
            return;
        }
        let entries: Vec<(String, Vec<optimize::Saved>)> = self.st.tweak_undo.iter().map(|(id, v)| (optimize::find(id).map(|t| t.name.to_string()).unwrap_or_else(|| id.clone()), v.clone())).collect();
        let admin = entries.iter().flat_map(|(_, v)| v).any(|s| fix::reg_needs_admin(&s.path));
        let busy = self.actions.iter().any(|a| a.after == After::Optimize);
        let (mut restore, mut export, mut close) = (false, false, false);
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("tweak-backups")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(720.0);
            ui.label(RichText::new("Tweak backups").font(semibold(16.0)).color(fg()));
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Before argus first changes a tweak, it saves the values you had. Restore all puts every one back; Export saves them as a .reg file and a restore.ps1 that work without argus.",
                    )
                    .color(dim()),
                )
                .wrap(),
            );
            ui.add_space(10.0);
            egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
                for (id, v) in &self.st.tweak_undo {
                    let name = optimize::find(id).map(|t| t.name).unwrap_or(id.as_str());
                    let when = self.st.tweak_saved_at.get(id).map(|t| format!("  ·  saved {}", t.format("%d %b %Y %H:%M"))).unwrap_or_default();
                    ui.label(RichText::new(format!("{name}{when}")).color(fg()));
                    for s in v {
                        let place = if s.path.starts_with("powercfg:") { "Power plan, on battery".to_string() } else { format!("{}\\{}", s.path, s.name) };
                        let line = format!("{place}: {}", optimize::shown(s));
                        ui.add(egui::Label::new(RichText::new(format!("    {line}")).color(dim()).size(12.5)).truncate()).on_hover_text(line);
                    }
                    ui.add_space(6.0);
                }
            });
            ui.add_space(14.0);
            button_row(ui, |ui| {
                if ui.add_enabled(!busy, flat_button("Restore all", true)).clicked() {
                    restore = true;
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Export", false)).clicked() {
                    export = true;
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Close", false)).clicked() {
                    close = true;
                }
            });
        });
        if restore {
            self.pending = Some(Pending {
                id: "tweak-restore-all".into(),
                name: "Restore all tweak backups".into(),
                kind: "MAINT",
                plan: fix::Plan {
                    summary: format!(
                        "Puts back the values you had before argus changed {} tweak{}. Each is restored on its own, so one that fails doesn't stop the rest; backups are kept for any that don't come back. Some take effect only after Explorer restarts, you sign in again or Windows restarts, as each tweak says.",
                        entries.len(),
                        if entries.len() == 1 { "" } else { "s" }
                    ),
                    action: fix::Action::Script { script: optimize::restore_all_script(&entries), admin },
                },
                wait_minutes: 5,
                after: After::Optimize,
            });
            close = true;
        }
        if export {
            let dir = config::data_dir().join("tweak-backups").join(Time::now().format("%Y%m%d-%H%M%S"));
            let msg = match optimize::export(&entries, &dir) {
                Ok(()) => {
                    let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
                    state::log("INFO", format!("Tweak backups exported to {}", dir.display()));
                    format!("Saved to {}: values.reg and restore.ps1.", dir.display())
                }
                Err(e) => format!("Couldn't export: {e}"),
            };
            self.say(msg);
        }
        if close {
            self.tweak_backups = false;
        }
    }

    /// What Uninstall takes away and what it leaves, with Export for tweak backups, which go with the data folder.
    fn uninstall_dialog(&mut self, ctx: &egui::Context) {
        if !self.uninstall_open {
            return;
        }
        let exe = std::env::current_exe().unwrap_or_default();
        let data = config::data_dir();
        let backups = self.st.tweak_undo.len();
        let (mut go, mut export, mut close) = (false, false, false);
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("uninstall")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(640.0);
            ui.label(RichText::new("Uninstall argus").font(semibold(16.0)).color(fg()));
            ui.add_space(8.0);
            ui.label(RichText::new("This goes:").color(fg()));
            for line in uninstall::what_goes(&exe, &data) {
                ui.add(egui::Label::new(RichText::new(format!("·  {line}")).color(dim())).wrap());
            }
            ui.add_space(8.0);
            ui.label(RichText::new("This stays:").color(fg()));
            ui.add(
                egui::Label::new(RichText::new("·  Tweaks you applied, apps you removed, and startup apps and tasks you turned off. Undo them in argus first if you want them back.").color(dim()))
                    .wrap(),
            );
            if backups > 0 {
                ui.add_space(8.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{backups} tweak{} have the values you had before, kept in the data folder. Export saves them to your Desktop as a .reg file and a restore.ps1 that work without argus.",
                            if backups == 1 { "" } else { "s" }
                        ))
                        .color(signal()),
                    )
                    .wrap(),
                );
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if ui.add(flat_button("Uninstall", true)).clicked() {
                    go = true;
                }
                ui.add_space(10.0);
                if backups > 0 && bordered_button(ui, "Export tweak backups").clicked() {
                    export = true;
                }
                ui.add_space(10.0);
                if bordered_button(ui, "Cancel").clicked() {
                    close = true;
                }
            });
        });
        if export {
            let entries: Vec<(String, Vec<optimize::Saved>)> =
                self.st.tweak_undo.iter().map(|(id, v)| (optimize::find(id).map(|t| t.name.to_string()).unwrap_or_else(|| id.clone()), v.clone())).collect();
            // Shell Folders has the Desktop where it really is, say moved into OneDrive.
            let desktop = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
                .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders")
                .and_then(|k| k.get_value::<String, _>("Desktop"))
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|_| std::path::PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Desktop"));
            let dir = desktop.join(format!("argus tweak backups {}", Time::now().format("%Y%m%d-%H%M%S")));
            self.say(match optimize::export(&entries, &dir) {
                Ok(()) => {
                    let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
                    format!("Saved to {}: values.reg and restore.ps1.", dir.display())
                }
                Err(e) => format!("Couldn't export: {e}"),
            });
        }
        if go {
            match uninstall::start(&start_menu_link()) {
                Ok(()) => std::process::exit(0),
                Err(e) => self.say(format!("Couldn't uninstall: {e}")),
            }
            close = true;
        }
        if close {
            self.uninstall_open = false;
        }
    }

    /// The backups Clean up may offer: not the folder a removal that's still running is writing to.
    fn cleanable(&self) -> Vec<config::Stored> {
        config::stored_backups().into_iter().filter(|s| self.traces_removing.as_ref().is_none_or(|(dir, _)| *dir != s.path)).collect()
    }

    /// Every backup argus keeps, to tick old ones and move them to the Recycle Bin.
    fn cleanup_dialog(&mut self, ctx: &egui::Context) {
        let Some((list, mut picked)) = self.cleanup.take() else { return };
        let (mut recycle, mut close) = (false, false);
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("cleanup-backups")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(720.0);
            ui.label(RichText::new("Clean up backups").font(semibold(16.0)).color(fg()));
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new("Tick the ones you no longer need. They go to the Recycle Bin, so you can still get them back from there; Windows may ask you to confirm.").color(dim()),
                )
                .wrap(),
            );
            ui.add_space(10.0);
            let older = config::older_checks_copies(&list, 5);
            if !older.is_empty() && text_button(ui, &format!("Tick all but the newest 5 copies of your checks ({})", older.len())).clicked() {
                picked.extend(older);
            }
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
                for (kind, title) in
                    [(config::StoredKind::Checks, "Copies of your checks"), (config::StoredKind::TweakExport, "Tweak exports"), (config::StoredKind::Removal, "Removal backups (for Put back)")]
                {
                    let items: Vec<&config::Stored> = list.iter().filter(|s| s.kind == kind).collect();
                    ui.add_space(6.0);
                    ui.label(RichText::new(title).font(semibold(14.0)).color(fg()));
                    if items.is_empty() {
                        ui.label(RichText::new("None.").color(dim()).size(12.5));
                    }
                    for s in items {
                        ui.horizontal(|ui| {
                            let mut on = picked.contains(&s.path);
                            if ui.checkbox(&mut on, "").changed() {
                                if on {
                                    picked.insert(s.path.clone());
                                } else {
                                    picked.remove(&s.path);
                                }
                            }
                            fixed(ui, 170.0, |ui| {
                                ui.label(RichText::new(s.when.format("%d %b %Y %H:%M")).color(fg()));
                            });
                            let what = match (kind, s.checks) {
                                (config::StoredKind::Checks, Some(n)) => format!("{n} check{}", if n == 1 { "" } else { "s" }),
                                (config::StoredKind::Checks, None) => "can't be read as checks".into(),
                                _ => s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                            };
                            ui.label(RichText::new(format!("{what}  ·  {}", leftovers::human_size(s.bytes))).color(dim()));
                        });
                    }
                }
            });
            let removals = list.iter().filter(|s| config::can_put_back(s) && picked.contains(&s.path)).count();
            if removals > 0 {
                ui.add_space(8.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{removals} removal backup{} ticked: once gone, Put back and its restore.ps1 can't bring back what that removal took (what it sent to the Recycle Bin stays there).",
                            if removals == 1 { " is" } else { "s are" }
                        ))
                        .color(signal()),
                    )
                    .wrap(),
                );
            }
            ui.add_space(14.0);
            button_row(ui, |ui| {
                let n = picked.len();
                if ui.add_enabled(n > 0, flat_button(&format!("Move {n} to the Recycle Bin"), true)).clicked() {
                    recycle = true;
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Close", false)).clicked() {
                    close = true;
                }
            });
        });
        if recycle {
            let paths: Vec<std::path::PathBuf> = picked.iter().cloned().collect();
            let n = paths.len();
            let result = config::recycle(&paths);
            // Put back for the last removal reads its folder, so it goes along with the folder, once that's gone.
            if self.traces_removed.as_ref().is_some_and(|(dir, _)| paths.contains(dir) && !dir.exists()) {
                self.traces_removed = None;
            }
            let msg = match result {
                Err(e) if e == config::CANCELLED => "Cancelled in Windows' prompt; anything not yet moved is still there.".to_string(),
                Ok(()) => {
                    state::log("INFO", format!("Moved {n} backup{} to the Recycle Bin", if n == 1 { "" } else { "s" }));
                    format!("Moved {n} backup{} to the Recycle Bin.", if n == 1 { "" } else { "s" })
                }
                Err(e) => format!("Couldn't move them all: {e}"),
            };
            self.say(msg);
            self.cleanup = Some((self.cleanable(), Default::default()));
            return;
        }
        if !close {
            self.cleanup = Some((list, picked));
        }
    }

    /// Lists the saved copies of checks.toml; picking one puts it back.
    fn backup_dialog(&mut self, ctx: &egui::Context) {
        if !self.backup_picker {
            return;
        }
        let list = config::backups();
        let mut restore: Option<std::path::PathBuf> = None;
        let mut close = false;
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("backup-modal")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.label(RichText::new("Restore a backup").font(semibold(16.0)).color(fg()));
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new("Puts the chosen copy of your checks back. Your current checks are backed up first, so you can come back to them.").color(dim())).wrap());
            ui.add_space(10.0);
            egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
                for b in &list {
                    ui.horizontal(|ui| {
                        fixed(ui, 200.0, |ui| {
                            ui.label(RichText::new(b.when.format("%d %b %Y %H:%M:%S").to_string()).color(fg()));
                        });
                        match b.checks {
                            Some(n) => {
                                ui.label(RichText::new(format!("{n} check{}", if n == 1 { "" } else { "s" })).color(dim()));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if text_button(ui, "Restore").clicked() {
                                        restore = Some(b.path.clone());
                                    }
                                });
                            }
                            None => {
                                ui.label(RichText::new("can't be read as checks").color(signal()));
                            }
                        }
                    });
                }
            });
            ui.add_space(14.0);
            button_row(ui, |ui| {
                if ui.add(flat_button("Close", false)).clicked() {
                    close = true;
                }
            });
        });
        if let Some(from) = restore {
            let name = from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let msg = match config::restore_backup(&from) {
                Ok(backup) => {
                    state::log("INFO", format!("Checks restored from backups\\{name}"));
                    self.cfg = config::load();
                    match backup {
                        Some(b) => format!("Restored {name}. Your previous checks are in backups\\{}.", b.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()),
                        None => format!("Restored {name}."),
                    }
                }
                Err(e) => format!("Couldn't restore the backup: {e}"),
            };
            self.say(msg);
            close = true;
        }
        if close {
            self.backup_picker = false;
        }
    }

    /// Builds a check from what you pick, so nobody has to write TOML by hand.
    fn add_check_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut a) = self.add_check.take() else { return };
        if a.mode == AddKind::Service && a.services.is_none() && self.services_job.is_none() {
            self.services_job = Some(spawn_job(ctx, checks::service_list));
        }
        if a.mode == AddKind::Task && a.tasks.is_none() && self.tasks_job.is_none() {
            self.tasks_job = Some(spawn_job(ctx, checks::task_list));
        }
        if a.mode == AddKind::StoreApp && a.store_apps.is_none() && self.add_store_job.is_none() {
            self.add_store_job = Some(spawn_job(ctx, apps::installed));
        }
        let (mut add, mut close) = (false, false);
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("add-check")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(720.0);
            ui.label(RichText::new("Add a check").font(semibold(16.0)).color(fg()));
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new("argus tells you when this stops being the way you set it. To watch a startup app, turn it off in Apps and use Watch there.").color(dim())).wrap());
            ui.add_space(10.0);
            let kinds = [
                ("Service", AddKind::Service),
                ("Registry value", AddKind::Registry),
                ("Scheduled task", AddKind::Task),
                ("Free space", AddKind::Disk),
                ("Program", AddKind::Program),
                ("Process", AddKind::Process),
                ("Store app", AddKind::StoreApp),
                ("Update sharing", AddKind::UpdateSharing),
                ("Task gone", AddKind::TaskGone),
                ("Folder", AddKind::Folder),
                ("App setting", AddKind::Json),
            ];
            if let Some(m) = segmented(ui, &kinds, Some(a.mode)) {
                if m != a.mode {
                    a.mode = m;
                    a.search.clear();
                    a.name = add_name(&a);
                }
            }
            ui.add_space(10.0);
            let label = |ui: &mut egui::Ui, text: &str| {
                fixed(ui, 110.0, |ui| {
                    ui.label(RichText::new(text).color(dim()));
                });
            };
            match a.mode {
                AddKind::Service => {
                    filter_box(ui, &mut a.search, "Filter services…");
                    let q = a.search.to_lowercase();
                    egui::ScrollArea::vertical().max_height(200.0).auto_shrink([false, true]).show(ui, |ui| match &a.services {
                        None => {
                            ui.label(RichText::new("Reading services…").color(dim()));
                        }
                        Some(Err(e)) => {
                            ui.label(RichText::new(format!("Couldn't read services: {e}")).color(signal()));
                        }
                        Some(Ok(list)) => {
                            let mut pick = None;
                            for sv in list.iter().filter(|s| q.is_empty() || s.display.to_lowercase().contains(&q) || s.name.to_lowercase().contains(&q)).take(200) {
                                let sel = a.service.as_ref().is_some_and(|x| x.name == sv.name);
                                let r = ui.add(egui::Label::new(RichText::new(format!("{}  ·  {}  ·  {}", sv.display, sv.name, sv.start)).color(if sel { fg() } else { dim() })).sense(Sense::click()));
                                if r.clicked() {
                                    pick = Some(sv.clone());
                                }
                            }
                            if let Some(p) = pick {
                                a.start = if ["Automatic", "Manual", "Disabled"].contains(&p.start.as_str()) { p.start.clone() } else { "Manual".into() };
                                a.service = Some(p);
                                a.name = add_name(&a);
                            }
                        }
                    });
                    if let Some(display) = a.service.as_ref().map(|sv| sv.display.clone()) {
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{display} should start:")).color(fg()));
                            let cur: &'static str = match a.start.as_str() {
                                "Automatic" => "Automatic",
                                "Manual" => "Manual",
                                _ => "Disabled",
                            };
                            if let Some(v) = segmented(ui, &[("Automatic", "Automatic"), ("Manual", "Manual"), ("Disabled", "Disabled")], Some(cur)) {
                                a.start = v.into();
                                a.name = add_name(&a);
                            }
                        });
                    }
                }
                AddKind::Registry => {
                    ui.horizontal(|ui| {
                        label(ui, "Key");
                        ui.add(egui::TextEdit::singleline(&mut a.path).hint_text(r"HKCU\Software\…").desired_width(560.0));
                    });
                    ui.horizontal(|ui| {
                        label(ui, "Value");
                        ui.add(egui::TextEdit::singleline(&mut a.value).desired_width(300.0));
                        if text_button(ui, "Read").clicked() {
                            let cur = checks::reg_read(a.path.trim(), a.value.trim());
                            a.expected = cur.as_ref().map(|v| v.to_string()).unwrap_or_default();
                            a.current = Some(cur);
                            a.name = add_name(&a);
                        }
                    });
                    match &a.current {
                        None => {
                            ui.label(RichText::new("Enter a key under HKCU or HKLM and a value name, then Read.").color(dim()).size(12.5));
                        }
                        Some(None) => {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Not set now. The check wants it to:").color(fg()));
                                if let Some(v) = segmented(ui, &[("Stay unset", false), ("Be set to", true)], Some(a.set_unset)) {
                                    a.set_unset = v;
                                    a.name = add_name(&a);
                                }
                            });
                            if a.set_unset {
                                ui.horizontal(|ui| {
                                    label(ui, "Should be");
                                    if ui.add(egui::TextEdit::singleline(&mut a.expected).hint_text("1").desired_width(300.0)).changed() {
                                        a.name = add_name(&a);
                                    }
                                });
                                ui.label(RichText::new("A whole number from 0 to 4294967295 is compared as a number (DWORD); anything else as text. Fix sets it.").color(dim()).size(12.5));
                            }
                        }
                        Some(Some(checks::RegVal::Bin(_))) => {
                            ui.label(RichText::new("This value is binary data, which checks can't compare.").color(signal()));
                        }
                        Some(Some(_)) => {
                            ui.horizontal(|ui| {
                                label(ui, "Should be");
                                ui.add(egui::TextEdit::singleline(&mut a.expected).desired_width(300.0));
                            });
                        }
                    }
                }
                AddKind::Task => {
                    filter_box(ui, &mut a.search, "Filter tasks…");
                    let q = a.search.to_lowercase();
                    egui::ScrollArea::vertical().max_height(200.0).auto_shrink([false, true]).show(ui, |ui| match &a.tasks {
                        None => {
                            ui.label(RichText::new("Reading scheduled tasks…").color(dim()));
                        }
                        Some(Err(e)) => {
                            ui.label(RichText::new(format!("Couldn't read scheduled tasks: {e}")).color(signal()));
                        }
                        Some(Ok(list)) => {
                            let mut pick = None;
                            for t in list.iter().filter(|t| q.is_empty() || t.name.to_lowercase().contains(&q) || t.path.to_lowercase().contains(&q)).take(200) {
                                let sel = a.task.as_ref().is_some_and(|x| x.name == t.name && x.path == t.path);
                                let r = ui.add(egui::Label::new(RichText::new(format!("{}  ·  {}  ·  {}", t.name, t.path, t.state)).color(if sel { fg() } else { dim() })).sense(Sense::click()));
                                if r.clicked() {
                                    pick = Some(t.clone());
                                }
                            }
                            if let Some(p) = pick {
                                a.task = Some(p);
                                a.name = add_name(&a);
                            }
                        }
                    });
                    if let Some(t) = &a.task {
                        ui.add_space(8.0);
                        let now = if t.state == "Disabled" { "It's off now." } else { "It's on now, so the check reports it until you turn it off (Fix does that)." };
                        ui.add(egui::Label::new(RichText::new(format!("argus tells you if {} is turned on. {now}", t.name)).color(fg())).wrap());
                    }
                }
                AddKind::Disk => {
                    ui.horizontal(|ui| {
                        label(ui, "Drive");
                        let drives = checks::fixed_drives();
                        let opts: Vec<(&str, &str)> = drives.iter().map(|d| (d.as_str(), d.as_str())).collect();
                        if let Some(d) = segmented(ui, &opts, Some(a.drive.as_str())) {
                            a.drive = d.to_string();
                            a.name = add_name(&a);
                        }
                    });
                    ui.horizontal(|ui| {
                        label(ui, "At least");
                        if ui.add(egui::TextEdit::singleline(&mut a.min_gb).desired_width(80.0)).changed() {
                            a.name = add_name(&a);
                        }
                        ui.label(RichText::new("GB free").color(dim()));
                    });
                    if let Some((free, _)) = checks::disk_space(&a.drive) {
                        ui.label(RichText::new(format!("{} has {:.0} GB free now.", a.drive, free as f64 / 1024f64.powi(3))).color(dim()).size(12.5));
                    }
                }
                AddKind::Program => {
                    ui.horizontal(|ui| {
                        label(ui, "Name contains");
                        if ui.add(egui::TextEdit::singleline(&mut a.program).desired_width(400.0)).changed() {
                            a.name = add_name(&a);
                        }
                    });
                    ui.label(RichText::new("argus tells you if an installed program's name, as Settings > Apps shows it, contains this.").color(dim()).size(12.5));
                }
                AddKind::Process => {
                    ui.horizontal(|ui| {
                        label(ui, "Process");
                        if ui.add(egui::TextEdit::singleline(&mut a.process).hint_text("name.exe").desired_width(300.0)).changed() {
                            a.name = add_name(&a);
                        }
                    });
                    ui.label(RichText::new("argus tells you if a program with this file name is running when it checks.").color(dim()).size(12.5));
                }
                AddKind::UpdateSharing => {
                    ui.horizontal(|ui| {
                        label(ui, "Updates from");
                        let opts: Vec<(&str, &str)> = DO_MODES.iter().map(|m| (m.1, m.0)).collect();
                        if let Some(m) = segmented(ui, &opts, Some(a.do_mode.as_str())) {
                            a.do_mode = m.to_string();
                            a.name = add_name(&a);
                        }
                    });
                    ui.add(
                        egui::Label::new(
                            RichText::new("argus tells you if Windows starts getting updates another way, say after an update or a policy changes it. It reads the mode Windows actually uses.")
                                .color(dim())
                                .size(12.5),
                        )
                        .wrap(),
                    );
                }
                AddKind::TaskGone => {
                    ui.horizontal(|ui| {
                        label(ui, "Task name");
                        if ui.add(egui::TextEdit::singleline(&mut a.gone_task).hint_text("OneDrive*").desired_width(300.0)).changed() {
                            a.name = add_name(&a);
                        }
                    });
                    ui.add(
                        egui::Label::new(
                            RichText::new("argus tells you if a scheduled task with this name comes back, in any folder. * matches anything, so OneDrive* catches every OneDrive task.")
                                .color(dim())
                                .size(12.5),
                        )
                        .wrap(),
                    );
                }
                AddKind::Json => {
                    let mut changed = false;
                    ui.horizontal(|ui| {
                        label(ui, "Settings file");
                        changed |= ui.add(egui::TextEdit::singleline(&mut a.json_file).hint_text(r"%LOCALAPPDATA%\App\settings.json").desired_width(480.0)).changed();
                    });
                    ui.horizontal(|ui| {
                        label(ui, "Setting");
                        changed |= ui.add(egui::TextEdit::singleline(&mut a.json_pointer).hint_text("/section/name").desired_width(300.0)).changed();
                    });
                    if changed {
                        a.json_now = json_now(&a.json_file, &a.json_pointer);
                        a.name = add_name(&a);
                    }
                    let note = match (&a.json_now, a.json_file.trim().is_empty() || a.json_pointer.trim().is_empty()) {
                        (_, true) => ("For apps that keep their settings in a JSON file. The setting is a path into it, like /enabled/Peek. %VARIABLES% work in the file name.".to_string(), dim()),
                        (Some(v), _) => (format!("It's {v} now. argus tells you if the app changes it, say after an update."), fg()),
                        (None, _) => ("Nothing readable there: check the file and the path. Only true/false, whole numbers and text can be watched.".to_string(), signal()),
                    };
                    ui.add(egui::Label::new(RichText::new(note.0).color(note.1).size(12.5)).wrap());
                }
                AddKind::Folder => {
                    ui.horizontal(|ui| {
                        label(ui, "Folder");
                        let opts: Vec<(&str, &str)> = FOLDERS.iter().map(|f| (f.0, f.1)).collect();
                        let cur = a.folder.clone();
                        if let Some(f) = segmented(ui, &opts, Some(cur.as_str())) {
                            a.folder = f.to_string();
                            a.folder_at = folder_now(f);
                            a.name = add_name(&a);
                        }
                    });
                    match (&a.folder_at, a.folder.is_empty()) {
                        (_, true) => {}
                        (Some(at), _) => {
                            ui.add(egui::Label::new(RichText::new(format!("It's at {at} now. argus tells you if it moves, say into OneDrive.")).color(fg())).wrap());
                        }
                        (None, _) => {
                            ui.label(RichText::new("Windows has no setting for this folder, so it can't be watched.").color(signal()));
                        }
                    }
                }
                AddKind::StoreApp => {
                    ui.horizontal(|ui| {
                        label(ui, "Package name");
                        ui.add(egui::TextEdit::singleline(&mut a.store_app).hint_text("Microsoft.BingNews").desired_width(400.0));
                    });
                    ui.add(
                        egui::Label::new(
                            RichText::new("argus tells you if Windows installs this app again or adds it back for new accounts. Pick one installed now, or type the package name of one you removed.")
                                .color(dim())
                                .size(12.5),
                        )
                        .wrap(),
                    );
                    let q = a.store_app.trim().to_lowercase();
                    egui::ScrollArea::vertical().max_height(180.0).auto_shrink([false, true]).show(ui, |ui| match &a.store_apps {
                        None => {
                            ui.label(RichText::new("Reading installed Store apps…").color(dim()));
                        }
                        Some(Err(e)) => {
                            ui.label(RichText::new(format!("Couldn't read Store apps: {e}")).color(signal()));
                        }
                        Some(Ok(list)) => {
                            let mut pick = None;
                            for n in list.iter().filter(|n| q.is_empty() || n.to_lowercase().contains(&q)).take(200) {
                                if ui.add(egui::Label::new(RichText::new(n).color(dim())).sense(Sense::click())).clicked() {
                                    pick = Some(n.clone());
                                }
                            }
                            if let Some(p) = pick {
                                a.store_app = p;
                            }
                        }
                    });
                    let installed = a.store_apps.as_ref().and_then(|r| r.as_ref().ok()).is_some_and(|l| l.iter().any(|n| n.eq_ignore_ascii_case(a.store_app.trim())));
                    if installed {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new("It's installed now, so the check reports it until you remove it (Apps → Preinstalled apps, or Settings → Apps).").color(fg())).wrap());
                    }
                }
            }
            // A Store app joins the one check for removed Store apps, which has its own name.
            if a.mode != AddKind::StoreApp {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    label(ui, "Name");
                    ui.add(egui::TextEdit::singleline(&mut a.name).desired_width(560.0));
                });
            }
            let ready = if a.mode == AddKind::StoreApp { store_package(&a.store_app).is_some() } else { !a.name.trim().is_empty() && add_table(&a).is_some() };
            ui.add_space(16.0);
            button_row(ui, |ui| {
                if ui.add_enabled(ready, flat_button("Add", true)).clicked() {
                    add = true;
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Cancel", false)).clicked() {
                    close = true;
                }
            });
        });
        if add && a.mode == AddKind::StoreApp {
            if let Some(typed) = store_package(&a.store_app) {
                // Shown and stored with Windows' own spelling when it's installed.
                let name = a.store_apps.as_ref().and_then(|r| r.as_ref().ok()).and_then(|l| l.iter().find(|n| n.eq_ignore_ascii_case(&typed)).cloned()).unwrap_or(typed);
                let msg = match config::watch_removed_apps(&[config::name_pattern(&name)]) {
                    Ok(()) => {
                        self.cfg = config::load();
                        let _ = state::update(|s| s.unwatched_apps.retain(|u| !config::plain_part(u).eq_ignore_ascii_case(&name)));
                        self.reload_state();
                        state::log("INFO", format!("Watching removed Store app: {name}"));
                        format!("Watching {name}. argus tells you if Windows brings it back.")
                    }
                    Err(e) => format!("Couldn't add it to the watch list: {e}"),
                };
                self.say(msg);
            }
            close = true;
        } else if add {
            if let Some(t) = add_table(&a) {
                let msg = match config::add_check_table(t) {
                    Ok(_) => {
                        self.cfg = config::load();
                        state::log("INFO", format!("Added check: {}", a.name.trim()));
                        format!("Added {}. It runs with the next check.", a.name.trim())
                    }
                    Err(e) => format!("Couldn't add the check: {e}"),
                };
                self.say(msg);
            }
            close = true;
        }
        if !close {
            self.add_check = Some(a);
        }
    }

    /// When the checks file can't be read, usually after editing it by hand: put a good copy back without opening it.
    fn broken_checks(&mut self, ui: &mut egui::Ui, error: &str) {
        // Reading every backup is slow once there are many, so it's done once per error, not every frame.
        // Every restore or preset adds a backup, so a new count means the list changed.
        let count = std::fs::read_dir(config::backups_dir()).map(|d| d.count()).unwrap_or(0);
        if self.last_good.as_ref().is_none_or(|(e, n, _)| e != error || *n != count) {
            self.last_good = Some((error.to_string(), count, config::backups().into_iter().find(|b| b.checks.is_some())));
        }
        let last_good = self.last_good.as_ref().and_then(|(_, _, b)| b.clone());
        ui.label(RichText::new("Your checks can't be read").font(semibold(16.0)).color(signal()));
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(error.lines().next().unwrap_or_default()).color(dim()).size(12.5)).wrap());
        ui.add_space(8.0);
        let hint = match &last_good {
            Some(b) => format!(
                "Until then argus can't run your checks. Restore the last good copy, from {} with {} check{}; the unreadable file is kept in the backups folder.",
                b.when.format("%d %b %Y %H:%M"),
                b.checks.unwrap_or(0),
                if b.checks == Some(1) { "" } else { "s" }
            ),
            None => "Until then argus can't run your checks. There's no earlier copy to restore, so start from a preset; the unreadable file is kept in the backups folder.".into(),
        };
        ui.add(egui::Label::new(RichText::new(hint).color(fg())).wrap());
        ui.add_space(12.0);
        let mut restore = None;
        ui.horizontal(|ui| {
            if let Some(b) = &last_good {
                if bordered_button(ui, "Restore the last good copy").clicked() {
                    restore = Some(b.path.clone());
                }
                ui.add_space(14.0);
            }
            for p in config::PRESETS {
                if bordered_button(ui, &format!("Start from {}", p.name)).on_hover_text(p.description).clicked() {
                    self.preset_confirm = Some(p.id);
                }
                ui.add_space(14.0);
            }
            if text_button(ui, "Open the file").on_hover_text("To fix it by hand; then Settings → Checks → Edit the file (advanced) → Reload").clicked() {
                let _ = std::process::Command::new("notepad.exe").arg(config::checks_file()).spawn();
            }
        });
        if let Some(from) = restore {
            let msg = match config::restore_backup(&from) {
                Ok(_) => {
                    self.cfg = config::load();
                    state::log("INFO", format!("Checks restored from {} after the file couldn't be read", from.display()));
                    "Restored your last good checks. The unreadable file is in the backups folder.".to_string()
                }
                Err(e) => format!("Couldn't restore: {e}"),
            };
            self.say(msg);
        }
    }

    /// Name, group, note and what the check wants; only the fields that changed are written.
    fn edit_check_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.edit_check.take() else { return };
        let (mut save, mut close) = (false, false);
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("edit-check")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(620.0);
            ui.label(RichText::new("Edit check").font(semibold(16.0)).color(fg()));
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(e.kind.describe()).color(dim())).wrap());
            ui.add_space(12.0);
            let field = |ui: &mut egui::Ui, label: &str, text: &mut String| {
                ui.horizontal(|ui| {
                    fixed(ui, 90.0, |ui| {
                        ui.label(RichText::new(label).color(dim()));
                    });
                    ui.add(egui::TextEdit::singleline(text).desired_width(480.0));
                });
            };
            field(ui, "Name", &mut e.name);
            field(ui, "Group", &mut e.group);
            ui.horizontal_top(|ui| {
                fixed(ui, 90.0, |ui| {
                    ui.label(RichText::new("Note").color(dim()));
                });
                ui.add(egui::TextEdit::multiline(&mut e.note).desired_rows(3).desired_width(480.0));
            });
            match &e.kind {
                config::Kind::Service { .. } => {
                    ui.horizontal(|ui| {
                        fixed(ui, 90.0, |ui| {
                            ui.label(RichText::new("Should start").color(dim()));
                        });
                        let cur = ["Automatic", "Manual", "Disabled"].into_iter().find(|s| *s == e.target);
                        if let Some(v) = segmented(ui, &[("Automatic", "Automatic"), ("Manual", "Manual"), ("Disabled", "Disabled")], cur) {
                            e.target = v.into();
                        }
                    });
                }
                config::Kind::DiskFree { .. } => field(ui, "Min GB free", &mut e.target),
                k if k.target().is_some() => field(ui, "Should be", &mut e.target),
                _ => {}
            }
            ui.horizontal_top(|ui| {
                fixed(ui, 90.0, |ui| {
                    ui.label(RichText::new("Fix script").color(dim()));
                });
                ui.vertical(|ui| {
                    ui.add(egui::TextEdit::multiline(&mut e.fix).code_editor().desired_rows(4).desired_width(480.0).hint_text("PowerShell, run when you press Fix"));
                    ui.label(RichText::new("Empty uses argus's own fix for this kind of check; none hides Fix. It's shown to you before it runs, like every fix.").color(dim()).size(12.5));
                    ui.checkbox(&mut e.fix_admin, "Runs as admin");
                });
            });
            if let Some(err) = &e.error {
                ui.add_space(6.0);
                ui.label(RichText::new(err).color(signal()));
            }
            ui.add_space(16.0);
            button_row(ui, |ui| {
                if ui.add_enabled(!e.name.trim().is_empty(), flat_button("Save", true)).clicked() {
                    save = true;
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Cancel", false)).clicked() {
                    close = true;
                }
            });
        });
        if save {
            let old = self.cfg.as_ref().ok().and_then(|c| c.checks.iter().find(|c| c.id == e.id).cloned());
            let mut fields: Vec<(&str, toml::Value)> = vec![];
            let mut target_changed = false;
            let result = (|| -> Result<(), String> {
                let old = old.ok_or("it's no longer among your checks")?;
                for (key, new, was) in [("name", e.name.trim(), old.name.as_str()), ("group", e.group.trim(), old.group.as_str()), ("note", e.note.trim(), old.note.as_str())] {
                    if new != was {
                        fields.push((key, new.into()));
                    }
                }
                let fix = e.fix.trim_end();
                let fix_changed = fix != old.fix.as_deref().unwrap_or("").trim_end() || (!fix.is_empty() && Some(e.fix_admin) != old.fix_admin);
                if let Some((key, was)) = e.kind.target() {
                    if e.target.trim() != was.trim() {
                        fields.push((key, e.kind.target_value(&e.target).map_err(|m| format!("Should be: {m}"))?));
                        target_changed = true;
                    }
                }
                if fields.is_empty() && !fix_changed {
                    return Ok(());
                }
                config::backup_current()?;
                fields.iter().try_for_each(|(k, v)| config::set_check_field(&e.id, k, v))?;
                if fix_changed {
                    if fix.is_empty() {
                        config::remove_check_field(&e.id, "fix")?;
                        config::remove_check_field(&e.id, "fix_admin")?;
                    } else {
                        config::set_check_field(&e.id, "fix", &fix.into())?;
                        config::set_check_field(&e.id, "fix_admin", &e.fix_admin.into())?;
                    }
                    fields.push(("fix", fix.into()));
                }
                Ok(())
            })();
            match result {
                Ok(()) => {
                    if !fields.is_empty() {
                        self.cfg = config::load();
                        state::log("INFO", format!("Edited check: {}", e.name.trim()));
                        if target_changed {
                            // What it reported was against the old value; the next check decides again.
                            let _ = state::update(|s| s.results.retain(|r| r.id != e.id));
                            self.reload_state();
                            self.start_check(ctx);
                        }
                        self.say(format!("Saved {}.", e.name.trim()));
                    }
                    close = true;
                }
                Err(m) => e.error = Some(m),
            }
        }
        if !close {
            self.edit_check = Some(e);
        }
    }

    /// Asks before taking a check out of checks.toml, which is backed up first.
    fn remove_dialog(&mut self, ctx: &egui::Context) {
        let Some((id, name)) = self.remove_confirm.clone() else { return };
        let (mut remove, mut close) = (false, false);
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("remove-check")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.label(RichText::new(format!("Remove \"{name}\"?")).font(semibold(16.0)).color(fg()));
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new("argus stops checking it. Your checks are backed up first, and it stays listed crossed out with Add back. To keep it but stop its notifications, use Mute instead.")
                        .color(dim()),
                )
                .wrap(),
            );
            ui.add_space(18.0);
            button_row(ui, |ui| {
                if ui.add(flat_button("Remove", true)).clicked() {
                    remove = true;
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Cancel", false)).clicked() {
                    close = true;
                }
            });
        });
        if remove {
            let block = config::check_block(&id);
            let msg = match config::backup_current().and_then(|_| config::remove_check(&id)) {
                Ok(true) => {
                    let _ = state::update(|s| {
                        s.results.retain(|r| r.id != id);
                        s.muted.retain(|m| *m != id);
                        if let Some(toml) = block {
                            s.removed_checks.insert(0, state::RemovedCheck { time: Time::now(), name: name.clone(), toml });
                            s.removed_checks.truncate(30);
                        }
                    });
                    self.reload_state();
                    self.cfg = config::load();
                    state::log("INFO", format!("Removed check: {name}"));
                    format!("Removed {name}.")
                }
                Ok(false) => format!("Couldn't remove {name}: it's no longer among your checks."),
                Err(e) => format!("Couldn't remove the check: {e}"),
            };
            self.say(msg);
            if let (Some(t), Some(r)) = (self.toasts.last_mut(), self.st.removed_checks.first().filter(|r| r.name == name).cloned()) {
                if t.text == format!("Removed {name}.") {
                    t.undo = Some(Undo::AddBack(r));
                }
            }
        }
        if remove || close {
            self.remove_confirm = None;
        }
    }

    /// The first time argus runs: which checks to start with, starting with Windows and notifications.
    fn welcome_dialog(&mut self, ctx: &egui::Context) {
        if self.st.setup_done {
            return;
        }
        let (mut preset, mut startup, mut notify, mut in_start) = self.welcome;
        let mut start = false;
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(28));
        egui::Modal::new(egui::Id::unique("welcome")).frame(frame).backdrop_color(Color32::from_black_alpha(200)).show(ctx, |ui| {
            ui.set_width(600.0);
            ui.label(RichText::new("Welcome to argus").font(semibold(20.0)).color(fg()));
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new("argus checks the Windows settings you care about and tells you when Windows changes them back, or brings back apps you removed. It only reads; nothing changes unless you confirm it.").color(dim())).wrap());
            ui.add_space(16.0);
            group_heading(ui, "Start with these checks");
            for p in config::PRESETS {
                ui.add_space(4.0);
                ui.radio_value(&mut preset, p.id, RichText::new(p.name).color(fg()));
                ui.indent(p.id, |ui| {
                    ui.add(egui::Label::new(RichText::new(p.description).color(dim()).size(12.5)).wrap());
                });
            }
            ui.add_space(4.0);
            ui.label(RichText::new("You can switch later in Settings, edit them, or add your own on the Checks tab.").color(dim()).size(12.5));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                toggle(ui, &mut startup);
                ui.label(RichText::new("Start with Windows, so checks run on their own").color(fg()));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                toggle(ui, &mut in_start);
                ui.label(RichText::new("Add argus to Start and Windows search").color(fg()));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                toggle(ui, &mut notify);
                ui.label(RichText::new("Notifications when something changes").color(fg()));
            });
            ui.add_space(16.0);
            ui.horizontal_top(|ui| {
                // Segoe's Warning glyph; a plain "!" where the icon font didn't load.
                let mark = if ICONS.get().copied().unwrap_or(false) { RichText::new('\u{E7BA}').font(icon_font(15.0)) } else { RichText::new("!").font(semibold(15.0)) };
                ui.label(mark.color(signal()));
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new("argus is provided as is, without warranty; you use it at your own risk. Read each script before you confirm it. Details in Settings > Credits & licences.").color(dim()).size(12.5),
                    )
                    .wrap(),
                );
            });
            ui.add_space(14.0);
            button_row(ui, |ui| {
                if ui.add(flat_button("Start", true)).clicked() {
                    start = true;
                }
            });
        });
        self.welcome = (preset, startup, notify, in_start);
        if start {
            let current = config::load().ok().map(|c| c.checks.len());
            let wanted = config::PRESETS.iter().find(|p| p.id == preset);
            // A new install already has the first preset; only write a different one.
            if preset != config::PRESETS[0].id || current.is_none() {
                if let Err(e) = config::apply_preset(preset) {
                    self.say(format!("Couldn't set up the checks: {e}"));
                }
            }
            if let Err(e) = set_startup_entry(startup) {
                self.say(format!("Couldn't change Start with Windows: {e}"));
            }
            self.startup_enabled = startup_entry_enabled();
            // Only added, never removed here: an entry that's already there stays whatever the toggle says.
            if in_start {
                if let Err(e) = set_start_menu(true) {
                    self.say(format!("Couldn't add argus to Start: {e}"));
                }
            }
            let _ = state::update(|s| {
                s.setup_done = true;
                s.settings.notifications = notify;
            });
            state::log("INFO", format!("Set up with the {} checks", wanted.map(|p| p.name).unwrap_or(preset)));
            self.reload_state();
            self.cfg = config::load();
            self.start_check(ctx);
            if self.toasts.is_empty() {
                self.toast(Some("check"), "Running the first check…".into(), false, None);
            }
        }
    }

    /// Asks before a preset replaces checks.toml.
    fn import_dialog(&mut self, ctx: &egui::Context) {
        let Some((path, setup)) = &self.import_confirm else { return };
        let (mut apply, mut close) = (false, false);
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("import-modal")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.label(RichText::new("Import this setup?").font(semibold(16.0)).color(fg()));
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(path).color(dim())).wrap());
            ui.add(egui::Label::new(RichText::new(setup.summary()).color(dim())).wrap());
            ui.add_space(10.0);
            ui.add(egui::Label::new(RichText::new("This replaces your checks, muted checks and settings. Your current checks are copied to the backups folder first.").color(fg())).wrap());
            ui.add_space(18.0);
            button_row(ui, |ui| {
                if ui.add(flat_button("Import", true)).clicked() {
                    apply = true;
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Cancel", false)).clicked() {
                    close = true;
                }
            });
        });
        if apply {
            let (path, setup) = self.import_confirm.take().unwrap();
            let msg = match setup::apply(&setup) {
                Ok(backup) => {
                    state::log("INFO", format!("Setup imported from {path}"));
                    self.cfg = config::load();
                    self.reload_state();
                    match backup {
                        Some(b) => format!("Setup imported. Your previous checks are in backups\\{}.", b.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()),
                        None => "Setup imported.".into(),
                    }
                }
                Err(e) => format!("Couldn't import the setup: {e}"),
            };
            self.say(msg);
        }
        if close {
            self.import_confirm = None;
        }
    }

    fn preset_dialog(&mut self, ctx: &egui::Context) {
        let Some(p) = self.preset_confirm.and_then(|id| config::PRESETS.iter().find(|p| p.id == id)) else { return };
        let (mut apply, mut close) = (false, false);
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("preset-modal")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Use the {} checks?", p.name)).font(semibold(16.0)).color(fg()));
                ui.add_space(6.0);
                if circle_button(ui, "?", 9.0).on_hover_text(format!("What {} checks and changes, in the guide", p.name)).clicked() {
                    let _ = std::process::Command::new("explorer.exe").arg(presets_help(&p.name.to_lowercase().replace(' ', "-"))).spawn();
                }
            });
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(p.description).color(dim())).wrap());
            let watches = p.watches();
            if !watches.is_empty() {
                ui.add_space(8.0);
                ui.label(RichText::new("On top of Basic, it watches these tweaks; each shows as a problem until it's applied, with Fix to apply it:").color(fg()));
                for w in watches {
                    ui.label(RichText::new(format!("·  {w}")).color(dim()).size(12.5));
                }
            }
            ui.add_space(10.0);
            ui.add(egui::Label::new(RichText::new("This replaces your checks. Your current checks are copied to the backups folder first, so you can go back to them.").color(fg())).wrap());
            ui.add_space(18.0);
            button_row(ui, |ui| {
                if ui.add(flat_button("Replace", true)).clicked() {
                    apply = true;
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Cancel", false)).clicked() {
                    close = true;
                }
            });
        });
        if apply {
            let msg = match config::apply_preset(p.id) {
                Ok(backup) => {
                    state::log("INFO", format!("Checks replaced with the {} preset", p.name));
                    self.cfg = config::load();
                    match backup {
                        Some(b) => format!("Now using the {} checks. Your previous checks are in backups\\{}.", p.name, b.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()),
                        None => format!("Now using the {} checks.", p.name),
                    }
                }
                Err(e) => format!("Couldn't switch to the {} checks: {e}", p.name),
            };
            self.say(msg);
        }
        if apply || close {
            self.preset_confirm = None;
        }
    }

    /// Actions that have been running a while, then results, newest at the bottom, over the page's
    /// bottom-right corner.
    fn toasts_overlay(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        // Time minimised or otherwise not drawn doesn't count, so a result is still there when the
        // window comes back.
        let minimised = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let dt = if minimised { Duration::ZERO } else { now.duration_since(self.toast_tick).min(self.toast_wait + Duration::from_millis(500)) };
        self.toast_tick = now;
        self.toast_wait = Duration::ZERO;
        let running: Vec<usize> = (0..self.actions.len()).filter(|&i| !self.actions[i].hidden && self.actions[i].started.elapsed() >= SHOW_RUNNING_AFTER).collect();
        // A quick action only gets its result; one that's still going after a moment shows it's running.
        if let Some(wait) = self.actions.iter().filter(|a| !a.hidden).filter_map(|a| SHOW_RUNNING_AFTER.checked_sub(a.started.elapsed())).min() {
            ctx.request_repaint_after(wait);
        }
        if running.is_empty() && self.toasts.is_empty() {
            return;
        }
        let width = (ctx.content_rect().width() - 280.0).clamp(240.0, 380.0);
        let (mut hide, mut close, mut undo, mut toggle) = (None, None, None, None);
        let mut hovered = vec![false; self.toasts.len()];
        egui::Area::new(egui::Id::unique("toasts")).order(egui::Order::Foreground).anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-24.0, -20.0)).show(ctx, |ui| {
            ui.set_width(width);
            for &i in &running {
                let a = &self.actions[i];
                let last = a.lines.lock().ok().and_then(|l| l.last().cloned());
                toast_card(ui, false, |ui| {
                    ui.horizontal_top(|ui| {
                        fixed_top(ui, (ui.available_width() - 24.0).max(100.0), |ui| {
                            ui.add(egui::Label::new(RichText::new(&a.name).color(fg())).truncate());
                            let status = match &last {
                                Some(l) => format!("running  ·  {}  ·  {l}", elapsed_text(a.started.elapsed())),
                                None => format!("running  ·  {}", elapsed_text(a.started.elapsed())),
                            };
                            ui.add(egui::Label::new(RichText::new(status).color(dim()).size(12.5)).truncate());
                        });
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if text_button(ui, "×").on_hover_text("Hide this; it keeps running").clicked() {
                                hide = Some(i);
                            }
                        });
                    });
                });
            }
            for (i, t) in self.toasts.iter().enumerate() {
                let left = toast_fade(t).saturating_sub(t.seen);
                ui.scope(|ui| {
                    if !t.failed {
                        ui.set_opacity((left.as_secs_f32() / FADE_OUT.as_secs_f32()).min(1.0));
                    }
                    hovered[i] = toast_card(ui, t.failed, |ui| {
                        ui.horizontal_top(|ui| {
                            fixed_top(ui, (ui.available_width() - 24.0).max(100.0), |ui| {
                                ui.add(egui::Label::new(RichText::new(&t.text).color(if t.failed { signal() } else { fg() })).wrap());
                            });
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                if text_button(ui, "×").on_hover_text("Close").clicked() {
                                    close = Some(i);
                                }
                            });
                        });
                        if t.undo.is_some() || !t.lines.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if t.undo.is_some() && link_button(ui, "Undo").clicked() {
                                    undo = Some(i);
                                }
                                if !t.lines.is_empty() {
                                    if t.undo.is_some() {
                                        ui.add_space(12.0);
                                    }
                                    if link_button(ui, if t.expanded { "Hide details" } else { "Show details" }).clicked() {
                                        toggle = Some(i);
                                    }
                                }
                            });
                        }
                        if t.expanded {
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical().max_height(160.0).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| {
                                for l in &t.lines {
                                    ui.add(egui::Label::new(RichText::new(l).monospace().size(12.0).color(dim())).wrap());
                                }
                            });
                        }
                    });
                });
            }
        });
        if let Some(i) = hide {
            self.actions[i].hidden = true;
        }
        if let Some(i) = toggle {
            self.toasts[i].expanded = !self.toasts[i].expanded;
        }
        // Reading it, or its details, holds it in place.
        let counting: Vec<bool> = self.toasts.iter().zip(&hovered).map(|(t, h)| !t.failed && !h && !t.expanded).collect();
        for (t, c) in self.toasts.iter_mut().zip(&counting) {
            if *c {
                t.seen += dt;
            }
        }
        if let Some(i) = undo {
            let t = self.toasts.remove(i);
            if let Some(u) = t.undo {
                self.run_undo(u);
            }
        } else if let Some(i) = close {
            self.toasts.remove(i);
        }
        // Woken only when something is due: the next toast to start fading, smoothly while it fades,
        // and once a second for a running toast's clock. A toast held open asks for nothing.
        let next_fade = self.toasts.iter().zip(&counting).filter(|(_, c)| **c).map(|(t, _)| toast_fade(t).saturating_sub(t.seen)).min();
        self.toasts.retain(|t| t.failed || t.seen < toast_fade(t));
        if let Some(left) = next_fade {
            self.toast_wait = left.saturating_sub(FADE_OUT).max(Duration::from_millis(50));
            ctx.request_repaint_after(self.toast_wait);
        }
        if !running.is_empty() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.pending else { return };
        let mut restore_point = self.restore_point;
        let mut close = false;
        let mut run = false;
        let frame = egui::Frame::new().fill(bg()).stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("fix-modal")).frame(frame).backdrop_color(Color32::from_black_alpha(170)).show(ctx, |ui| {
            ui.set_width(620.0);
            ui.label(RichText::new(&p.name).font(semibold(16.0)).color(fg()));
            ui.add_space(4.0);
            if !p.plan.summary.is_empty() {
                ui.add(egui::Label::new(RichText::new(&p.plan.summary).color(dim())).wrap());
            }

            ui.add_space(14.0);
            match &p.plan.action {
                fix::Action::Open { target } => {
                    ui.label(RichText::new(format!("Opens {target}. You make the change.")).color(fg()));
                }
                fix::Action::Script { script, admin } => {
                    ui.label(RichText::new(if *admin { "Runs as administrator (Windows will ask)." } else { "Runs as you." }).color(fg()));
                    if *admin && p.id.starts_with("tweak-apply-") {
                        ui.add_space(6.0);
                        ui.checkbox(&mut restore_point, "Create a System Restore point first (Windows makes at most one a day)");
                    }
                    ui.add_space(8.0);
                    egui::Frame::new().stroke(Stroke::new(1.0, line())).inner_margin(Margin::same(10)).show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                            let mut text = script.clone();
                            ui.add(egui::TextEdit::multiline(&mut text).code_editor().interactive(false).frame(egui::Frame::NONE).desired_width(f32::INFINITY).desired_rows(1));
                        });
                    });
                }
            }
            ui.add_space(18.0);
            button_row(ui, |ui| {
                let label = if matches!(p.plan.action, fix::Action::Open { .. }) { "Open" } else { "Run" };
                if ui.add(flat_button(label, true)).clicked() {
                    run = true;
                }
                ui.add_space(8.0);
                if ui.add(flat_button("Cancel", false)).clicked() {
                    close = true;
                }
            });
        });
        self.restore_point = restore_point;
        if run {
            let mut p = self.pending.take().unwrap();
            if let Some(tid) = p.id.strip_prefix("tweak-apply-") {
                // The first apply keeps the original values; applying again mustn't overwrite them with tweaked ones.
                if let Some(t) = optimize::find(tid) {
                    let saved = optimize::snapshot(t);
                    let _ = state::update(|s| {
                        s.tweak_undo.entry(t.id.to_string()).or_insert(saved);
                        s.tweak_saved_at.entry(t.id.to_string()).or_insert_with(Time::now);
                    });
                    self.reload_state();
                }
                if let fix::Action::Script { script, admin: true } = &mut p.plan.action {
                    if restore_point {
                        *script = format!("{}\n{script}", optimize::restore_point_before(&format!("argus: before {}", p.name)));
                        // Making a restore point can take minutes, and the wait also covers the admin prompt.
                        p.wait_minutes = p.wait_minutes.max(15);
                    }
                }
            }
            let (id, name, after) = (p.id.clone(), p.name.clone(), p.after);
            let opens = matches!(p.plan.action, fix::Action::Open { .. });
            let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let (sink, repaint) = (lines.clone(), ctx.clone());
            let rx = spawn_job(ctx, move || {
                fix::run(&p.id, &p.name, p.kind, &p.plan, p.wait_minutes, |l| {
                    if let Ok(mut v) = sink.lock() {
                        v.push(l.to_string());
                    }
                    repaint.request_repaint();
                })
            });
            self.actions.push(Running { id, name, after, rx, started: Instant::now(), lines, opens, hidden: false });
        } else if close {
            self.pending = None;
            self.removing.clear();
        }
    }
}

impl App {
    fn title_bar(&self, ui: &mut egui::Ui) {
        use egui::ViewportCommand;
        // Slim, so the page gets the room; the window buttons still span its full height.
        const HEIGHT: f32 = 22.0;
        const CONTROL_WIDTH: f32 = 38.0;
        egui::Panel::top("compact-title-bar").exact_size(HEIGHT).resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(panel())).show(ui, |ui| {
            let rect = ui.max_rect();
            let painter = ui.painter();
            let name = painter.layout_no_wrap(TITLE.to_string(), semibold(12.0), fg());
            let mark = egui::Rect::from_center_size(egui::pos2(rect.left() + 15.0, rect.center().y), Vec2::splat(7.0));
            painter.rect_filled(mark, CornerRadius::same(1), signal());
            painter.galley(egui::pos2(mark.right() + 7.0, rect.center().y - name.size().y / 2.0), name, fg());
            let drag_rect = egui::Rect::from_min_max(egui::pos2(rect.left() + 4.0, rect.top() + 3.0), egui::pos2(rect.right() - 3.0 * CONTROL_WIDTH, rect.bottom() - 1.0));
            let drag = ui.interact(drag_rect, egui::Id::unique("title-drag"), Sense::click_and_drag());
            if drag.double_clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!self.maximized));
            } else if drag.drag_started() {
                ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
            }
            for index in 0..3 {
                let left = rect.right() - (3 - index) as f32 * CONTROL_WIDTH;
                let button = egui::Rect::from_min_size(egui::pos2(left, rect.top()), Vec2::new(CONTROL_WIDTH, HEIGHT));
                let response = ui.interact(button, egui::Id::unique(("title-control", index)), Sense::click());
                if response.hovered() {
                    painter.rect_filled(button, CornerRadius::ZERO, if index == 2 { signal() } else { hover() });
                }
                let color = if index == 2 && response.hovered() { Color32::WHITE } else { dim() };
                let c = button.center();
                let stroke = Stroke::new(1.0, color);
                match index {
                    0 => {
                        painter.line_segment([c + Vec2::new(-4.0, 0.0), c + Vec2::new(4.0, 0.0)], stroke);
                    }
                    1 if self.maximized => {
                        painter.rect_stroke(egui::Rect::from_center_size(c + Vec2::new(1.5, -1.5), Vec2::splat(7.0)), CornerRadius::ZERO, stroke, egui::StrokeKind::Inside);
                        painter.rect_filled(egui::Rect::from_center_size(c + Vec2::new(-1.0, 1.0), Vec2::splat(7.0)), CornerRadius::ZERO, panel());
                        painter.rect_stroke(egui::Rect::from_center_size(c + Vec2::new(-1.0, 1.0), Vec2::splat(7.0)), CornerRadius::ZERO, stroke, egui::StrokeKind::Inside);
                    }
                    1 => {
                        painter.rect_stroke(egui::Rect::from_center_size(c, Vec2::splat(8.0)), CornerRadius::ZERO, stroke, egui::StrokeKind::Inside);
                    }
                    _ => {
                        painter.line_segment([c + Vec2::new(-4.0, -4.0), c + Vec2::new(4.0, 4.0)], stroke);
                        painter.line_segment([c + Vec2::new(-4.0, 4.0), c + Vec2::new(4.0, -4.0)], stroke);
                    }
                }
                if response.clicked() {
                    ui.ctx().send_viewport_cmd(match index {
                        0 => ViewportCommand::Minimized(true),
                        1 => ViewportCommand::Maximized(!self.maximized),
                        _ => ViewportCommand::Close,
                    });
                }
            }
        });
    }

    fn resize_border(&self, ctx: &egui::Context) {
        use egui::{CursorIcon, ResizeDirection, ViewportCommand};
        if self.maximized {
            return;
        }
        let rect = ctx.content_rect();
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        if !rect.contains(pos) {
            return;
        }
        let left = pos.x < rect.left() + 4.0;
        let right = pos.x > rect.right() - 4.0;
        let top = pos.y < rect.top() + 3.0;
        let bottom = pos.y > rect.bottom() - 4.0;
        let (direction, cursor) = match (left, right, top, bottom) {
            (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
            (_, true, true, _) => (ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
            (true, _, _, true) => (ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
            (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
            (true, _, _, _) => (ResizeDirection::West, CursorIcon::ResizeHorizontal),
            (_, true, _, _) => (ResizeDirection::East, CursorIcon::ResizeHorizontal),
            (_, _, true, _) => (ResizeDirection::North, CursorIcon::ResizeVertical),
            (_, _, _, true) => (ResizeDirection::South, CursorIcon::ResizeVertical),
            _ => return,
        };
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let (size, maximized) = (self.size, self.maximized);
        let _ = state::update(|s| {
            s.window_size = Some(size);
            s.window_maximized = maximized;
        });
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        ctx.input(|i| {
            let v = i.viewport();
            if let Some(m) = v.maximized {
                self.maximized = m;
            }
            if let (Some(r), false) = (v.inner_rect, self.maximized) {
                self.size = [r.width(), r.height()];
            }
        });
        self.resize_border(&ctx);
        self.title_bar(ui);
        egui::Panel::left("nav").exact_size(196.0).resizable(false).show_separator_line(false).frame(egui::Frame::new().fill(panel()).inner_margin(Margin::symmetric(8, 18))).show(ui, |ui| {
            self.sidebar(ui);
        });
        // The title bar and sidebar form one frame in the sidebar's colour, with the page set into it
        // under a rounded corner, so there's no separate strip or line along the top.
        egui::CentralPanel::default().frame(egui::Frame::new().fill(panel())).show(ui, |ui| {
            egui::Frame::new().fill(bg()).corner_radius(CornerRadius { nw: 10, ne: 0, sw: 0, se: 0 }).inner_margin(Margin { left: 36, right: 14, top: 22, bottom: 18 }).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.tab.title()).font(semibold(30.0)).color(fg()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(scroll_strip(ui));
                        if circle_button(ui, "?", 13.0).on_hover_text(format!("Help for {}: opens the guide on GitHub", self.tab.title())).clicked() {
                            let _ = std::process::Command::new("explorer.exe").arg(self.tab.help_url()).spawn();
                        }
                    });
                });
                ui.add_space(14.0);
                // Checks shows the error with ways to recover; elsewhere a line points there.
                if self.cfg.is_err() && self.tab != Tab::Checks {
                    let mut go = false;
                    ui.horizontal(|ui| {
                        fixed(ui, (ui.available_width() - 200.0).max(200.0), |ui| {
                            ui.add(egui::Label::new(RichText::new("Your checks can't be read, so argus isn't checking anything.").color(signal())).wrap());
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(scroll_strip(ui));
                            go = text_button(ui, "Open Checks to fix it").clicked();
                        });
                    });
                    if go {
                        self.tab = Tab::Checks;
                    }
                    ui.add_space(8.0);
                }
                // A newer version the tray found, until you update or say Not now for that version.
                let newer = self.st.update_notified.clone().filter(|v| update::is_newer(v) && self.st.update_dismissed.as_deref() != Some(v.as_str()));
                if let Some(v) = newer {
                    let (mut see, mut later) = (false, false);
                    ui.horizontal(|ui| {
                        fixed(ui, (ui.available_width() - 240.0).max(200.0), |ui| {
                            ui.add(egui::Label::new(RichText::new(format!("argus {v} is available. You have {}.", update::CURRENT)).color(fg())).wrap());
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(scroll_strip(ui));
                            later = text_button(ui, "Not now").on_hover_text("Hides this until the next version").clicked();
                            ui.add_space(12.0);
                            see = text_button(ui, "See update").clicked();
                        });
                    });
                    if see {
                        self.tab = Tab::Settings;
                        self.open_sections.insert("set-updates".into());
                        if self.update_job.is_none() {
                            self.update_job = Some(spawn_job(&ctx, update::check));
                        }
                    }
                    if later {
                        let _ = state::update(|s| s.update_dismissed = Some(v.clone()));
                        self.reload_state();
                    }
                    ui.add_space(8.0);
                }
                match self.tab {
                    Tab::Log => self.log_page(ui),
                    tab => {
                        // When the page fits and there's no scroll bar, the bar's strip is left empty anyway, so the
                        // right edge stays level with the (?) above and doesn't jump when a section opens.
                        let strip = scroll_strip(ui);
                        let bar_id = egui::Id::unique(("page-scrolls", tab.title()));
                        let scrolls = ui.ctx().data(|d| d.get_temp::<bool>(bar_id)).unwrap_or(false);
                        let out = egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            if !scrolls {
                                ui.set_max_width(ui.available_width() - strip);
                            }
                            match tab {
                                Tab::Home => self.overview_page(ui),
                                Tab::Checks => self.checks_page(ui),
                                Tab::Findings => self.findings_page(ui),
                                Tab::Apps => self.apps_page(ui),
                                Tab::System => {
                                    self.maintenance_page(ui);
                                    self.cleanup_page(ui);
                                }
                                Tab::Tweaks => self.optimize_page(ui),
                                Tab::Activity => self.activity_page(ui),
                                _ => self.settings_page(ui),
                            }
                        });
                        let now_scrolls = out.content_size.y > out.inner_rect.height() + 1.0;
                        if now_scrolls != scrolls {
                            ui.ctx().data_mut(|d| d.insert_temp(bar_id, now_scrolls));
                            ui.ctx().request_repaint();
                        }
                    }
                }
            });
        });
        self.confirm_dialog(&ctx);
        self.app_picker(&ctx);
        self.preset_dialog(&ctx);
        self.import_dialog(&ctx);
        self.backup_dialog(&ctx);
        self.tweak_backups_dialog(&ctx);
        self.uninstall_dialog(&ctx);
        self.cleanup_dialog(&ctx);
        self.add_check_dialog(&ctx);
        self.edit_check_dialog(&ctx);
        self.remove_dialog(&ctx);
        self.welcome_dialog(&ctx);
        self.toasts_overlay(&ctx);
    }
}

trait UnderlineIf {
    fn underline_if(self, on: bool) -> Self;
}

impl UnderlineIf for RichText {
    fn underline_if(self, on: bool) -> Self {
        if on {
            self.underline()
        } else {
            self
        }
    }
}

fn separator(ui: &mut egui::Ui) {
    ui.add_space(22.0);
}

fn kv(ui: &mut egui::Ui, key: &str, value: &str, bad: bool) {
    let key_w = LABEL_W.min(ui.available_width() * 0.4);
    ui.horizontal_top(|ui| {
        fixed_top(ui, key_w, |ui| {
            ui.add(egui::Label::new(RichText::new(key).color(dim())).wrap());
        });
        ui.add(egui::Label::new(RichText::new(value).color(if bad { signal() } else { fg() })).wrap());
    });
}

fn ago(now: Time, t: Time) -> String {
    let d = now - t;
    let when = t.format("%d %b %H:%M");
    match (d.num_days(), d.num_hours(), d.num_minutes()) {
        (days, _, _) if days >= 2 => format!("{when} ({days} days ago)"),
        (1, _, _) => format!("{when} (yesterday)"),
        (_, h, _) if h >= 1 => format!("{when} ({h} h ago)"),
        (_, _, m) => format!("{when} ({} min ago)", m.max(0)),
    }
}

/// A readable name for a driver's device class, and whether it's main hardware shown by default.
fn driver_kind(class: &str) -> (&'static str, bool) {
    match class.to_ascii_lowercase().as_str() {
        "display" => ("Display", true),
        "net" => ("Network", true),
        "media" => ("Audio", true),
        "bluetooth" => ("Bluetooth", true),
        "camera" | "image" => ("Camera", true),
        "biometric" => ("Fingerprint", true),
        "firmware" => ("Firmware", true),
        "scsiadapter" | "hdc" | "diskdrive" => ("Storage", true),
        "audioprocessingobject" => ("Audio effects", false),
        "softwarecomponent" | "softwaredevice" => ("Software", false),
        "system" => ("System", false),
        "usb" => ("USB", false),
        _ => ("Other", false),
    }
}

/// A setting: title and explanation on the left, its control on the right.
fn setting_row(ui: &mut egui::Ui, title: &str, desc: &str, control: impl FnOnce(&mut egui::Ui)) {
    let w = ui.available_width();
    ui.add_space(10.0);
    if w < 760.0 {
        // Too narrow for side by side: the control goes under its text instead of over it.
        ui.label(RichText::new(title).color(fg()));
        ui.add(egui::Label::new(RichText::new(desc).color(dim()).size(12.5)).wrap());
        ui.add_space(4.0);
        ui.horizontal(control);
        ui.add_space(8.0);
        return;
    }
    // The control gets what it needs up to 420 px; the text takes the rest, so it doesn't wrap early.
    let control_w = (w * 0.42).min(420.0);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(Vec2::new((w - control_w).max(240.0), 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width((w - control_w).max(240.0));
            ui.label(RichText::new(title).color(fg()));
            ui.add(egui::Label::new(RichText::new(desc).color(dim()).size(12.5)).wrap());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
    ui.add_space(8.0);
}

/// An on/off switch. Returns true when flipped.
fn toggle(ui: &mut egui::Ui, on: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(38.0, 22.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        *on = !*on;
    }
    let p = ui.painter();
    let radius = CornerRadius::same(11);
    let knob_x = if *on { rect.right() - 11.0 } else { rect.left() + 11.0 };
    if *on {
        p.rect_filled(rect, radius, fg());
        p.circle_filled(egui::pos2(knob_x, rect.center().y), 7.0, bg());
    } else {
        p.rect_stroke(rect, radius, Stroke::new(1.0, if resp.hovered() { fg() } else { dim() }), egui::StrokeKind::Inside);
        p.circle_filled(egui::pos2(knob_x, rect.center().y), 6.0, if resp.hovered() { fg() } else { dim() });
    }
    resp.clicked()
}

/// A row of choices with the selected one highlighted. Returns the newly picked value.
fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, options: &[(&str, T)], selected: Option<T>) -> Option<T> {
    segmented_tips(ui, options, selected, &[])
}

/// What a theme looks like, shown when hovering it in Settings.
fn theme_tip(id: &str) -> &'static str {
    match id {
        "ink" => "Near-black with red",
        "ember" => "Warm greys with amber",
        "harbor" => "Cool blue-greys, like Windows",
        "paper" => "Light, the default",
        _ => "",
    }
}

/// `segmented`, with `tips[i]` shown when hovering option `i`.
fn segmented_tips<T: PartialEq + Copy>(ui: &mut egui::Ui, options: &[(&str, T)], selected: Option<T>, tips: &[&str]) -> Option<T> {
    let mut picked = None;
    egui::Frame::new().stroke(Stroke::new(1.0, line())).corner_radius(CornerRadius::same(5)).inner_margin(Margin::same(2)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.horizontal(|ui| {
            // Inside a right-to-left row the cells are placed from the right, so feed them reversed.
            let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
            let mut order: Vec<(usize, &(&str, T))> = options.iter().enumerate().collect();
            if rtl {
                order.reverse();
            }
            for (i, (label, value)) in order {
                let sel = selected == Some(*value);
                let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.5), fg());
                let (rect, resp) = ui.allocate_exact_size(galley.size() + Vec2::new(22.0, 10.0), Sense::click());
                if sel {
                    ui.painter().rect_filled(rect, CornerRadius::same(3), line());
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(3), hover());
                }
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let color = if sel || resp.hovered() { fg() } else { dim() };
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, *label, FontId::proportional(13.5), color);
                let clicked = resp.clicked();
                if let Some(tip) = tips.get(i) {
                    resp.on_hover_text(*tip);
                }
                if clicked && !sel {
                    picked = Some(*value);
                }
            }
        });
    });
    picked
}

fn short_ago(now: Time, t: Time) -> String {
    let d = now - t;
    match (d.num_days(), d.num_hours()) {
        (days, _) if days >= 1 => format!("{days} day{} ago", if days == 1 { "" } else { "s" }),
        (_, h) if h >= 1 => format!("{h} h ago"),
        _ => "just now".into(),
    }
}

fn group_heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(12.5).color(dim()).extra_letter_spacing(1.2));
    ui.add_space(2.0);
}

fn fixed(ui: &mut egui::Ui, w: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(w, ROW_H), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(w);
        add(ui);
    });
}

fn filter_box(ui: &mut egui::Ui, text: &mut String, hint: &str) {
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(text).hint_text(RichText::new(hint).color(dim())).desired_width(220.0).frame(egui::Frame::NONE));
        let y = r.rect.bottom() + 2.0;
        ui.painter().line_segment([egui::pos2(r.rect.left(), y), egui::pos2(r.rect.right(), y)], Stroke::new(1.0, if r.has_focus() { dim() } else { line() }));
        if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
            r.request_focus();
        }
        if !text.is_empty() && text_button(ui, "×").on_hover_text("Clear").clicked() {
            text.clear();
        }
    });
}

fn fixed_top(ui: &mut egui::Ui, w: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(w, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(w);
        add(ui);
    });
}

thread_local! {
    static FAINT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While on, text buttons draw faint: rows keep their buttons visible but quiet until hovered.
fn faint_buttons(on: bool) {
    FAINT.with(|f| f.set(on));
}

fn text_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let color = if FAINT.with(|f| f.get()) { faint() } else { fg() };
    let r = ui.add(egui::Label::new(RichText::new(label).color(color)).sense(Sense::click()));
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let y = r.rect.bottom() + 1.0;
        ui.painter().line_segment([egui::pos2(r.rect.left(), y), egui::pos2(r.rect.right(), y)], Stroke::new(1.0, dim()));
    }
    r
}

/// How much room the page scroll bar takes at the right, gaps included.
fn scroll_strip(ui: &egui::Ui) -> f32 {
    let sc = &ui.style().spacing.scroll;
    sc.bar_width + sc.bar_inner_margin + sc.bar_outer_margin
}

/// A choice among a few filters: underlined when chosen, and brighter and underlined under the pointer.
fn filter_link(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let id = egui::Id::unique(("filter-link", label));
    let hovered = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let r = ui.add(egui::Label::new(RichText::new(label).color(if selected || hovered { fg() } else { dim() }).underline_if(selected || hovered)).sense(Sense::click()));
    ui.ctx().data_mut(|d| d.insert_temp(id, r.hovered()));
    if r.hovered() != hovered {
        ui.ctx().request_repaint();
    }
    r
}

/// For actions on a whole section or list, which need to stand out from the per-row links.
fn bordered_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let r = ui.add(flat_button(label, false));
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r
}

fn flat_button(label: &str, primary: bool) -> egui::Button<'_> {
    let b = egui::Button::new(RichText::new(label).color(if primary { bg() } else { fg() })).corner_radius(CornerRadius::same(2)).min_size(Vec2::new(72.0, 28.0));
    // A plain button takes the theme's colours, which change on hover; setting its own would freeze them.
    if primary {
        b.fill(fg()).stroke(Stroke::new(1.0, fg()))
    } else {
        b
    }
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let load = |f: &str| std::fs::read(format!(r"{windir}\Fonts\{f}")).ok();
    let mut add = |name: &str, bytes: Vec<u8>| {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
    };
    // Segoe UI Symbol covers glyphs Plex lacks.
    add("plex", include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf").to_vec());
    add("plex-semi", include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf").to_vec());
    add("plex-mono", include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf").to_vec());
    let sym = load("seguisym.ttf").map(|b| add("symbols", b)).is_some();
    let icons = load("SegoeIcons.ttf").or_else(|| load("segmdl2.ttf")).map(|b| add("icons", b)).is_some();
    let _ = ICONS.set(icons);

    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "plex".into());
    if sym {
        prop.push("symbols".into());
    }
    let prop = prop.clone();
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "plex-mono".into());
    let mut semi_fam = vec!["plex-semi".to_string()];
    semi_fam.extend(prop.clone());
    fonts.families.insert(FontFamily::Name("semi".into()), semi_fam);
    let mut icon_fam = if icons { vec!["icons".to_string()] } else { vec![] };
    icon_fam.extend(prop);
    fonts.families.insert(FontFamily::Name("icons".into()), icon_fam);
    ctx.set_fonts(fonts);

    apply_visuals(ctx);

    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles.insert(Body, FontId::proportional(14.0));
        s.text_styles.insert(Button, FontId::proportional(14.0));
        s.text_styles.insert(Small, FontId::proportional(12.0));
        s.text_styles.insert(Heading, semibold(16.0));
        s.text_styles.insert(Monospace, FontId::monospace(12.5));
        s.spacing.item_spacing = Vec2::new(8.0, 4.0);
        s.interaction.tooltip_delay = 0.25;
        s.interaction.show_tooltips_only_when_still = false;
        // Text isn't for copying here, and selectable labels turn the pointer into a text cursor and get in the way of tooltips.
        s.interaction.selectable_labels = false;
        // A solid bar takes its own space; the default floats over the content and covers its right edge.
        // The gap before the bar is wider than a row highlight reaches past its text, so the two never touch.
        s.spacing.scroll = egui::style::ScrollStyle { bar_width: 6.0, bar_inner_margin: 16.0, bar_outer_margin: 2.0, ..egui::style::ScrollStyle::solid() };
        s.spacing.button_padding = Vec2::new(12.0, 4.0);
    });
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "argus";

fn startup_entry_enabled() -> bool {
    checks::reg_read(&format!(r"HKCU\{RUN_KEY}"), RUN_NAME).is_some()
}

fn set_startup_entry(on: bool) -> Result<(), String> {
    use winreg::enums::*;
    let (key, _) = winreg::RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY).map_err(|e| e.to_string())?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_value(RUN_NAME, &format!("\"{}\"", exe.display())).map_err(|e| e.to_string())?;
        state::log("INFO", "argus set to start with Windows");
    } else {
        let _ = key.delete_value(RUN_NAME);
        state::log("INFO", "argus no longer starts with Windows");
    }
    Ok(())
}

/// The Start menu shortcut, in this account's own Start menu folder.
fn start_menu_link() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs\argus.lnk")
}

/// Adds or removes the Start menu shortcut, which opens the window. Shortcuts are made through
/// Windows' own WScript.Shell, since a .lnk file is a binary format of its own.
fn set_start_menu(on: bool) -> Result<(), String> {
    let link = start_menu_link();
    if !on {
        std::fs::remove_file(&link).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| e.to_string())?;
        state::log("INFO", "argus removed from the Start menu");
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let q = |p: &std::path::Path| p.display().to_string().replace('\'', "''");
    let script = format!(
        "$s = (New-Object -ComObject WScript.Shell).CreateShortcut('{link}'); $s.TargetPath = '{exe}'; $s.Arguments = '--window'; $s.IconLocation = '{exe},0'; $s.Description = 'argus'; $s.WorkingDirectory = '{dir}'; $s.Save()",
        link = q(&link),
        exe = q(&exe),
        dir = exe.parent().map(q).unwrap_or_default(),
    );
    let out = checks::powershell().args(["-NoProfile", "-NonInteractive", "-Command", &script]).output().map_err(|e| e.to_string())?;
    if !link.exists() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    state::log("INFO", "argus added to the Start menu");
    Ok(())
}

pub fn run(tab: Option<&str>) {
    let tab = tab.map(|t| t.trim_start_matches(&format!("{}:", crate::notify::PROTOCOL)).trim_matches('/'));
    let tab = match tab {
        Some("findings") => Tab::Findings,
        Some("maintenance" | "cleanup" | "system") => Tab::System,
        Some("optimize" | "tweaks") => Tab::Tweaks,
        Some("apps") => Tab::Apps,
        Some("log") => Tab::Log,
        Some("activity") => Tab::Activity,
        Some("settings") => Tab::Settings,
        Some("checks") => Tab::Checks,
        _ => Tab::Home,
    };
    // A debug preview can coexist with the installed copy for UI review.
    let preview = cfg!(debug_assertions) && std::env::var_os("ARGUS_UI_PREVIEW").is_some();
    let title = if preview { "argus preview" } else { TITLE };
    let mutex = if preview { "Local\\argus-window-preview" } else { WINDOW_MUTEX };
    let Some(_instance) = state::SingleInstance::try_new(mutex) else {
        focus_existing(title);
        return;
    };
    let st = state::load();
    // A saved size equal to the old fixed default means it was never resized, so it gets the new one.
    let size = st.window_size.filter(|s| s[0] >= 760.0 && s[1] >= 480.0 && *s != [1200.0, 820.0]).unwrap_or_else(default_window_size);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_decorations(false)
            .with_inner_size(size)
            .with_maximized(st.window_maximized)
            .with_min_inner_size([760.0, 480.0])
            .with_icon(egui::IconData { rgba: tray::icon_rgba_inset(tray::light_for(&state::load()), 64, 16.0), width: 64, height: 64 }),
        ..Default::default()
    };
    let _ = eframe::run_native(TITLE, options, Box::new(move |cc| Ok(Box::new(App::new(&cc.egui_ctx, tab)))));
}

fn focus_existing(title: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE};
    let title = state::wide(title);
    unsafe {
        let h = FindWindowW(std::ptr::null(), title.as_ptr());
        if !h.is_null() {
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
    }
}

fn winget_pending(id: &str, name: &str, ids: &[String]) -> Pending {
    Pending {
        id: id.into(),
        name: name.into(),
        kind: "MAINT",
        plan: fix::Plan {
            summary: "Runs winget to download and install the update. An installer that needs admin asks Windows for it; close the app first if it's open.".into(),
            action: fix::Action::Script { script: winget::upgrade_script(ids), admin: false },
        },
        wait_minutes: 30,
        after: After::RefreshMaint,
    }
}

/// The group a removed check was in, from its saved `[[check]]` block.
fn removed_group(block: &str) -> String {
    block.parse::<toml::Table>().ok().and_then(|t| t.get("check")?.as_array()?.first()?.get("group")?.as_str().map(String::from)).unwrap_or_else(|| "Removed".into())
}

const WAKE_TIMERS_OFF: &str =
    "powercfg /setacvalueindex SCHEME_CURRENT SUB_SLEEP RTCWAKE 0\npowercfg /setdcvalueindex SCHEME_CURRENT SUB_SLEEP RTCWAKE 0\npowercfg /setactive SCHEME_CURRENT\n'wake timers turned off'";

const RESTORE_LIST: &str = "$points = @(Get-ComputerRestorePoint | Sort-Object SequenceNumber -Descending)\nif (-not $points) { 'No restore points (System Restore may be off for drive C:).' }\nforeach ($p in $points) { \"{0}`t{1}\" -f ([Management.ManagementDateTimeConverter]::ToDateTime($p.CreationTime).ToString('dd MMM yyyy HH:mm', [Globalization.CultureInfo]::InvariantCulture)), $p.Description }";

/// Reads `RESTORE_LIST`'s output: each point is "when<TAB>description"; other lines are skipped.
fn restore_points(output: &str) -> Vec<(String, String)> {
    output.lines().filter_map(|l| l.split_once('\t')).map(|(when, what)| (when.trim().to_string(), what.trim().to_string())).collect()
}

fn restore_pending(id: &str, name: &str, script: String, summary: &str) -> Pending {
    Pending {
        id: id.into(),
        name: name.into(),
        kind: "MAINT",
        plan: fix::Plan { summary: summary.into(), action: fix::Action::Script { script, admin: true } },
        wait_minutes: 10,
        after: After::RefreshMaint,
    }
}

/// A sidebar entry with a softly rounded selection background.
fn nav_item(ui: &mut egui::Ui, selected: bool, c: char, label: &str, badge: Option<&str>, height: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let hovered = resp.hovered();
    let p = ui.painter();
    if selected || hovered {
        p.rect_filled(rect.shrink2(Vec2::new(3.0, 2.0)), CornerRadius::same(6), hover());
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let color = if selected || hovered { fg() } else { dim() };
    let mut x = rect.left() + 14.0;
    if *ICONS.get().unwrap_or(&false) {
        p.text(egui::pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, c, icon_font(14.0), color);
        x += 26.0;
    }
    p.text(egui::pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, label, if selected { semibold(13.5) } else { FontId::proportional(13.5) }, color);
    if let Some(b) = badge {
        p.text(rect.right_center() - Vec2::new(12.0, 0.0), egui::Align2::RIGHT_CENTER, b, FontId::proportional(12.0), signal());
    }
    resp.clicked()
}

/// A key number for Home: value, its unit, what it is and a note; the whole of it opens `tab`.
struct Fig {
    value: String,
    unit: &'static str,
    label: String,
    note: String,
    bad: bool,
    good: bool,
    tab: Tab,
}

fn figure(ui: &mut egui::Ui, f: &Fig) -> bool {
    ui.with_layout(Layout::top_down(Align::Min), |ui| figure_inner(ui, f)).inner
}

fn figure_inner(ui: &mut egui::Ui, f: &Fig) -> bool {
    let top = ui.cursor().min;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new(&f.value).font(semibold(34.0)).color(if f.bad {
            signal()
        } else if f.good {
            ok()
        } else {
            fg()
        }));
        if !f.unit.is_empty() {
            ui.label(RichText::new(f.unit).size(14.0).color(dim()));
        }
    });
    ui.add(egui::Label::new(RichText::new(&f.label).size(13.5).color(fg())).wrap());
    ui.add(egui::Label::new(RichText::new(&f.note).size(12.0).color(dim())).wrap());
    let rect = egui::Rect::from_min_max(top, egui::pos2(top.x + ui.available_width(), ui.cursor().min.y));
    let resp = ui.interact(rect, ui.scope_id().with(("fig", &f.label)), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// A week of check runs as ticks: short for fine, tall and red when a run found problems.
fn timeline(ui: &mut egui::Ui, runs: &[state::Run], now: Time) {
    const SLOTS: usize = TIMELINE_SLOTS;
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 124.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, panel());
    let inner = rect.shrink2(Vec2::new(18.0, 16.0));
    let strip = egui::Rect::from_min_size(inner.min, Vec2::new(inner.width(), inner.height() - 22.0));
    let start = now - crate::time::Dur::days(7);
    let slots = timeline_slots(runs, now);
    let step = strip.width() / SLOTS as f32;
    let x_of = |i: usize| strip.left() + step * (i as f32 + 0.5);
    for (i, slot) in slots.iter().enumerate() {
        let (h, c, width) = match slot {
            None => (strip.height() * 0.22, line(), 1.0),
            Some(0) => (strip.height() * 0.55, fg(), 1.5),
            Some(_) => (strip.height(), signal(), 2.0),
        };
        let x = x_of(i);
        p.line_segment([egui::pos2(x, strip.bottom()), egui::pos2(x, strip.bottom() - h)], Stroke::new(width, c));
    }
    // Each label starts at that day's local midnight.
    let since_midnight = now.format("%H").parse::<i64>().unwrap_or(0) * 60 + now.format("%M").parse::<i64>().unwrap_or(0);
    let midnight = now - crate::time::Dur::minutes(since_midnight);
    for d in 0..7 {
        let day = midnight - crate::time::Dur::days(6 - d);
        let x = strip.left() + strip.width() * (day - start).num_minutes() as f32 / (7.0 * 24.0 * 60.0);
        // A label that would run past the box's edge is drawn to end at the edge instead.
        let label = ui.painter().layout_no_wrap(day.format("%a %d"), FontId::proportional(11.0), dim());
        let x = x.min(strip.right() - label.size().x);
        p.galley(egui::pos2(x, strip.bottom() + 8.0), label, dim());
    }
    if slots.iter().all(Option::is_none) {
        p.text(strip.left_top(), egui::Align2::LEFT_TOP, "Runs appear here from the next check.", FontId::proportional(13.0), dim());
    }
    if let Some(pos) = resp.hover_pos() {
        if strip.x_range().contains(pos.x) {
            let i = (((pos.x - strip.left()) / step) as usize).min(SLOTS - 1);
            let from = start + crate::time::Dur::hours(i as i64);
            let what = match slots[i] {
                None => "no check".to_string(),
                Some(0) => "all fine".to_string(),
                Some(n) => format!("{n} problem{}", if n == 1 { "" } else { "s" }),
            };
            resp.on_hover_text(format!("{}  ·  {what}", from.format("%a %d %b %H:00")));
        }
    }
}

const TIMELINE_SLOTS: usize = 7 * 24;

/// The week before `now` in hourly slots, oldest first; a slot holds the most problems any run in it found.
fn timeline_slots(runs: &[state::Run], now: Time) -> Vec<Option<u32>> {
    let start = now - crate::time::Dur::days(7);
    let mut slots: Vec<Option<u32>> = vec![None; TIMELINE_SLOTS];
    for r in runs.iter().filter(|r| r.time >= start && r.time <= now) {
        let i = (((r.time - start).num_minutes() / 60) as usize).min(TIMELINE_SLOTS - 1);
        slots[i] = Some(slots[i].map_or(r.problems, |p| p.max(r.problems)));
    }
    slots
}

/// The guide's Presets section, or one preset's part of it, for the version running.
fn presets_help(anchor: &str) -> String {
    let at = if update::BUILD.is_empty() { format!("v{}", update::CURRENT) } else { "main".into() };
    format!("https://github.com/Sriram-PR/argus/blob/{at}/docs/checks.md#{anchor}")
}

/// A small round button with one character, like the (?) beside page titles.
fn circle_button(ui: &mut egui::Ui, c: &str, size: f32) -> egui::Response {
    let d = size * 2.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(d), Sense::click());
    let color = if resp.hovered() { fg() } else { dim() };
    ui.painter().circle_stroke(rect.center(), d / 2.0 - 1.0, Stroke::new(1.3, color));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, c, semibold(size), color);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// A section heading with an (i) that explains the section on hover.
fn heading_info(ui: &mut egui::Ui, text: &str, tip: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(text.to_uppercase()).size(12.5).color(dim()).extra_letter_spacing(1.2));
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        let color = if resp.hovered() { fg() } else { dim() };
        ui.painter().circle_stroke(rect.center(), 7.0, Stroke::new(1.1, color));
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "i", FontId::proportional(11.0), color);
        resp.on_hover_text(tip);
    });
    ui.add_space(2.0);
}

/// Colours for egui's own widgets, from the current theme.
fn apply_visuals(ctx: &egui::Context) {
    let mut v = if pal().dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = bg();
    v.window_fill = bg();
    v.extreme_bg_color = bg();
    v.faint_bg_color = bg();
    v.override_text_color = Some(fg());
    v.hyperlink_color = fg();
    v.selection.bg_fill = line();
    v.selection.stroke = Stroke::new(1.0, fg());
    v.window_corner_radius = CornerRadius::ZERO;
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(2);
        w.bg_fill = hover();
        w.weak_bg_fill = bg();
        w.bg_stroke = Stroke::new(1.0, line());
        w.fg_stroke = Stroke::new(1.0, fg());
        w.expansion = 0.0;
    }
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, dim());
    v.widgets.hovered.weak_bg_fill = hover();
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, line());
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    ctx.set_visuals(v);
}

/// One line per section: name, a short status, its main button and an arrow; click to open it.
/// Returns whether it's open and whether the button was pressed.
fn section_row(ui: &mut egui::Ui, open_set: &mut std::collections::HashSet<String>, key: &str, title: &str, summary: &str, summary_color: Color32, action: Option<&str>) -> (bool, bool) {
    let open = open_set.contains(key);
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), hover());
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let mut acted = false;
    let mut row = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(Vec2::new(8.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
    let title_w = 180.0_f32.min(w * 0.3);
    fixed(&mut row, title_w, |ui| {
        ui.label(RichText::new(title).font(semibold(14.5)).color(fg()));
    });
    let right_w = if action.is_some() { 150.0 } else { 30.0 };
    fixed(&mut row, (rect.width() - title_w - right_w - 16.0).max(60.0), |ui| {
        ui.add(egui::Label::new(RichText::new(summary).color(summary_color)).truncate());
    });
    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if *ICONS.get().unwrap_or(&false) {
            ui.label(RichText::new(if open { '\u{E70E}' } else { '\u{E70D}' }).font(icon_font(11.0)).color(dim()));
        } else {
            ui.label(RichText::new(if open { "hide" } else { "show" }).size(12.0).color(dim()));
        }
        if let Some(a) = action {
            ui.add_space(10.0);
            if a.ends_with('…') {
                busy_note(ui, a);
            } else if ui.add(flat_button(a, false)).clicked() {
                acted = true;
            }
        }
    });
    if resp.clicked() && !acted {
        if open {
            open_set.remove(key);
        } else {
            open_set.insert(key.to_string());
        }
    }
    ui.add_space(2.0);
    (open_set.contains(key), acted)
}

/// An opened section's details, indented under its name.
fn section_body(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    // In by 8 px on both sides, the same as the section's heading, so contents end under its arrow.
    ui.horizontal_top(|ui| {
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.set_max_width(ui.available_width() - 8.0);
            add(ui);
        });
    });
    ui.add_space(14.0);
}

/// The first-open size from the screen's usable area, in egui points (see fit_window); 1200x820 if the work area can't be read.
fn default_window_size() -> [f32; 2] {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA};
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: SPI_GETWORKAREA writes one RECT into the pointer given.
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut r).cast(), 0) } != 0;
    // SAFETY: no arguments; returns the system DPI.
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    if !ok || scale <= 0.0 {
        return [1200.0, 820.0];
    }
    fit_window((r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale)
}

/// The window size for a work area of `w` by `h` points.
/// 60% of the screen's width and 80% of its height, but never below the window's smallest size or above the screen.
fn fit_window(w: f32, h: f32) -> [f32; 2] {
    [(w * 0.6).round().max(760.0).min(w), (h * 0.8).round().max(480.0).min(h)]
}

/// A full-width row that highlights under the pointer; its text buttons stay faint until then.
fn list_row(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::hover());
    let hovered = ui.rect_contains_pointer(rect);
    if hovered {
        row_highlight(ui, rect);
    }
    let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    faint_buttons(!hovered);
    add(&mut row);
    faint_buttons(false);
}

/// Like `list_row`, but as tall as its content. Hover is judged from last frame's size, since the
/// content (and so the size) isn't known until it's drawn.
fn hover_block(ui: &mut egui::Ui, id: egui::Id, add: impl FnOnce(&mut egui::Ui)) {
    let last: Option<egui::Rect> = ui.ctx().data(|d| d.get_temp(id));
    let hovered = last.is_some_and(|r| ui.rect_contains_pointer(r));
    let bg_slot = ui.painter().add(egui::Shape::Noop);
    // Centred rows, so buttons and status sit level with the middle of a two-line text block.
    let resp = ui
        .horizontal(|ui| {
            ui.set_min_width(ui.available_width());
            ui.add_space(0.0);
            faint_buttons(!hovered);
            add(ui);
            faint_buttons(false);
        })
        .response;
    let rect = resp.rect.expand2(Vec2::new(0.0, 5.0));
    if hovered {
        ui.painter().set(bg_slot, egui::Shape::rect_filled(rect.expand2(Vec2::new(ROW_PAD, 0.0)), CornerRadius::same(6), hover()));
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, rect));
    ui.add_space(10.0);
}

/// A row's title and note; `older` is everything before it, newest first, for how long a sleep lasted.
fn describe(e: &activity::Event, older: &[activity::Event]) -> (String, String) {
    use activity::Kind;
    match e.kind {
        Kind::Stop => {
            let restart = e.detail.starts_with("restart");
            let note = e.detail.split_once(", ").map(|(_, rest)| rest.to_string()).unwrap_or_default();
            ((if restart { "Restarted" } else { "Shut down" }).to_string(), note)
        }
        Kind::Wake => {
            let slept = older.iter().take_while(|o| o.kind != Kind::Wake).find(|o| matches!(o.kind, Kind::Sleep | Kind::Hibernate)).map(|o| e.time - o.time);
            let mut parts = vec![];
            if let Some(d) = slept {
                let m = d.num_minutes();
                parts.push(if m < 60 { format!("asleep {m} min") } else { format!("asleep {} h {} min", m / 60, m % 60) });
            }
            if !e.detail.is_empty() {
                parts.push(format!("woken by {}", e.detail));
            }
            (e.kind.label().to_string(), parts.join("  ·  "))
        }
        Kind::Unclean => (e.kind.label().to_string(), "a crash, a power cut or holding the power button".to_string()),
        _ => (e.kind.label().to_string(), e.detail.clone()),
    }
}

/// Splits a log line into its time, kind and text. Lines are "yyyy-MM-dd HH:mm  KIND  text"; the
/// kind is the first word after the time, since early versions didn't pad it to a fixed width.
fn log_parts(l: &str) -> (&str, &str, &str) {
    let (when, rest) = if l.len() >= 16 && l.is_char_boundary(16) { l.split_at(16) } else { return ("", "", l) };
    let rest = rest.trim_start();
    let (kind, text) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    (when, kind, text.trim_start().trim_start_matches("- "))
}

/// What the log shows for each kind: plain words instead of the short codes in the file.
fn log_label(kind: &str) -> &str {
    match kind {
        "OK" => "checked",
        "CHANGED" => "changed",
        "CANTCHECK" => "can't check",
        "ERROR" => "error",
        "NEW" => "new",
        "FIX" => "fix",
        "RESOLVED" => "resolved",
        "MAINT" => "action",
        "INFO" => "info",
        "UPDATES" => "updates",
        "GAME" => "game",
        "DAILY" => "reminder",
        "HEARTBEAT" => "still running",
        other => other,
    }
}

/// A dialog's buttons, right-aligned. A plain right-to-left layout would stretch to all the height
/// the dialog allows and make it as tall as the window.
fn button_row(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 34.0), Layout::right_to_left(Align::Center), add);
}

thread_local! {
    static PATTERNS: std::cell::RefCell<std::collections::HashMap<String, Option<regex::Regex>>> = Default::default();
}

/// Whether a watched-app pattern matches any of the names. Each pattern is compiled once and kept,
/// since the Apps page asks this thousands of times a frame.
fn pattern_matches(part: &str, names: &[&str]) -> bool {
    PATTERNS.with(|p| {
        let mut p = p.borrow_mut();
        let re = p.entry(part.to_string()).or_insert_with(|| regex::Regex::new(&format!("(?i){part}")).ok());
        re.as_ref().is_some_and(|re| names.iter().any(|n| re.is_match(n)))
    })
}

/// A line at the top of a section's details: a note on the left and buttons for the whole list on
/// the right, lined up with the button on the section's own line.
fn trace_key(t: &traces::Trace) -> String {
    format!("{:?}|{}", t.kind, t.id)
}

/// "2 folders, 1 firewall rule and 3 shortcuts".
fn traces_summary(items: &[traces::Trace]) -> String {
    use traces::Kind;
    let parts: Vec<String> = [Kind::File, Kind::Folder, Kind::FirewallRule, Kind::Task, Kind::Service, Kind::Startup, Kind::Shortcut]
        .into_iter()
        .filter_map(|k| {
            let n = items.iter().filter(|t| t.kind == k).count();
            (n > 0).then(|| format!("{n} {}{}", k.label().to_lowercase(), if n == 1 { "" } else { "s" }))
        })
        .collect();
    match parts.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => "nothing".into(),
    }
}

/// Where a trace points, what identifies it when that differs, and whether removing it needs admin.
fn trace_hover(t: &traces::Trace) -> String {
    let mut lines = vec![t.path.clone()];
    if t.id != t.path && t.id != t.name {
        lines.push(t.id.clone());
    }
    lines.push(if t.admin { "Removing it needs admin" } else { "Removing it needs no admin" }.into());
    lines.join("\n")
}

fn toolbar(ui: &mut egui::Ui, note: &str, buttons: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 36.0), Layout::left_to_right(Align::Center), |ui| {
        // The note keeps to its own column, so a long one is cut short (in full on hover) instead of running under the buttons.
        let note_w = (ui.available_width() - 300.0).max(120.0);
        fixed(ui, note_w, |ui| {
            ui.add(egui::Label::new(RichText::new(note).color(dim())).truncate()).on_hover_text(note);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Lines up with the section line's own button, which sits left of its open/close arrow.
            ui.add_space(29.0);
            buttons(ui);
        });
    });
    ui.add_space(4.0);
}

/// How far a row's highlight reaches past its text on each side, so the text doesn't touch its edge.
const ROW_PAD: f32 = 6.0;

/// The highlight under a hovered row: a little wider than the row, with the sidebar's rounding.
fn row_highlight(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_filled(rect.expand2(Vec2::new(ROW_PAD, 0.0)), CornerRadius::same(6), hover());
}

/// How long a result's toast stays on screen.
const MESSAGE_FADE: Duration = Duration::from_secs(8);
/// A notification's "title: line" as a toast: without the "argus: " a Windows notification needs to
/// say where it's from, and starting with a capital unless it starts with argus's own name.
fn notice_text(n: &str) -> String {
    let n = n.strip_prefix("argus: ").unwrap_or(n);
    // A toast in the window isn't clickable the way a Windows notification is.
    let n = n.strip_suffix(" Click to see it.").unwrap_or(n);
    if n.starts_with("argus") {
        return n.to_string();
    }
    let mut c = n.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Whether a passed-on notification is bad news: checks that couldn't run.
fn notice_is_failure(n: &str) -> bool {
    n.starts_with("argus: can't check") || n.starts_with("argus error")
}

/// What a button shows while its action runs, in place of the button, the same everywhere.
fn busy_note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(dim()));
}

/// A toast with Undo stays a little longer, so there's time to change your mind.
const UNDO_FADE: Duration = Duration::from_secs(12);
/// The last stretch of a toast's time, over which it fades out.
const FADE_OUT: Duration = Duration::from_millis(400);
/// How long an action runs before it gets its own "running" toast.
const SHOW_RUNNING_AFTER: Duration = Duration::from_secs(2);

fn toast_fade(t: &Toast) -> Duration {
    if t.undo.is_some() {
        UNDO_FADE
    } else {
        MESSAGE_FADE
    }
}

/// A toast's Undo or Show details: underlined, so it reads as something to click.
fn link_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(fg()).underline()).frame(false))
}

/// One toast's card; true while the pointer is over it.
fn toast_card(ui: &mut egui::Ui, failed: bool, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let r = egui::Frame::new()
        .fill(panel())
        .stroke(Stroke::new(1.0, if failed { signal() } else { line() }))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(14, 10))
        .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(70) })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        })
        .response;
    ui.add_space(8.0);
    ui.rect_contains_pointer(r.rect)
}

/// "45 s", or "3 min 05 s" once it's past a minute.
fn elapsed_text(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s} s")
    } else {
        format!("{} min {:02} s", s / 60, s % 60)
    }
}

/// Whether a message reports something going wrong, so it stays and shows in red.
fn is_failure(msg: &str) -> bool {
    // "failed sign-ins" is what the Activity page reads from the Security log, not a failure.
    let m = msg.to_lowercase().replace("failed sign-in", "");
    // Not "error": that's in names too, such as Windows Error Reporting.
    ["failed", "couldn't", "can't", "could not", "declined"].iter().any(|w| m.contains(w))
}

/// A log line worth red and the problems filter: a check that changed or couldn't run, an error, or
/// a fix or action whose script failed, which `fix` logs as "name: FAILED: reason".
fn log_problem(kind: &str, text: &str) -> bool {
    matches!(kind, "CHANGED" | "CANTCHECK" | "ERROR") || (matches!(kind, "FIX" | "MAINT") && text.contains(": FAILED: "))
}

/// A long comma-separated list, such as the programs a check found back, cut to its first `keep` items
/// and "and N more"; anything else comes back unchanged.
fn short_list(text: &str, keep: usize) -> String {
    let (head, list) = match text.split_once(": ") {
        Some((h, l)) if l.contains(", ") => (format!("{h}: "), l),
        _ => (String::new(), text),
    };
    let items: Vec<&str> = list.split(", ").collect();
    if items.len() <= keep + 1 {
        return text.to_string();
    }
    format!("{head}{} and {} more", items[..keep].join(", "), items.len() - keep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_package_names_are_plain() {
        assert_eq!(store_package("  Microsoft.BingNews "), Some("Microsoft.BingNews".into()));
        assert_eq!(store_package("D5EA27B7.Duolingo-LearnLanguagesforFree"), Some("D5EA27B7.Duolingo-LearnLanguagesforFree".into()));
        for bad in ["", "  ", "Microsoft.*", "a|b", "^Microsoft", "C:\\x", "two words"] {
            assert_eq!(store_package(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn every_add_check_kind_builds_a_check_argus_reads() {
        let parsed = |a: &AddCheck| {
            let t = add_table(a).expect("complete");
            let text = toml::to_string(&toml::Table::from_iter([("check".to_string(), toml::Value::Array(vec![t.into()]))])).unwrap();
            config::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}")).checks.remove(0)
        };
        let base = || AddCheck { drive: "C:".into(), min_gb: "20".into(), ..Default::default() };

        let mut a = base();
        a.mode = AddKind::UpdateSharing;
        assert!(add_table(&a).is_none(), "no mode picked");
        a.do_mode = "CdnOnly".into();
        a.name = add_name(&a);
        assert_eq!(a.name, "Updates come from microsoft only");
        assert!(matches!(parsed(&a).kind, config::Kind::DeliveryOptimization { ref expected } if expected == "CdnOnly"));

        let mut a = base();
        a.mode = AddKind::TaskGone;
        a.gone_task = r"\X\Y".into();
        assert!(add_table(&a).is_none(), "a name, not a path");
        a.gone_task = " OneDrive* ".into();
        a.name = add_name(&a);
        assert!(matches!(parsed(&a).kind, config::Kind::TasksAbsent { ref task } if task == "OneDrive*"));

        let mut a = base();
        a.mode = AddKind::Folder;
        a.folder = "Personal".into();
        assert!(add_table(&a).is_none(), "not read yet");
        a.folder_at = Some(r"%USERPROFILE%\Documents".into());
        a.name = add_name(&a);
        assert_eq!(a.name, r"Documents stays at %USERPROFILE%\Documents");
        assert!(matches!(parsed(&a).kind, config::Kind::KnownFolder { ref value, .. } if value == "Personal"));
        let mut a = base();
        a.mode = AddKind::Service;
        assert!(add_table(&a).is_none(), "nothing picked yet");
        a.service = Some(checks::ServiceInfo { name: "Spooler".into(), display: "Print Spooler".into(), start: "Automatic".into() });
        a.start = "Disabled".into();
        a.name = add_name(&a);
        assert_eq!(a.name, "Print Spooler stays disabled");
        assert!(matches!(parsed(&a).kind, config::Kind::Service { ref service, ref start } if service == "Spooler" && start == "Disabled"));

        let mut a = base();
        a.mode = AddKind::Registry;
        a.path = r"HKCU\X".into();
        a.value = "V".into();
        a.current = Some(Some(checks::RegVal::Int(1)));
        a.expected = "0".into();
        a.name = add_name(&a);
        assert!(matches!(parsed(&a).kind, config::Kind::Registry { expected: config::Expected::Int(0), .. }));
        a.expected = "zero".into();
        assert!(add_table(&a).is_none(), "a number value needs a number");
        a.current = Some(None);
        assert!(matches!(parsed(&a).kind, config::Kind::RegistryAbsent { .. }));
        a.set_unset = true;
        a.expected = " ".into();
        assert!(add_table(&a).is_none(), "a value to set needs a value");
        a.expected = "1".into();
        assert!(matches!(parsed(&a).kind, config::Kind::Registry { expected: config::Expected::Int(1), .. }));
        for bad in ["-1", "4294967296"] {
            a.expected = bad.into();
            assert!(add_table(&a).is_none(), "{bad} doesn't fit a DWORD");
        }
        a.expected = "4294967295".into();
        assert!(matches!(parsed(&a).kind, config::Kind::Registry { expected: config::Expected::Int(4294967295), .. }));
        a.expected = "On".into();
        assert!(matches!(parsed(&a).kind, config::Kind::Registry { expected: config::Expected::Text(ref t), .. } if t == "On"));

        let dir = std::env::temp_dir().join(format!("argus-json-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        std::fs::write(&file, r#"{"enabled":{"Peek":false},"size":3}"#).unwrap();
        let mut a = base();
        a.mode = AddKind::Json;
        a.json_file = file.display().to_string();
        a.json_pointer = "/enabled/Peek".into();
        a.json_now = json_now(&a.json_file, &a.json_pointer);
        a.name = add_name(&a);
        assert_eq!(a.name, "/enabled/Peek stays false");
        assert!(matches!(parsed(&a).kind, config::Kind::JsonFlag { expected: config::Expected::Bool(false), ref pointer, .. } if pointer == "/enabled/Peek"));
        assert!(json_now(&a.json_file, "/missing").is_none());
        let _ = std::fs::remove_dir_all(&dir);

        let mut a = base();
        a.mode = AddKind::Task;
        a.task = Some(checks::TaskInfo { name: "Acme [Update]".into(), path: "\\".into(), state: "Ready".into() });
        a.name = add_name(&a);
        assert!(matches!(parsed(&a).kind, config::Kind::TaskDisabled { ref task, .. } if task == "Acme [Update]"));

        let mut a = base();
        a.mode = AddKind::Disk;
        a.name = add_name(&a);
        assert_eq!(a.name, "C: has at least 20 GB free");
        assert!(matches!(parsed(&a).kind, config::Kind::DiskFree { ref drive, min_gb: 20 } if drive == "C:"));
        a.min_gb = "0".into();
        assert!(add_table(&a).is_none());

        let mut a = base();
        a.mode = AddKind::Program;
        a.program = " Acme (x64) ".into();
        a.name = add_name(&a);
        let config::Kind::ProgramsAbsent { pattern } = parsed(&a).kind else { panic!() };
        let re = regex::Regex::new(&pattern).unwrap();
        assert!(re.is_match("ACME (X64) 2.1") && !re.is_match("Acme x64"), "{pattern}");

        let mut a = base();
        a.mode = AddKind::Process;
        a.process = "Steam.exe".into();
        a.name = add_name(&a);
        assert_eq!(a.name, "Steam isn't running");
        assert!(matches!(parsed(&a).kind, config::Kind::ProcessAbsent { ref process } if process == "Steam"));
        a.process = r"C:\x\Steam.exe".into();
        assert!(add_table(&a).is_none(), "a file name, not a path");
    }

    #[test]
    fn notifications_read_as_toasts() {
        assert_eq!(notice_text("argus: 2 new: Driver updates block · +1 more"), "2 new: Driver updates block · +1 more");
        assert_eq!(notice_text("argus update: Version 0.3.0 is available. Click to see it."), "argus update: Version 0.3.0 is available.");
        assert_eq!(notice_text("Windows Update: paused until 05 Feb"), "Windows Update: paused until 05 Feb");
        assert_eq!(notice_text("argus: can't check 1: X"), "Can't check 1: X");
        assert_eq!(notice_text(""), "");
    }

    #[test]
    fn failed_actions_count_as_problems() {
        assert!(log_problem("MAINT", "Turn off Widgets: FAILED: Attempted to perform an unauthorized operation. (fixes\\x.ps1)"));
        assert!(log_problem("FIX", "Driver updates block: FAILED: boom (fixes\\y.ps1)"));
        assert!(!log_problem("MAINT", "Trim RAM cache: OK (fixes\\z.ps1)"));
        assert!(!log_problem("NEW", "New app: FAILED: Reborn"), "only fixes and actions report script failures");
        assert!(log_problem("CHANGED", "anything"));
    }

    #[test]
    fn long_lists_are_cut_short() {
        let many = format!("back: {}", (1..=20).map(|n| format!("App {n}")).collect::<Vec<_>>().join(", "));
        assert_eq!(short_list(&many, 3), "back: App 1, App 2, App 3 and 17 more");
        assert_eq!(short_list("back: A, B, C", 3), "back: A, B, C", "short lists stay whole");
        assert_eq!(short_list("back: A, B, C, D", 3), "back: A, B, C, D", "never 'and 1 more'");
        assert_eq!(short_list("expected 1, now not set", 3), "expected 1, now not set");
    }
    use crate::activity::{Event, Kind};
    use crate::time::Dur;

    fn at(h: i8, m: i8) -> Time {
        Time::local(2027, 1, 1, h, m, 0)
    }

    fn ev(time: Time, kind: Kind, detail: &str) -> Event {
        Event { time, kind, detail: detail.into() }
    }

    #[test]
    fn restore_points_read_from_the_output() {
        let out = "OK\n01 Jan 2027 04:10\targus: before Turn off activity history\n22 Dec 2026 01:28\tInstalled DirectX";
        assert_eq!(
            restore_points(out),
            vec![("01 Jan 2027 04:10".to_string(), "argus: before Turn off activity history".to_string()), ("22 Dec 2026 01:28".to_string(), "Installed DirectX".to_string())]
        );
        assert!(restore_points("OK\nNo restore points (System Restore may be off for drive C:).").is_empty());
    }

    #[test]
    fn restore_points_trim_crlf_and_keep_later_tabs() {
        assert_eq!(restore_points("OK\r\n01 Jan 2027 04:10\ta\tb \r\n"), vec![("01 Jan 2027 04:10".to_string(), "a\tb".to_string())]);
        assert!(restore_points("").is_empty());
    }

    #[test]
    fn log_lines_split_by_word_in_both_formats() {
        assert_eq!(log_parts("2026-12-10 22:00  OK         nothing changed"), ("2026-12-10 22:00", "OK", "nothing changed"));
        assert_eq!(log_parts("2026-12-10 21:56  OK - nothing changed"), ("2026-12-10 21:56", "OK", "nothing changed"));
        assert_eq!(log_parts("2026-12-10 22:00  MAINT      Quick scan: OK"), ("2026-12-10 22:00", "MAINT", "Quick scan: OK"));
        assert_eq!(log_parts("2026-12-10 22:00  HEARTBEAT"), ("2026-12-10 22:00", "HEARTBEAT", ""));
        assert_eq!(log_parts("2026-12-10 22:00  CHANGED    Caf\u{e9}: \u{4f60}\u{597d}"), ("2026-12-10 22:00", "CHANGED", "Caf\u{e9}: \u{4f60}\u{597d}"));
    }

    #[test]
    fn short_or_odd_log_lines_are_all_text() {
        assert_eq!(log_parts(""), ("", "", ""));
        assert_eq!(log_parts("short line"), ("", "", "short line"));
        assert_eq!(log_parts("2026-12-10 22:00"), ("2026-12-10 22:00", "", ""));
        // Byte 16 falls inside the two-byte "\u{e9}", so there's no time to split off.
        let l = "abcdefghijklmno\u{e9} rest";
        assert_eq!(log_parts(l), ("", "", l));
    }

    #[test]
    fn log_labels_are_plain_words() {
        assert_eq!(log_label("MAINT"), "action");
        assert_eq!(log_label("CANTCHECK"), "can't check");
        assert_eq!(log_label("HEARTBEAT"), "still running");
        assert_eq!(log_label("SOMETHING"), "SOMETHING");
        assert_eq!(log_label(""), "");
    }

    #[test]
    fn failures_are_told_from_results() {
        for m in [
            "Check failed: timed out",
            "Game Mode: fix failed. Access is denied",
            "Update definitions: failed. no network",
            "Couldn't export: disk full",
            "The admin prompt was declined or could not be shown. Nothing was changed.",
            "Can't reach winget",
            "Couldn't read the Security log: Access is denied",
            "Couldn't remove Game Mode: it's no longer among your checks.",
        ] {
            assert!(is_failure(m), "{m}");
        }
        for m in [
            "Checked. Nothing new.",
            "Checked. 2 new problem(s), 1 new finding(s).",
            "Clear temp files: freed 0 MB. What's left changed in the last day or is in use, so an open app may still need it.",
            "Update definitions: updated from 1.421.1 to 1.421.2",
            "Game Mode: done. Checking again…",
            "Watching Windows Error Reporting. argus tells you if it turns back on.",
            "Game Mode: done.",
            "Read 3 unlocks and failed sign-ins from the Security log.",
            "Read 1 unlock and failed sign-in from the Security log.",
        ] {
            assert!(!is_failure(m), "{m}");
        }
    }

    #[test]
    fn patterns_match_case_insensitively() {
        assert!(pattern_matches("steam", &["Steam"]));
        assert!(pattern_matches("^Microsoft\\.Xbox", &["Other", "microsoft.XboxApp"]));
        assert!(!pattern_matches("^Xbox", &["Microsoft.XboxApp"]));
        assert!(!pattern_matches("steam", &[]));
    }

    #[test]
    fn invalid_patterns_match_nothing() {
        assert!(!pattern_matches("(unclosed", &["(unclosed"]));
        // Asked again, the kept result is used.
        assert!(!pattern_matches("(unclosed", &["anything"]));
    }

    #[test]
    fn stops_say_restart_or_shut_down() {
        let e = ev(at(22, 0), Kind::Stop, "restart, asked by Start for PC\\me");
        assert_eq!(describe(&e, &[]), ("Restarted".to_string(), "asked by Start for PC\\me".to_string()));
        let e = ev(at(22, 0), Kind::Stop, "shut down, asked by Start for PC\\me");
        assert_eq!(describe(&e, &[]), ("Shut down".to_string(), "asked by Start for PC\\me".to_string()));
        assert_eq!(describe(&ev(at(22, 0), Kind::Stop, ""), &[]), ("Shut down".to_string(), String::new()));
    }

    #[test]
    fn wakes_say_how_long_the_sleep_was() {
        let wake = ev(at(12, 0), Kind::Wake, "Power button");
        let older = [ev(at(11, 0), Kind::SignOut, "me"), ev(at(10, 30), Kind::Sleep, "")];
        assert_eq!(describe(&wake, &older).1, "asleep 1 h 30 min  ·  woken by Power button");
        let older = [ev(at(11, 15), Kind::Hibernate, "")];
        assert_eq!(describe(&ev(at(12, 0), Kind::Wake, ""), &older).1, "asleep 45 min");
        assert_eq!(describe(&ev(at(12, 0), Kind::Wake, "Power button"), &[]), ("Woke up".to_string(), "woken by Power button".to_string()));
    }

    #[test]
    fn a_wake_never_counts_a_sleep_before_the_previous_wake() {
        let older = [ev(at(11, 0), Kind::Wake, ""), ev(at(10, 0), Kind::Sleep, "")];
        assert_eq!(describe(&ev(at(12, 0), Kind::Wake, ""), &older).1, "");
    }

    #[test]
    fn other_events_show_their_label_and_detail() {
        assert_eq!(describe(&ev(at(9, 0), Kind::SignIn, "me"), &[]), ("Signed in".to_string(), "me".to_string()));
        assert_eq!(describe(&ev(at(9, 0), Kind::Unclean, "ignored"), &[]).1, "a crash, a power cut or holding the power button");
    }

    #[test]
    fn driver_classes_get_names() {
        assert_eq!(driver_kind("Display"), ("Display", true));
        assert_eq!(driver_kind("NET"), ("Network", true));
        assert_eq!(driver_kind("Image"), ("Camera", true));
        assert_eq!(driver_kind("DiskDrive"), ("Storage", true));
        assert_eq!(driver_kind("SoftwareComponent"), ("Software", false));
        assert_eq!(driver_kind("USB"), ("USB", false));
        assert_eq!(driver_kind("Printer"), ("Other", false));
        assert_eq!(driver_kind(""), ("Other", false));
    }

    #[test]
    fn help_links_point_at_headings_in_the_guide() {
        let guide = include_str!("../docs/using-argus.md");
        let tabs = [Tab::Home, Tab::Checks, Tab::Findings, Tab::Apps, Tab::System, Tab::Activity, Tab::Tweaks, Tab::Log, Tab::Settings];
        for t in tabs {
            let url = t.help_url();
            assert!(url.starts_with("https://github.com/Sriram-PR/argus/blob/"), "{url}");
            assert!(url.contains("/docs/using-argus.md#"), "{url}");
            let anchor = url.rsplit_once('#').unwrap().1;
            assert!(guide.lines().any(|l| l.strip_prefix("## ").is_some_and(|h| h.trim().to_lowercase() == anchor)), "no heading for #{anchor}");
        }
    }

    #[test]
    fn help_links_use_the_tag_only_for_tagged_builds() {
        let url = Tab::Home.help_url();
        if crate::update::BUILD.is_empty() {
            assert!(url.contains(&format!("/blob/v{}/", crate::update::CURRENT)), "{url}");
        } else {
            assert!(url.contains("/blob/main/"), "{url}");
        }
    }

    #[test]
    fn window_opens_at_60_percent_of_the_width_and_80_of_the_height() {
        assert_eq!(fit_window(2000.0, 1200.0), [1200.0, 960.0]);
        assert_eq!(fit_window(1000.0, 500.0), [760.0, 480.0], "never below the smallest window");
    }

    #[test]
    fn window_never_outgrows_a_small_screen() {
        assert_eq!(fit_window(700.0, 400.0), [700.0, 400.0]);
    }

    #[test]
    fn timeline_keeps_the_worst_run_per_hour() {
        let now = Time::local(2027, 1, 8, 12, 0, 0);
        let run = |t: Time, problems| state::Run { time: t, problems };
        let runs = [
            run(now - Dur::days(7) + Dur::minutes(10), 0),
            run(now - Dur::days(7) + Dur::minutes(50), 2),
            run(now - Dur::days(7) + Dur::minutes(30), 1),
            run(now - Dur::hours(3), 0),
            run(now, 4),
            run(now - Dur::days(8), 9),
            run(now + Dur::minutes(1), 9),
        ];
        let slots = timeline_slots(&runs, now);
        assert_eq!(slots.len(), 7 * 24);
        assert_eq!(slots[0], Some(2));
        assert_eq!(slots[7 * 24 - 3], Some(0));
        // A run at this moment would be slot 168; it goes in the last one.
        assert_eq!(slots[7 * 24 - 1], Some(4));
        assert_eq!(slots.iter().filter(|s| s.is_some()).count(), 3);
        assert!(timeline_slots(&[], now).iter().all(Option::is_none));
    }

    #[test]
    fn ago_reads_naturally() {
        let now = Time::local(2027, 1, 5, 12, 0, 0);
        assert_eq!(ago(now, now - Dur::minutes(5)), format!("{} (5 min ago)", (now - Dur::minutes(5)).format("%d %b %H:%M")));
        assert!(ago(now, now - Dur::hours(3)).ends_with("(3 h ago)"));
        assert!(ago(now, now - Dur::hours(30)).ends_with("(yesterday)"));
        assert!(ago(now, now - Dur::days(3)).ends_with("(3 days ago)"));
        // A time a little ahead, from a clock change, isn't shown as negative.
        assert!(ago(now, now + Dur::minutes(2)).ends_with("(0 min ago)"));
    }

    #[test]
    fn short_ago_reads_naturally() {
        let now = Time::local(2027, 1, 5, 12, 0, 0);
        assert_eq!(short_ago(now, now - Dur::minutes(59)), "just now");
        assert_eq!(short_ago(now, now - Dur::hours(2)), "2 h ago");
        assert_eq!(short_ago(now, now - Dur::days(1)), "1 day ago");
        assert_eq!(short_ago(now, now - Dur::days(4)), "4 days ago");
    }

    #[test]
    fn removed_checks_keep_their_group() {
        assert_eq!(removed_group("[[check]]\nid = \"a\"\nname = \"A\"\ngroup = \"Privacy\"\n"), "Privacy");
        assert_eq!(removed_group("[[check]]\nid = \"a\"\n"), "Removed");
        assert_eq!(removed_group("not toml ["), "Removed");
    }
}
